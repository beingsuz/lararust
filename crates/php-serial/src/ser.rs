use std::io::Write as _;

use crate::value::{Key, Value};

pub fn serialize(value: &Value) -> Vec<u8> {
    let mut out = Vec::new();
    write_value(&mut out, value);
    out
}

pub fn serialize_string(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() + 16);
    write_str(&mut out, bytes);
    out
}

fn write_str(out: &mut Vec<u8>, bytes: &[u8]) {
    let _ = write!(out, "s:{}:\"", bytes.len());
    out.extend_from_slice(bytes);
    out.extend_from_slice(b"\";");
}

fn write_key(out: &mut Vec<u8>, key: &Key) {
    match key {
        Key::Int(n) => {
            let _ = write!(out, "i:{n};");
        }
        Key::Str(bytes) => write_str(out, bytes),
    }
}

fn write_entries(out: &mut Vec<u8>, entries: &[(Key, Value)]) {
    let _ = write!(out, "{}:{{", entries.len());
    for (key, value) in entries {
        write_key(out, key);
        write_value(out, value);
    }
    out.push(b'}');
}

fn write_value(out: &mut Vec<u8>, value: &Value) {
    match value {
        Value::Null => out.extend_from_slice(b"N;"),
        Value::Bool(b) => {
            let _ = write!(out, "b:{};", u8::from(*b));
        }
        Value::Int(n) => {
            let _ = write!(out, "i:{n};");
        }
        Value::Float(f) => {
            let _ = write!(out, "d:{};", php_float(*f));
        }
        Value::Str(bytes) => write_str(out, bytes),
        Value::Array(entries) => {
            out.extend_from_slice(b"a:");
            write_entries(out, entries);
        }
        Value::Object { class, props } => {
            let _ = write!(out, "O:{}:\"", class.len());
            out.extend_from_slice(class);
            out.extend_from_slice(b"\":");
            write_entries(out, props);
        }
        Value::Custom { class, data } => {
            let _ = write!(out, "C:{}:\"", class.len());
            out.extend_from_slice(class);
            let _ = write!(out, "\":{}:{{", data.len());
            out.extend_from_slice(data);
            out.push(b'}');
        }
        Value::Enum(name) => {
            let _ = write!(out, "E:{}:\"", name.len());
            out.extend_from_slice(name);
            out.extend_from_slice(b"\";");
        }
    }
}

pub(crate) fn php_float(f: f64) -> String {
    if f.is_nan() {
        return "NAN".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "INF".into() } else { "-INF".into() };
    }
    if f == 0.0 {
        return if f.is_sign_negative() { "-0".into() } else { "0".into() };
    }
    let scientific = format!("{:e}", f.abs());
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let point = exponent + 1;
    let sign = if f < 0.0 { "-" } else { "" };
    if !(-3..=17).contains(&point) {
        let (first, rest) = digits.split_at(1);
        let rest = if rest.is_empty() { "0" } else { rest };
        let exp_sign = if exponent < 0 { "-" } else { "+" };
        return format!("{sign}{first}.{rest}E{exp_sign}{}", exponent.abs());
    }
    if point <= 0 {
        return format!("{sign}0.{}{digits}", "0".repeat(point.unsigned_abs() as usize));
    }
    let point = point as usize;
    if digits.len() <= point {
        format!("{sign}{digits}{}", "0".repeat(point - digits.len()))
    } else {
        format!("{sign}{}.{}", &digits[..point], &digits[point..])
    }
}
