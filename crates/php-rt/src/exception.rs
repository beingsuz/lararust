use std::sync::RwLock;

use crate::object::BoxFuture;
use crate::{Error, Object, ObjectRef, Result, Value};

pub struct ExceptionObject {
    class: String,
    message: String,
    code: i64,
    previous: RwLock<Value>,
}

impl Object for ExceptionObject {
    fn class(&self) -> &str {
        &self.class
    }

    fn get(&self, name: &str) -> Value {
        match name {
            "message" => Value::Str(self.message.clone()),
            "code" => Value::Int(self.code),
            _ => Value::Null,
        }
    }

    fn call<'a>(&'a self, method: &'a str, args: Vec<Value>) -> BoxFuture<'a, Result<Value>> {
        let _ = args;
        Box::pin(async move {
            match method.to_ascii_lowercase().as_str() {
                "getmessage" => Ok(Value::Str(self.message.clone())),
                "getcode" => Ok(Value::Int(self.code)),
                "getprevious" => Ok(self.previous.read().expect("previous").clone()),
                "gettraceasstring" => Ok(Value::Str(String::new())),
                "gettrace" => Ok(crate::arr![]),
                "getfile" => Ok(Value::Str(String::new())),
                "getline" => Ok(Value::Int(0)),
                "__tostring" => Ok(Value::Str(format!("{}: {}", self.class, self.message))),
                other => Err(Error::of("Error", format!("Call to undefined method {}::{other}()", self.class))),
            }
        })
    }

    fn to_string(&self) -> Option<String> {
        Some(format!("{}: {}", self.class, self.message))
    }
}

impl Value {
    pub fn new_exception(class: &str, args: Vec<Value>) -> Value {
        Value::Object(ObjectRef::new(ExceptionObject {
            class: class.trim_start_matches('\\').to_owned(),
            message: args.first().map(Value::to_php_string).unwrap_or_default(),
            code: args.get(1).map(Value::to_int).unwrap_or_default(),
            previous: RwLock::new(args.get(2).cloned().unwrap_or_default()),
        }))
    }

    pub fn from_error(error: &Error) -> Value {
        let code = match error {
            Error::Exception { code, .. } => *code,
            Error::Abort { status, .. } => i64::from(*status),
        };
        Value::new_exception(error.class(), vec![Value::Str(error.message().to_owned()), Value::Int(code)])
    }
}

impl Error {
    pub fn from_value(value: &Value) -> Error {
        match value {
            Value::Object(o) => Error::Exception {
                class: o.class().to_owned(),
                message: o.get("message").to_php_string(),
                code: o.get("code").to_int(),
            },
            other => Error::of("Error", format!("Can only throw objects, {} given", other.type_name())),
        }
    }
}
