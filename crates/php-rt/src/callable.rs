use std::sync::Arc;

use crate::object::BoxFuture;
use crate::{Error, Object, ObjectRef, Result, Value};

type ClosureFn = dyn Fn(Vec<Value>) -> BoxFuture<'static, Result<Value>> + Send + Sync;
type RefClosureFn = dyn Fn(Vec<Value>) -> BoxFuture<'static, Result<(Value, Vec<Value>)>> + Send + Sync;

pub struct Closure(Arc<ClosureFn>);

pub struct RefClosure(Arc<RefClosureFn>);

impl Object for RefClosure {
    fn class(&self) -> &str {
        "Closure"
    }

    fn call<'a>(&'a self, method: &'a str, args: Vec<Value>) -> BoxFuture<'a, Result<Value>> {
        let f = self.0.clone();
        Box::pin(async move {
            match method {
                "__invoke" | "call" => f(args).await.map(|(value, _)| value),
                other => Err(Error::of("Error", format!("Call to undefined method Closure::{other}()"))),
            }
        })
    }
}

static REF_CLOSURES: std::sync::Mutex<Vec<(usize, std::sync::Weak<RefClosureFn>)>> = std::sync::Mutex::new(Vec::new());

fn ref_closure_of(callable: &Value) -> Option<Arc<RefClosureFn>> {
    let Value::Object(o) = callable else { return None };
    let address = Arc::as_ptr(&o.0) as *const () as usize;
    let mut registry = REF_CLOSURES.lock().expect("ref closures");
    registry.retain(|(_, weak)| weak.strong_count() > 0);
    registry.iter().find(|(a, _)| *a == address).and_then(|(_, weak)| weak.upgrade())
}

pub async fn invoke_refs(callable: &Value, args: Vec<Value>) -> Result<(Value, Vec<Value>, Vec<bool>)> {
    if let Value::Object(o) = callable {
        let object = o.0.clone();
        if let Some(bound) = object.as_bound_closure() {
            let mut mask = Vec::with_capacity(args.len());
            if let Some(signature) = bound.signature() {
                for index in 0..args.len() {
                    let param = signature.params.get(index).or_else(|| signature.params.last().filter(|p| p.variadic));
                    mask.push(param.is_some_and(|p| p.by_ref));
                }
            }
            if !mask.iter().any(|by_ref| *by_ref) {
                let (value, _) = bound.invoke_with_refs(args.clone()).await?;
                return Ok((value, args, mask));
            }
            let (value, updated) = bound.invoke_with_refs(args).await?;
            return Ok((value, updated, mask));
        }
    }
    if let Value::Array(pair) = callable
        && pair.len() == 2
        && let (Some(target), Some(method @ Value::Str(_))) = (pair.get_key(&crate::Key::Int(0)), pair.get_key(&crate::Key::Int(1)))
    {
        let method = method.to_php_string();
        match target {
            Value::Object(o) => return crate::class::call_method_refs(target, &method, args, o.class()).await,
            Value::Str(_) => {
                let class_name = target.to_php_string();
                let class_name = class_name.trim_start_matches('\\');
                if let Some(def) = crate::class::class(class_name)
                    && let Some(entry) = crate::class::ref_entry(def.name, &method)
                    && let Some(info) = crate::class::find_method(def.name, &method)
                    && info.is_static
                {
                    let mask = crate::class::ref_mask(def.name, &method, args.len());
                    let (value, updated) = entry(crate::class::Ctx::for_static(info.class, def.name), args).await?;
                    return Ok((value, updated, mask));
                }
            }
            _ => {}
        }
    }
    let value = invoke(callable, args.clone()).await?;
    Ok((value, args, Vec::new()))
}

pub async fn invoke_ref(callable: &Value, args: Vec<Value>) -> Result<(Value, Vec<Value>)> {
    if let Value::Object(o) = callable {
        let object = o.0.clone();
        if let Some(bound) = object.as_bound_closure() {
            return bound.invoke_with_refs(args).await;
        }
    }
    match ref_closure_of(callable) {
        Some(f) => f(args).await,
        None => {
            let value = invoke(callable, args.clone()).await?;
            Ok((value, args))
        }
    }
}

