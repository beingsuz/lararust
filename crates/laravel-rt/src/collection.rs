use std::sync::{Arc, Mutex, Weak};

use php_rt::{Array, BoxFuture, Error, Object, ObjectRef, Result, Value};

use crate::util::{COLLECTION_CLASS, json_encode};
use crate::{collection_basic, collection_callbacks, collection_query, collection_sort};

pub struct Collection {
    items: Mutex<Arc<Array>>,
    me: Weak<Collection>,
}

impl Collection {
    pub fn make(items: Arc<Array>) -> Value {
        let arc = Arc::new_cyclic(|me| Collection { items: Mutex::new(items), me: me.clone() });
        Value::Object(ObjectRef(arc))
    }

    pub fn from_array(array: Array) -> Value {
        Self::make(Arc::new(array))
    }

    pub fn items(&self) -> Arc<Array> {
        self.items.lock().expect("collection lock").clone()
    }

    pub fn replace(&self, items: Array) {
        *self.items.lock().expect("collection lock") = Arc::new(items);
    }

    pub fn this(&self) -> Value {
        match self.me.upgrade() {
            Some(arc) => Value::Object(ObjectRef(arc)),
            None => Collection::make(self.items()),
        }
    }

    pub fn fresh(&self, items: Array) -> Value {
        Collection::from_array(items)
    }

    pub fn to_array_value(&self) -> Value {
        let mut out = Array::new();
        for (key, value) in self.items().iter() {
            out.insert_key(key.clone(), convert_nested(value));
        }
        Value::from(out)
    }
}

fn convert_nested(value: &Value) -> Value {
    match value {
        Value::Object(o) if o.class() == COLLECTION_CLASS => o.to_array().unwrap_or_default(),
        other => other.clone(),
    }
}

impl Object for Collection {
    fn class(&self) -> &str {
        COLLECTION_CLASS
    }

    fn get(&self, name: &str) -> Value {
        match name {
            "__items" => Value::Array(self.items()),
            other => self.items().get(&Value::Str(other.to_owned())).cloned().unwrap_or_default(),
        }
    }

    fn to_array(&self) -> Option<Value> {
        Some(self.to_array_value())
    }

    fn to_string(&self) -> Option<String> {
        Some(json_encode(&self.to_array_value(), false))
    }

    fn call<'a>(&'a self, method: &'a str, args: Vec<Value>) -> BoxFuture<'a, Result<Value>> {
        Box::pin(async move { dispatch(self, method, args).await })
    }
}

async fn dispatch(c: &Collection, method: &str, args: Vec<Value>) -> Result<Value> {
    if let Some(result) = collection_basic::call(c, method, &args).await {
        return result;
    }
    if let Some(result) = collection_query::call(c, method, &args).await {
        return result;
    }
    if let Some(result) = collection_callbacks::call(c, method, &args).await {
        return result;
    }
    if let Some(result) = collection_sort::call(c, method, &args).await {
        return result;
    }
    Err(Error::of(
        "BadMethodCallException",
        format!("Method {COLLECTION_CLASS}::{method} does not exist."),
    ))
}
