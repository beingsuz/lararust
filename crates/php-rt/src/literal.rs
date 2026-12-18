use serde_json::Value as Json;

use crate::{Array, Value};

pub fn literal(source: &str) -> Value {
    literal_with(source, &[])
}

pub fn literal_with(source: &str, bindings: &[(&str, Value)]) -> Value {
    serde_json::from_str::<Json>(source).map(|json| convert(&json, bindings)).unwrap_or_default()
}

fn convert(json: &Json, bindings: &[(&str, Value)]) -> Value {
    match json {
        Json::Null => Value::Null,
        Json::Bool(b) => Value::Bool(*b),
        Json::Number(n) => n.as_i64().map(Value::Int).unwrap_or_else(|| Value::Float(n.as_f64().unwrap_or_default())),
        Json::String(s) => Value::from(s.as_str()),
        Json::Array(_) => Value::Null,
        Json::Object(map) => {
            if let Some(Json::Array(pairs)) = map.get("a") {
                let mut out = Array::new();
                for pair in pairs {
                    let Json::Array(pair) = pair else { continue };
                    let value = pair.get(1).map(|v| convert(v, bindings)).unwrap_or_default();
                    match pair.first() {
                        Some(Json::Null) | None => out.push(value),
                        Some(key) => out.insert(convert(key, bindings), value),
                    }
                }
                Value::from(out)
            } else if let Some(Json::Array(parts)) = map.get("c") {
                Value::Str(parts.iter().map(|p| convert(p, bindings).to_php_string()).collect())
            } else if let Some(Json::String(dir)) = map.get("d") {
                Value::from(crate::sapi::path(dir))
            } else if let Some(Json::String(name)) = map.get("v") {
                bindings.iter().find(|(n, _)| n == name).map(|(_, v)| v.clone()).unwrap_or_default()
            } else if let Some(f) = map.get("f") {
                Value::Float(f.as_f64().unwrap_or_default())
            } else {
                Value::Null
            }
        }
    }
}
