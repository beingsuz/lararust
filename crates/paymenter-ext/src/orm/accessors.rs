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

pub async fn method(model: &ModelObject, class: &str, name: &str) -> Option<Result<Value>> {
    match (class, name) {
        ("App\\Models\\Invoice", "getroutekey") => {
            let number = model.fetch_attribute("number");
            Some(Ok(if number.truthy() { number } else { model.fetch_attribute("id") }))
        }
        _ => None,
    }
}

pub async fn unique_id(class: &str, column: &str) -> Result<Value> {
    let _ = (class, column);
    let ulid = laravel_rt::static_call("Illuminate\\Support\\Str", "ulid", vec![])
        .await
        .unwrap_or(Ok(Value::Null))?;
    Ok(Value::Str(ulid.to_php_string().to_ascii_lowercase()))
}
