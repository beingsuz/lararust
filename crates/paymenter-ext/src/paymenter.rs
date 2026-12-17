use std::sync::Arc;

use php_rt::{BoxFuture, Object, ObjectRef, Result, Value};

pub struct Opaque {
    class: String,
}

impl Object for Opaque {
    fn class(&self) -> &str {
        &self.class
    }
}

pub struct HtmlString {
    html: String,
}

impl Object for HtmlString {
    fn class(&self) -> &str {
        "Illuminate\\Support\\HtmlString"
    }

    fn call<'a>(&'a self, method: &'a str, _args: Vec<Value>) -> BoxFuture<'a, Result<Value>> {
        Box::pin(async move {
            match method.to_ascii_lowercase().as_str() {
                "tohtml" | "__tostring" => Ok(Value::Str(self.html.clone())),
                "isempty" => Ok(Value::Bool(self.html.is_empty())),
                "isnotempty" => Ok(Value::Bool(!self.html.is_empty())),
                _ => Err(php_rt::Error::of(
                    "BadMethodCallException",
                    format!("Call to undefined method Illuminate\\Support\\HtmlString::{method}()"),
                )),
            }
        })
    }

    fn to_string(&self) -> Option<String> {
        Some(self.html.clone())
    }
}

pub async fn static_call(class: &str, method: &str, args: Vec<Value>) -> Option<Result<Value>> {
    match class {
        "Illuminate\\Support\\Facades\\Crypt" | "Crypt" => crate::crypt::static_call(method, &args).await,
        _ => None,
    }
}

pub async fn new_object(class: &str, args: Vec<Value>) -> Option<Result<Value>> {
    if class == "Illuminate\\Support\\HtmlString" {
        let html = args.first().map(Value::to_php_string).unwrap_or_default();
        return Some(Ok(Value::Object(ObjectRef(Arc::new(HtmlString { html })))));
    }
    if class.starts_with("App\\Rules\\") {
        return Some(Ok(Value::Object(ObjectRef(Arc::new(Opaque { class: class.to_owned() })))));
    }
    None
}
