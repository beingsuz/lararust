use std::sync::Arc;

use crate::class::{ClassDef, Ctx, MethodInfo, Visibility, insert_class};
use crate::object::BoxFuture;
use crate::{Error, Object, ObjectRef, Result, Value, arg};

type BoundFn = dyn Fn(Ctx, Vec<Value>) -> BoxFuture<'static, Result<(Value, Vec<Value>)>> + Send + Sync;

pub struct BoundClosure {
    function: Arc<BoundFn>,
    ctx: Ctx,
    is_static: bool,
}

impl BoundClosure {
    pub async fn invoke_with_refs(&self, args: Vec<Value>) -> Result<(Value, Vec<Value>)> {
        (self.function)(self.ctx.clone(), args).await
    }

    fn rebound(&self, this: Value, scope: Option<Value>) -> Result<Value> {
        if self.is_static && !this.is_null() {
            return Err(Error::of("Error", "Cannot bind an instance to a static closure"));
        }
        let scope_name = match scope {
            Some(Value::Object(o)) => Some(o.class().to_owned()),
            Some(Value::Str(s)) if s != "static" => Some(s.trim_start_matches('\\').to_owned()),
            _ => None,
        };
        let class = scope_name
            .as_deref()
            .and_then(crate::class::class)
            .map(|d| d.name)
            .unwrap_or(self.ctx.class);
        let static_class: Arc<str> = match (&this, &scope_name) {
            (Value::Object(o), _) => Arc::from(o.class()),
            (_, Some(scope)) => Arc::from(scope.as_str()),
            _ => self.ctx.static_class.clone(),
        };
        let ctx = Ctx { this, class, static_class };
        Ok(Value::Object(ObjectRef::new(BoundClosure { function: self.function.clone(), ctx, is_static: self.is_static })))
    }
}

impl Object for BoundClosure {
    fn class(&self) -> &str {
        "Closure"
    }

    fn call<'a>(&'a self, method: &'a str, args: Vec<Value>) -> BoxFuture<'a, Result<Value>> {
        Box::pin(async move {
            match method.to_ascii_lowercase().as_str() {
                "__invoke" => Ok(self.invoke_with_refs(args).await?.0),
                "call" => {
                    let this = arg(&args, 0);
                    let rest = args.into_iter().skip(1).collect();
                    let rebound = self.rebound(this.clone(), Some(this))?;
                    rebound.call("__invoke", rest).await
                }
                "bindto" => {
                    let scope = if args.len() > 1 { Some(arg(&args, 1)) } else { None };
                    self.rebound(arg(&args, 0), scope)
                }
                other => Err(Error::of("Error", format!("Call to undefined method Closure::{other}()"))),
            }
        })
    }

    fn as_bound_closure(&self) -> Option<&BoundClosure> {
        Some(self)
    }

    fn instance_of(&self, class: &str) -> bool {
        crate::object::same_class(class, "Closure")
    }
}

impl Value {
    pub fn closure_ctx<F, Fut>(ctx: Ctx, is_static: bool, f: F) -> Value
    where
        F: Fn(Ctx, Vec<Value>) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = Result<Value>> + Send + 'static,
    {
        let f = Arc::new(f);
        let function: Arc<BoundFn> = Arc::new(move |ctx, args: Vec<Value>| {
            let f = f.clone();
            let kept = args.clone();
            Box::pin(async move { Ok((f(ctx, args).await?, kept)) })
        });
        Value::Object(ObjectRef::new(BoundClosure { function, ctx, is_static }))
    }

    pub fn closure_ref_ctx<F, Fut>(ctx: Ctx, is_static: bool, f: F) -> Value
    where
        F: Fn(Ctx, Vec<Value>) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = Result<(Value, Vec<Value>)>> + Send + 'static,
    {
        let function: Arc<BoundFn> = Arc::new(move |ctx, args| Box::pin(f(ctx, args)));
        Value::Object(ObjectRef::new(BoundClosure { function, ctx, is_static }))
    }
}

fn bind(_: Ctx, args: Vec<Value>) -> BoxFuture<'static, Result<Value>> {
    Box::pin(async move {
        let closure = arg(&args, 0);
        let rest: Vec<Value> = args.into_iter().skip(1).collect();
        closure.call("bindTo", rest).await
    })
}

fn from_callable(_: Ctx, args: Vec<Value>) -> BoxFuture<'static, Result<Value>> {
    Box::pin(async move {
        let callable = arg(&args, 0);
        if matches!(&callable, Value::Object(o) if o.class() == "Closure") {
            return Ok(callable);
        }
        Ok(Value::closure(move |args| {
            let callable = callable.clone();
            async move { crate::invoke(&callable, args).await }
        }))
    })
}

fn methods(name: &str) -> Option<MethodInfo> {
    let func: crate::class::MethodFn = match name {
        "bind" => bind,
        "fromcallable" => from_callable,
        _ => return None,
    };
    Some(MethodInfo { func, is_static: true, visibility: Visibility::Public, class: "Closure" })
}

static CLOSURE: ClassDef = ClassDef { methods, ..ClassDef::new("Closure") };

pub fn register() {
    insert_class(&CLOSURE);
}
