use super::support::{arity, bytes, float};
use crate::{Result, Value};

fn unary(name: &'static str, args: &[Value], apply: fn(f64) -> f64) -> Result<Value> {
    let a = arity(name, args, 1, 1)?;
    Ok(Value::Float(apply(float(&a, 0, "num")?)))
}

pub fn sin(args: &[Value]) -> Result<Value> {
    unary("sin", args, f64::sin)
}

pub fn cos(args: &[Value]) -> Result<Value> {
    unary("cos", args, f64::cos)
}

pub fn sqrt(args: &[Value]) -> Result<Value> {
    unary("sqrt", args, f64::sqrt)
}

pub fn deg2rad(args: &[Value]) -> Result<Value> {
    unary("deg2rad", args, |n| n / 180.0 * std::f64::consts::PI)
}

pub fn rad2deg(args: &[Value]) -> Result<Value> {
    unary("rad2deg", args, |n| n / std::f64::consts::PI * 180.0)
}

pub fn atan2(args: &[Value]) -> Result<Value> {
    let a = arity("atan2", args, 2, 2)?;
    Ok(Value::Float(float(&a, 0, "y")?.atan2(float(&a, 1, "x")?)))
}

pub fn fmod(args: &[Value]) -> Result<Value> {
    let a = arity("fmod", args, 2, 2)?;
    Ok(Value::Float(float(&a, 0, "num1")? % float(&a, 1, "num2")?))
}

pub fn pow(args: &[Value]) -> Result<Value> {
    let a = arity("pow", args, 2, 2)?;
    a.value(0).pow(&a.value(1))
}

pub fn is_finite(args: &[Value]) -> Result<Value> {
    let a = arity("is_finite", args, 1, 1)?;
    Ok(Value::Bool(float(&a, 0, "num")?.is_finite()))
}

pub fn is_infinite(args: &[Value]) -> Result<Value> {
    let a = arity("is_infinite", args, 1, 1)?;
    Ok(Value::Bool(float(&a, 0, "num")?.is_infinite()))
}

pub fn is_nan(args: &[Value]) -> Result<Value> {
    let a = arity("is_nan", args, 1, 1)?;
    Ok(Value::Bool(float(&a, 0, "num")?.is_nan()))
}

pub fn dechex(args: &[Value]) -> Result<Value> {
    let a = arity("dechex", args, 1, 1)?;
    Ok(Value::Str(format!("{:x}", a.int(0, "num")?)))
}

pub fn hexdec(args: &[Value]) -> Result<Value> {
    let a = arity("hexdec", args, 1, 1)?;
    let digits = a.string(0, "hex_string")?;
    let mut int: i64 = 0;
    let mut float: f64 = 0.0;
    let mut overflowed = false;
    for digit in digits.chars().filter_map(|c| c.to_digit(16)) {
        if overflowed {
            float = float * 16.0 + f64::from(digit);
        } else if let Some(next) = int.checked_mul(16).and_then(|n| n.checked_add(i64::from(digit))) {
            int = next;
        } else {
            overflowed = true;
            float = int as f64 * 16.0 + f64::from(digit);
        }
    }
    Ok(if overflowed { Value::Float(float) } else { Value::Int(int) })
}

pub fn chr(args: &[Value]) -> Result<Value> {
    let a = arity("chr", args, 1, 1)?;
    let byte = a.int(0, "codepoint")?.rem_euclid(256) as u8;
    Ok(Value::Str(crate::bytes::from_bytes(&[byte])))
}

pub fn ord(args: &[Value]) -> Result<Value> {
    let a = arity("ord", args, 1, 1)?;
    Ok(Value::Int(bytes(&a, 0, "character")?.first().copied().map_or(0, i64::from)))
}

pub fn is_countable(args: &[Value]) -> Result<Value> {
    let a = arity("is_countable", args, 1, 1)?;
    Ok(Value::Bool(match a.get(0) {
        Some(Value::Array(_)) => true,
        Some(Value::Object(o)) => o.instance_of("Countable"),
        _ => false,
    }))
}

pub fn is_iterable(args: &[Value]) -> Result<Value> {
    let a = arity("is_iterable", args, 1, 1)?;
    Ok(Value::Bool(match a.get(0) {
        Some(Value::Array(_)) => true,
        Some(Value::Object(o)) => {
            o.instance_of("Traversable") || o.instance_of("Iterator") || o.instance_of("IteratorAggregate") || o.0.as_generator().is_some()
        }
        _ => false,
    }))
}
