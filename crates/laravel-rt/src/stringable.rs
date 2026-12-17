use php_rt::{BoxFuture, Error, Object, ObjectRef, Result, Value};

use crate::collection::Collection;
use crate::util::{STRINGABLE_CLASS, arg, flag, int_or, is_closure, text};

pub struct Stringable {
    value: String,
}

impl Stringable {
    pub fn value(value: String) -> Value {
        Value::Object(ObjectRef::new(Stringable { value }))
    }
}

impl Object for Stringable {
    fn class(&self) -> &str {
        STRINGABLE_CLASS
    }

    fn to_string(&self) -> Option<String> {
        Some(self.value.clone())
    }

    fn call<'a>(&'a self, method: &'a str, args: Vec<Value>) -> BoxFuture<'a, Result<Value>> {
        Box::pin(async move { dispatch(&self.value, method, args).await })
    }
}

const SUBJECT_THIRD: &[&str] = &["replace", "replaceFirst", "replaceLast", "replaceStart", "replaceEnd"];
const SUBJECT_SECOND: &[&str] = &["remove", "swap", "is", "isMatch", "match"];

async fn dispatch(value: &str, method: &str, a: Vec<Value>) -> Result<Value> {
    if let Some(result) = own_methods(value, method, &a).await {
        return result;
    }
    let args = with_subject(value, method, a);
    match crate::str::call(method, &args) {
        Some(result) => result.map(wrap_result),
        None => Err(Error::of(
            "BadMethodCallException",
            format!("Method {STRINGABLE_CLASS}::{method} does not exist."),
        )),
    }
}

fn with_subject(value: &str, method: &str, a: Vec<Value>) -> Vec<Value> {
    let subject = Value::Str(value.to_owned());
    if SUBJECT_THIRD.contains(&method) {
        let mut out = vec![arg(&a, 0), arg(&a, 1), subject];
        out.extend(a.into_iter().skip(2));
        return out;
    }
    if SUBJECT_SECOND.contains(&method) {
        let mut out = vec![arg(&a, 0), subject];
        out.extend(a.into_iter().skip(1));
        return out;
    }
    let mut out = vec![subject];
    out.extend(a);
    out
}

fn wrap_result(result: Value) -> Value {
    match result {
        Value::Str(s) => Stringable::value(s),
        Value::Array(items) => Collection::make(items),
        other => other,
    }
}

async fn own_methods(value: &str, method: &str, a: &[Value]) -> Option<Result<Value>> {
    let out = match method {
        "toString" | "__toString" | "jsonSerialize" => Value::Str(value.to_owned()),
        "value" => Value::Str(value.to_owned()),
        "append" => Stringable::value(format!("{value}{}", joined(a))),
        "prepend" => Stringable::value(format!("{}{value}", joined(a))),
        "newLine" => Stringable::value(format!("{value}{}", "\n".repeat(int_or(a, 0, 1).max(0) as usize))),
        "exactly" => Value::Bool(value == text(a, 0)),
        "isEmpty" => Value::Bool(value.is_empty()),
        "isNotEmpty" => Value::Bool(!value.is_empty()),
        "explode" => explode(value, a),
        "toInteger" => Value::Int(Value::Str(value.to_owned()).to_int()),
        "toFloat" => Value::Float(Value::Str(value.to_owned()).to_float()),
        "toBoolean" => Value::Bool(matches!(value.to_lowercase().as_str(), "1" | "true" | "on" | "yes")),
        "lines" => list_of_lines(value),
        "test" => Value::Bool(crate::str::call("isMatch", &[arg(a, 0), Value::Str(value.to_owned())])?.ok()?.truthy()),
        "pipe" => return Some(php_rt::invoke(&arg(a, 0), vec![self_value(value)]).await.map(wrap_scalar)),
        "tap" => {
            if let Err(e) = php_rt::invoke(&arg(a, 0), vec![self_value(value)]).await {
                return Some(Err(e));
            }
            self_value(value)
        }
        "when" | "unless" => return Some(conditional(value, a, method == "when").await),
        _ => return None,
    };
    Some(Ok(out))
}

fn self_value(value: &str) -> Value {
    Stringable::value(value.to_owned())
}

fn wrap_scalar(result: Value) -> Value {
    match result {
        Value::Str(s) => Stringable::value(s),
        other => other,
    }
}

fn joined(a: &[Value]) -> String {
    a.iter().map(Value::to_php_string).collect()
}

fn explode(value: &str, a: &[Value]) -> Value {
    let delimiter = text(a, 0);
    let parts: Vec<Value> = match a.get(1).map(Value::to_int) {
        Some(limit) if limit > 0 => value.splitn(limit as usize, &delimiter).map(|s| Value::Str(s.to_owned())).collect(),
        _ => value.split(&delimiter).map(|s| Value::Str(s.to_owned())).collect(),
    };
    Collection::from_array(php_rt::Array::from_values(parts))
}

fn list_of_lines(value: &str) -> Value {
    Collection::from_array(php_rt::Array::from_values(value.lines().map(|l| Value::Str(l.to_owned()))))
}

async fn conditional(value: &str, a: &[Value], expect: bool) -> Result<Value> {
    let mut condition = arg(a, 0);
    if is_closure(&condition) {
        condition = php_rt::invoke(&condition, vec![self_value(value)]).await?;
    }
    let branch = if flag(&[condition.clone()], 0) == expect { arg(a, 1) } else { arg(a, 2) };
    if branch.is_null() {
        return Ok(self_value(value));
    }
    let out = php_rt::invoke(&branch, vec![self_value(value), condition]).await?;
    Ok(if out.is_null() { self_value(value) } else { wrap_scalar(out) })
}