impl Object for Closure {
    fn class(&self) -> &str {
        "Closure"
    }

    fn call<'a>(&'a self, method: &'a str, args: Vec<Value>) -> BoxFuture<'a, Result<Value>> {
        let f = self.0.clone();
        Box::pin(async move {
            match method {
                "__invoke" | "call" => f(args).await,
                other => Err(Error::of("Error", format!("Call to undefined method Closure::{other}()"))),
            }
        })
    }
}

impl Value {
    pub fn closure<F, Fut>(f: F) -> Value
    where
        F: Fn(Vec<Value>) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = Result<Value>> + Send + 'static,
    {
        Value::Object(ObjectRef::new(Closure(Arc::new(move |args| Box::pin(f(args))))))
    }

    pub fn closure_ref<F, Fut>(f: F) -> Value
    where
        F: Fn(Vec<Value>) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = Result<(Value, Vec<Value>)>> + Send + 'static,
    {
        let function: Arc<RefClosureFn> = Arc::new(move |args| Box::pin(f(args)));
        let object = ObjectRef::new(RefClosure(function.clone()));
        let address = Arc::as_ptr(&object.0) as *const () as usize;
        REF_CLOSURES.lock().expect("ref closures").push((address, Arc::downgrade(&function)));
        Value::Object(object)
    }

    pub fn sync_closure(f: impl Fn(Vec<Value>) -> Result<Value> + Send + Sync + 'static) -> Value {
        let f = Arc::new(f);
        Value::closure(move |args| {
            let f = f.clone();
            async move { f(args) }
        })
    }
}

pub async fn invoke(callable: &Value, args: Vec<Value>) -> Result<Value> {
    match callable {
        Value::Object(o) => o.call("__invoke", args).await,
        Value::Str(name) if crate::builtins::is_known_function(name) => crate::builtins::dispatch(name, args).await,
        Value::Str(name) => match resolver() {
            Some(resolve) => resolve(name.clone(), args).await,
            None => crate::builtins::dispatch(name, args).await,
        },
        Value::Array(a) if a.len() == 2 && matches!(a.get(&Value::Int(0)), Some(Value::Str(_))) => {
            let class = a.get(&Value::Int(0)).map(Value::to_php_string).unwrap_or_default();
            let method = a.get(&Value::Int(1)).map(Value::to_php_string).unwrap_or_default();
            match resolver() {
                Some(resolve) => resolve(format!("{class}::{method}"), args).await,
                None => Err(Error::type_error(format!("{class}::{method} is not callable"))),
            }
        }
        Value::Array(a) if a.len() == 2 => {
            let target = a.get(&Value::Int(0)).cloned().unwrap_or_default();
            let method = a.get(&Value::Int(1)).map(Value::to_php_string).unwrap_or_default();
            target.call(&method, args).await
        }
        other => Err(Error::type_error(format!("{} is not callable", other.type_name()))),
    }
}

pub fn arg(args: &[Value], i: usize) -> Value {
    args.get(i).cloned().unwrap_or_default()
}

pub type Resolver = fn(String, Vec<Value>) -> BoxFuture<'static, Result<Value>>;

static RESOLVER: std::sync::RwLock<Option<Resolver>> = std::sync::RwLock::new(None);

pub fn set_resolver(resolver: Resolver) {
    *RESOLVER.write().expect("resolver") = Some(resolver);
}

fn resolver() -> Option<Resolver> {
    *RESOLVER.read().expect("resolver")
}

static EXISTS: std::sync::RwLock<Option<fn(&str) -> bool>> = std::sync::RwLock::new(None);

pub fn set_function_exists(check: fn(&str) -> bool) {
    *EXISTS.write().expect("exists") = Some(check);
}

static LIST: std::sync::RwLock<Option<fn() -> Vec<String>>> = std::sync::RwLock::new(None);

pub fn set_function_list(list: fn() -> Vec<String>) {
    *LIST.write().expect("list") = Some(list);
}

pub fn user_function_names() -> Vec<String> {
    LIST.read().expect("list").map(|list| list()).unwrap_or_default()
}

pub fn user_function_exists(name: &str) -> bool {
    EXISTS.read().expect("exists").is_some_and(|check| check(name))
}
