use super::args::Args;
use crate::{Result, Value};

pub fn is_array(args: &[Value]) -> Result<Value> {
    Ok(Value::Bool(matches!(Args::checked("is_array", args)?.get(0), Some(Value::Array(_)))))
}

pub fn is_string(args: &[Value]) -> Result<Value> {
    Ok(Value::Bool(matches!(Args::checked("is_string", args)?.get(0), Some(Value::Str(_)))))
}

pub fn is_int(args: &[Value]) -> Result<Value> {
    Ok(Value::Bool(matches!(Args::checked("is_int", args)?.get(0), Some(Value::Int(_)))))
}

pub fn is_integer(args: &[Value]) -> Result<Value> {
    is_int(args)
}

pub fn is_long(args: &[Value]) -> Result<Value> {
    is_int(args)
}

pub fn is_float(args: &[Value]) -> Result<Value> {
    Ok(Value::Bool(matches!(Args::checked("is_float", args)?.get(0), Some(Value::Float(_)))))
}

pub fn is_double(args: &[Value]) -> Result<Value> {
    is_float(args)
}

pub fn is_bool(args: &[Value]) -> Result<Value> {
    Ok(Value::Bool(matches!(Args::checked("is_bool", args)?.get(0), Some(Value::Bool(_)))))
}

pub fn is_null(args: &[Value]) -> Result<Value> {
    Ok(Value::Bool(Args::checked("is_null", args)?.value(0).is_null()))
}

pub fn is_object(args: &[Value]) -> Result<Value> {
    Ok(Value::Bool(matches!(Args::checked("is_object", args)?.get(0), Some(Value::Object(o)) if o.class() != RESOURCE)))
}

pub fn is_scalar(args: &[Value]) -> Result<Value> {
    Ok(Value::Bool(matches!(
        Args::checked("is_scalar", args)?.get(0),
        Some(Value::Int(_) | Value::Float(_) | Value::Str(_) | Value::Bool(_))
    )))
}

pub fn is_numeric(args: &[Value]) -> Result<Value> {
    Ok(Value::Bool(Args::checked("is_numeric", args)?.value(0).is_numeric()))
}

pub fn is_callable(args: &[Value]) -> Result<Value> {
    let has = |class_name: &str, method: &str| crate::class::find_method(class_name, method).is_some();
    let callable = match Args::checked("is_callable", args)?.value(0) {
        Value::Object(o) => o.class() == "Closure" || has(o.class(), "__invoke"),
        Value::Str(name) => match name.split_once("::") {
            Some((class_name, method)) => has(class_name, method) || has(class_name, "__callStatic"),
            None => super::function_exists(&[Value::Str(name.clone())]).is_ok_and(|v| v.truthy()),
        },
        Value::Array(a) if a.len() == 2 => {
            let method = a.get(&Value::Int(1)).map(Value::to_php_string).unwrap_or_default();
            match a.get(&Value::Int(0)) {
                Some(Value::Object(o)) => o.class() == "Closure" && method.eq_ignore_ascii_case("__invoke") || has(o.class(), &method) || has(o.class(), "__call"),
                Some(Value::Str(class_name)) => crate::class::class(class_name).is_some() && (has(class_name, &method) || has(class_name, "__callStatic")),
                _ => false,
            }
        }
        _ => false,
    };
    Ok(Value::Bool(callable))
}

pub fn gettype(args: &[Value]) -> Result<Value> {
    let name = match Args::checked("gettype", args)?.value(0) {
        Value::Null => "NULL",
        Value::Bool(_) => "boolean",
        Value::Int(_) => "integer",
        Value::Float(_) => "double",
        Value::Str(_) => "string",
        Value::Array(_) => "array",
        Value::Object(o) if o.class() == RESOURCE => "resource",
        Value::Object(_) => "object",
    };
    Ok(Value::Str(name.into()))
}

pub fn get_debug_type(args: &[Value]) -> Result<Value> {
    Ok(Value::Str(match Args::checked("get_debug_type", args)?.value(0) {
        Value::Object(o) if o.class() == RESOURCE => "resource (stream)".to_owned(),
        Value::Object(o) => o.class().to_owned(),
        other => other.type_name().to_owned(),
    }))
}

const RESOURCE: &str = "__StreamResource";
