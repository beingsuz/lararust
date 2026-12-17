mod accessors;
mod builder;
mod cast;
pub mod meta;
mod model;

use php_rt::{Result, Value};

pub use builder::{BuilderObject, Query};
pub use model::ModelObject;

pub async fn now_string() -> Result<Value> {
    let now = laravel_rt::function("now", vec![]).await.unwrap_or(Ok(Value::Null))?;
    now.call("format", vec![Value::from("Y-m-d H:i:s")]).await
}

pub async fn static_call(class: &str, method: &str, args: Vec<Value>) -> Option<Result<Value>> {
    let meta = meta::get(class)?;
    let builder = BuilderObject::wrap(Query::new(meta));
    Some(builder.call(method, args).await)
}

pub async fn new_object(class: &str, args: Vec<Value>) -> Option<Result<Value>> {
    let meta = meta::get(class)?;
    let model = ModelObject::fresh(meta);
    if let Some(attributes) = args.into_iter().next() {
        if let Err(e) = model.call("fill", vec![attributes]).await {
            return Some(Err(e));
        }
    }
    Some(Ok(model))
}

pub async fn parent_call(this: &Value, parent: &str, method: &str, args: Vec<Value>) -> Option<Result<Value>> {
    let _ = (this, method, args);
    if parent.eq_ignore_ascii_case("Illuminate\\Database\\Eloquent\\Model") {
        return Some(Err(php_rt::Error::of(
            "LararustUnsupported",
            "translated classes extending Eloquent Model are registered as models, not called through parent",
        )));
    }
    None
}
