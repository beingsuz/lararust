use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use crate::{Error, Result, Value};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub trait Object: Send + Sync {
    fn class(&self) -> &str;

    fn get(&self, name: &str) -> Value {
        let _ = name;
        Value::Null
    }

    fn fetch<'a>(&'a self, name: &'a str) -> BoxFuture<'a, Result<Value>> {
        Box::pin(async move { Ok(self.get(name)) })
    }

    fn fetch_quiet<'a>(&'a self, name: &'a str) -> BoxFuture<'a, Result<Value>> {
        self.fetch(name)
    }

    fn set(&self, name: &str, value: Value) -> Result<()> {
        let _ = value;
        Err(Error::exception(format!("cannot set {}::${name}", self.class())))
    }

    fn call<'a>(&'a self, method: &'a str, args: Vec<Value>) -> BoxFuture<'a, Result<Value>> {
        let _ = args;
        Box::pin(async move {
            Err(Error::of(
                "BadMethodCallException",
                format!("Call to undefined method {}::{method}()", self.class()),
            ))
        })
    }

    fn to_array(&self) -> Option<Value> {
        None
    }

    fn to_string(&self) -> Option<String> {
        None
    }

    fn instance_of(&self, class: &str) -> bool {
        same_class(self.class(), class)
    }

    fn clone_object(&self) -> Option<Value> {
        None
    }

    fn as_generator(&self) -> Option<&crate::Generator> {
        None
    }

    fn int_value(&self) -> Option<i64> {
        None
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        None
    }

    fn as_instance(&self) -> Option<&crate::Instance> {
        None
    }

    fn as_bound_closure(&self) -> Option<&crate::bound::BoundClosure> {
        None
    }

    fn unset(&self, name: &str) -> Result<()> {
        self.set(name, Value::Null)
    }
}

pub fn same_class(a: &str, b: &str) -> bool {
    a.trim_start_matches('\\').eq_ignore_ascii_case(b.trim_start_matches('\\'))
}

#[derive(Clone)]
pub struct ObjectRef(pub Arc<dyn Object>);

impl ObjectRef {
    pub fn new(object: impl Object + 'static) -> Self {
        Self(Arc::new(object))
    }

    pub fn class(&self) -> &str {
        self.0.class()
    }

    pub fn get(&self, name: &str) -> Value {
        self.0.get(name)
    }

    pub fn set(&self, name: &str, value: Value) -> Result<()> {
        self.0.set(name, value)
    }

    pub async fn fetch(&self, name: &str) -> Result<Value> {
        let object = self.0.clone();
        object.fetch(name).await
    }

    pub async fn fetch_quiet(&self, name: &str) -> Result<Value> {
        let object = self.0.clone();
        object.fetch_quiet(name).await
    }

    pub async fn call(&self, method: &str, args: Vec<Value>) -> Result<Value> {
        crate::exception::trace_call(self.class(), method, &args);
        let object = self.0.clone();
        object.call(method, args).await
    }

    pub fn to_array(&self) -> Option<Value> {
        self.0.to_array()
    }

    pub fn to_string(&self) -> Option<String> {
        self.0.to_string()
    }

    pub fn instance_of(&self, class: &str) -> bool {
        self.0.instance_of(class)
    }

    pub fn ptr_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl fmt::Debug for ObjectRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "object({})", self.class())
    }
}
