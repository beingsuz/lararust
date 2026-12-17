use php_rt::{Result, Value};

use super::meta::ModelMeta;
use crate::runtime::runtime;

fn date_cast(meta: &ModelMeta, column: &str) -> Option<&'static str> {
    let cast = meta.casts.get(column).map(String::as_str).unwrap_or_default();
    let base = cast.split(':').next().unwrap_or_default();
    match base {
        "date" | "immutable_date" => Some("date"),
        "datetime" | "immutable_datetime" | "timestamp" | "custom_datetime" => Some("datetime"),
        _ if meta.timestamps && matches!(column, "created_at" | "updated_at") => Some("datetime"),
        _ if column == "deleted_at" => Some("datetime"),
        _ => None,
    }
}

pub async fn get(meta: &ModelMeta, column: &str, raw: Value) -> Result<Value> {
    if raw.is_null() {
        return Ok(raw);
    }
    if let Some(kind) = date_cast(meta, column) {
        let carbon = laravel_rt::static_call("Carbon\\Carbon", "parse", vec![raw.clone()])
            .await
            .unwrap_or(Ok(raw))?;
        return if kind == "date" { carbon.call("startOfDay", vec![]).await } else { Ok(carbon) };
    }
    let Some(cast) = meta.casts.get(column) else {
        return Ok(raw);
    };
    let (base, argument) = cast.split_once(':').unwrap_or((cast.as_str(), ""));
    Ok(match base {
        "int" | "integer" => Value::Int(raw.to_int()),
        "real" | "float" | "double" => Value::Float(raw.to_float()),
        "bool" | "boolean" => Value::Bool(raw.truthy()),
        "string" => Value::Str(raw.to_php_string()),
        "decimal" => {
            let places = argument.parse::<usize>().unwrap_or(2);
            Value::Str(format!("{:.*}", places, raw.to_float()))
        }
        "array" | "json" | "object" => decode_json(&raw),
        "collection" => laravel_rt::collection(decode_json(&raw)),
        "encrypted" => Value::Str(runtime()?.decrypt(&raw.to_php_string())?),
        "encrypted:array" | "encrypted:json" => {
            decode_json(&Value::Str(runtime()?.decrypt(&raw.to_php_string())?))
        }
        _ => raw,
    })
}

fn decode_json(raw: &Value) -> Value {
    match raw {
        Value::Str(s) => serde_json::from_str::<serde_json::Value>(s).map(Value::from).unwrap_or(Value::Null),
        other => other.clone(),
    }
}

pub async fn set(meta: &ModelMeta, column: &str, value: Value) -> Result<Value> {
    if let Value::Object(o) = &value
        && (o.class().contains("Carbon") || o.class().contains("DateTime"))
    {
        let format = if date_cast(meta, column) == Some("date") { "Y-m-d" } else { "Y-m-d H:i:s" };
        return value.call("format", vec![Value::from(format)]).await;
    }
    let cast = meta.casts.get(column).map(String::as_str).unwrap_or_default();
    let base = cast.split(':').next().unwrap_or_default();
    Ok(match (base, &value) {
        ("array" | "json" | "object" | "collection", Value::Array(_) | Value::Object(_)) => {
            Value::Str(value.to_json().to_string())
        }
        ("bool" | "boolean", _) if !value.is_null() => Value::Int(i64::from(value.truthy())),
        (_, Value::Bool(b)) => Value::Int(i64::from(*b)),
        _ => value,
    })
}
