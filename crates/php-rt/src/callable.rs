use std::sync::Arc;

use crate::object::BoxFuture;
use crate::{Error, Object, ObjectRef, Result, Value};

type ClosureFn = dyn Fn(Vec<Value>) -> BoxFuture<'static, Result<Value>> + Send + Sync;

pub struct Closure(Arc<ClosureFn>);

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
        Value::Str(name) => crate::builtins::dispatch(name, args).await,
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
