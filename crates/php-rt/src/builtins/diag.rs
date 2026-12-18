use crate::{Error, Value};

pub const E_WARNING: i64 = 2;

pub fn raise(severity: i64, message: impl Into<String>) -> Error {
    let message = message.into();
    let args = vec![Value::from(message.as_str()), Value::Int(0), Value::Int(severity)];
    match crate::class::block_on(crate::class::instantiate("ErrorException", args)) {
        Ok(object) => Error::from_value(&object),
        Err(_) => Error::of("ErrorException", message),
    }
}

pub fn warning(message: impl Into<String>) -> Error {
    raise(E_WARNING, message)
}
