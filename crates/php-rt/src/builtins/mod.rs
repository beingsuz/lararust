use crate::{Error, Result, Value};

pub fn count(v: &Value) -> Result<Value> {
    match v {
        Value::Array(a) => Ok(Value::Int(a.len() as i64)),
        other => Err(crate::Error::type_error(format!(
            "count(): Argument #1 ($value) must be of type Countable|array, {} given",
            other.type_name()
        ))),
    }
}

pub fn shortest_float(f: f64) -> String {
    if f.is_nan() {
        return "NAN".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "INF".into() } else { "-INF".into() };
    }
    if f == 0.0 {
        return if f.is_sign_negative() { "-0".into() } else { "0".into() };
    }
    let sci = format!("{f:e}");
    let (mantissa, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let sign = if mantissa.starts_with('-') { "-" } else { "" };
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    if exp < -4 || exp >= 17 {
        let (head, tail) = digits.split_at(1);
        let tail = if tail.is_empty() { "0" } else { tail };
        let esign = if exp < 0 { '-' } else { '+' };
        format!("{sign}{head}.{tail}E{esign}{}", exp.abs())
    } else if exp < 0 {
        format!("{sign}0.{}{digits}", "0".repeat((-exp - 1) as usize))
    } else {
        let point = exp as usize + 1;
        if digits.len() <= point {
            format!("{sign}{digits}{}", "0".repeat(point - digits.len()))
        } else {
            format!("{sign}{}.{}", &digits[..point], &digits[point..])
        }
    }
}

pub fn var_export_float(f: f64) -> String {
    let s = shortest_float(f);
    if s.contains(['.', 'E', 'N', 'I']) { s } else { format!("{s}.0") }
}

pub async fn dispatch(name: &str, args: Vec<Value>) -> Result<Value> {
    match name.trim_start_matches('\\').to_ascii_lowercase().as_str() {
        "count" => count(&crate::arg(&args, 0)),
        other => Err(Error::of("Error", format!("Call to undefined function {other}()"))),
    }
}
