use crate::Value;

pub fn bytes_to_string(bytes: Vec<u8>) -> String {
    match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
    }
}

pub fn str_value(bytes: Vec<u8>) -> Value {
    Value::Str(bytes_to_string(bytes))
}

pub fn find_bytes(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if from > haystack.len() {
        return None;
    }
    if needle.is_empty() {
        return Some(from);
    }
    haystack[from..]
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|p| p + from)
}

pub fn false_or_int(position: Option<usize>) -> Value {
    position.map_or(Value::Bool(false), |p| Value::Int(p as i64))
}

pub fn php_int(value: &Value) -> i64 {
    match value {
        Value::Str(s) => match crate::value::leading_numeric(s) {
            Some((crate::value::Numeric::Float(f), _)) if f.is_nan() => 0,
            Some((crate::value::Numeric::Float(f), _)) if f >= i64::MAX as f64 => i64::MAX,
            Some((crate::value::Numeric::Float(f), _)) if f <= i64::MIN as f64 => i64::MIN,
            _ => value.to_int(),
        },
        other => other.to_int(),
    }
}
