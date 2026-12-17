use php_rt::{Result, Value};

use super::ModelObject;

pub async fn get(model: &ModelObject, class: &str, name: &str) -> Option<Result<Value>> {
    match (class, name) {
        ("App\\Models\\User", "name") => Some(user_name(model).await),
        _ => None,
    }
}

async fn user_name(model: &ModelObject) -> Result<Value> {
    let first = model.fetch_attribute("first_name");
    let last = model.fetch_attribute("last_name");
    let full = format!("{} {}", first.to_php_string(), last.to_php_string());
    if full.is_empty() || full == "0" {
        return Ok(model.fetch_attribute("email"));
    }
    Ok(Value::Str(full))
}
