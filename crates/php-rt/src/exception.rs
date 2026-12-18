use std::sync::RwLock;

use crate::object::BoxFuture;
use crate::{Error, Object, ObjectRef, Result, Value};

pub struct ExceptionObject {
    class: String,
    message: String,
    code: i64,
    previous: RwLock<Value>,
    response: Value,
}

impl Object for ExceptionObject {
    fn class(&self) -> &str {
        &self.class
    }

    fn get(&self, name: &str) -> Value {
        match name {
            "message" => Value::Str(self.message.clone()),
            "code" => Value::Int(self.code),
            "response" => self.response.clone(),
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
            response: Value::Null,
        }))
    }

    pub fn try_new_exception(class: &str, args: Vec<Value>) -> Result<Value> {
        let base = if class.trim_start_matches('\\').ends_with("Error") && !class.ends_with("ErrorException") { "Error" } else { "Exception" };
        validate_exception_args(base, &args)?;
        Ok(Self::new_exception(class, args))
    }
}

pub fn validate_exception_args(base: &str, args: &[Value]) -> Result<()> {
    {
        if let Some(message) = args.first()
            && matches!(message, Value::Array(_))
        {
            return Err(Error::type_error(format!(
                "{base}::__construct(): Argument #1 ($message) must be of type string, array given"
            )));
        }
        if let Some(code) = args.get(1) {
            let accepted = match code {
                Value::Null | Value::Int(_) | Value::Bool(_) => true,
                Value::Float(f) => f.fract() == 0.0,
                Value::Str(_) => code.is_numeric(),
                _ => false,
            };
            if !accepted {
                return Err(Error::type_error(format!(
                    "{base}::__construct(): Argument #2 ($code) must be of type int, {} given",
                    match code {
                        Value::Object(o) => o.class().to_owned(),
                        other => other.type_name().to_owned(),
                    }
                )));
            }
        }
        Ok(())
    }
}

impl Value {
    pub fn from_error(error: &Error) -> Value {
        if let Some(thrown) = error.thrown() {
            return thrown.clone();
        }
        if crate::class::class(error.class()).is_some() {
            let code = match error {
                Error::Exception { code, .. } => *code,
                Error::Abort { status, .. } => i64::from(*status),
            };
            let args = vec![Value::Str(error.message().to_owned()), Value::Int(code)];
            if let Ok(object) = crate::class::block_on(crate::class::instantiate(error.class(), args)) {
                if let Some(response) = error.response() {
                    crate::class::put(&object, "response", response.clone());
                }
                return object;
            }
        }
        let code = match error {
            Error::Exception { code, .. } => *code,
            Error::Abort { status, .. } => i64::from(*status),
        };
        Value::Object(ObjectRef::new(ExceptionObject {
            class: error.class().trim_start_matches('\\').to_owned(),
            message: error.message().to_owned(),
            code,
            previous: RwLock::new(Value::Null),
            response: error.response().cloned().unwrap_or_default(),
        }))
    }
}

impl Error {
    pub fn from_value(value: &Value) -> Error {
        match value {
            Value::Object(o) => Error::Exception {
                class: o.class().to_owned(),
                message: o.get("message").to_php_string(),
                code: o.get("code").to_int(),
                response: Some(o.get("response")).filter(|r| !r.is_null()).map(Box::new),
                thrown: o.0.as_instance().map(|_| Box::new(value.clone())),
            },
            other => Error::of("Error", format!("Can only throw objects, {} given", other.type_name())),
        }
    }
}

pub fn trace(class: &str, message: &str) {
    static TRACE: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    let level = *TRACE.get_or_init(|| std::env::var("LARARUST_TRACE_EXCEPTIONS").ok().and_then(|v| v.parse().ok()).unwrap_or(0));
    if level == 0 {
        return;
    }
    eprintln!("[exception] {class}: {message}");
    if level < 2 {
        return;
    }
    let backtrace = std::backtrace::Backtrace::force_capture().to_string();
    let mut shown = 0;
    let mut last = String::new();
    for line in backtrace.lines() {
        let Some(frame) = line.trim().split_once(": ").map(|(_, f)| f) else { continue };
        if !frame.contains("phpapp_") {
            continue;
        }
        let cleaned: String = frame
            .split("::")
            .filter(|part| !part.starts_with('{') && !part.starts_with('h') || part.len() != 17)
            .filter(|part| !part.starts_with("{closure"))
            .collect::<Vec<_>>()
            .join("::");
        if cleaned == last {
            continue;
        }
        eprintln!("    at {cleaned}");
        last = cleaned;
        shown += 1;
        if shown >= 12 {
            break;
        }
    }
}

pub fn trace_call(class: &str, method: &str, args: &[crate::Value]) {
    static FILTER: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    let Some(filter) = FILTER.get_or_init(|| std::env::var("LARARUST_TRACE_CALLS").ok().filter(|f| !f.is_empty()).map(|f| f.to_ascii_lowercase())) else { return };
    let label = format!("{class}::{method}");
    if !label.to_ascii_lowercase().contains(filter.as_str()) {
        return;
    }
    let shown: Vec<String> = args
        .iter()
        .take(3)
        .map(|a| match a {
            crate::Value::Str(s) => format!("{:?}", s.chars().take(60).collect::<String>()),
            crate::Value::Object(o) => format!("object({})", o.class()),
            crate::Value::Array(a) => format!("array({})", a.len()),
            other => other.to_php_string(),
        })
        .collect();
    eprintln!("[call] {label}({})", shown.join(", "));
}
