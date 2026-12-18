use crate::{Error, Result, Value};

fn given(value: &Value) -> String {
    match value {
        Value::Null => "null".into(),
        Value::Bool(_) => "bool".into(),
        Value::Int(_) => "int".into(),
        Value::Float(_) => "float".into(),
        Value::Str(_) => "string".into(),
        Value::Array(_) => "array".into(),
        Value::Object(o) => o.class().to_owned(),
    }
}

fn fits(value: &Value, name: &str) -> bool {
    match (name, value) {
        ("string", Value::Str(_)) | ("int", Value::Int(_)) | ("float", Value::Float(_)) | ("bool", Value::Bool(_)) => true,
        ("array", Value::Array(_)) | ("null", Value::Null) | ("mixed", _) => true,
        ("false", Value::Bool(false)) | ("true", Value::Bool(true)) => true,
        ("object", Value::Object(_)) => true,
        ("iterable", Value::Array(_)) => true,
        _ => false,
    }
}

fn is_numeric_text(text: &str) -> bool {
    Value::Str(text.to_owned()).is_numeric()
}

fn weak(value: &Value, name: &str) -> Option<Value> {
    match (name, value) {
        ("int", Value::Float(f)) if f.fract() == 0.0 && f.is_finite() => Some(Value::Int(*f as i64)),
        ("int", Value::Bool(b)) => Some(Value::Int(i64::from(*b))),
        ("int", Value::Str(s)) if is_numeric_text(s) => {
            let number = value.to_float();
            (number.fract() == 0.0).then(|| Value::Int(number as i64))
        }
        ("float", Value::Int(i)) => Some(Value::Float(*i as f64)),
        ("float", Value::Bool(b)) => Some(Value::Float(f64::from(u8::from(*b)))),
        ("float", Value::Str(s)) if is_numeric_text(s) => Some(Value::Float(value.to_float())),
        ("string", Value::Int(_) | Value::Float(_) | Value::Bool(_)) => Some(Value::Str(value.to_php_string())),
        ("string", Value::Object(o)) => o.to_string().map(Value::Str),
        ("bool", Value::Int(_) | Value::Float(_) | Value::Str(_)) => Some(Value::Bool(value.truthy())),
        _ => None,
    }
}

pub fn coerce_param(value: Value, spec: &str) -> Value {
    if !matches!(value, Value::Bool(_) | Value::Int(_) | Value::Float(_) | Value::Str(_)) {
        return value;
    }
    let names: Vec<String> = spec.split('|').map(|part| part.trim().trim_start_matches('?').to_ascii_lowercase()).collect();
    if names.iter().any(|n| fits(&value, n)) {
        return value;
    }
    for preferred in ["int", "float", "string", "bool"] {
        if names.iter().any(|n| n == preferred)
            && let Some(coerced) = weak(&value, preferred)
        {
            return coerced;
        }
    }
    value
}

pub fn coerce_return(outcome: Result<Value>, spec: &str, function: &str) -> Result<Value> {
    let value = outcome?;
    let mut names: Vec<String> = Vec::new();
    for part in spec.split('|') {
        match part.strip_prefix('?') {
            Some(inner) => {
                names.push(inner.to_ascii_lowercase());
                names.push("null".into());
            }
            None => names.push(part.to_ascii_lowercase()),
        }
    }
    if names.iter().any(|n| fits(&value, n)) {
        return Ok(value);
    }
    for preferred in ["int", "float", "string", "bool"] {
        if names.iter().any(|n| n == preferred)
            && let Some(coerced) = weak(&value, preferred)
        {
            return Ok(coerced);
        }
    }
    Err(Error::type_error(format!(
        "{function}(): Return value must be of type {spec}, {} returned",
        given(&value)
    )))
}
