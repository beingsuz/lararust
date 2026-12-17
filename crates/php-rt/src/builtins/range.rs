use super::args::Args;
use super::array::array_value;
use crate::value::{Numeric, numeric_string};
use crate::{Array, Error, Result, Value};

enum Endpoint {
    Int(i64),
    Float(f64),
}

fn numeric_endpoint(value: &Value) -> Endpoint {
    match value {
        Value::Int(i) => Endpoint::Int(*i),
        Value::Float(f) => Endpoint::Float(*f),
        Value::Str(s) => match numeric_string(s) {
            Some(Numeric::Int(i)) => Endpoint::Int(i),
            Some(Numeric::Float(f)) => Endpoint::Float(f),
            None => Endpoint::Int(0),
        },
        other => Endpoint::Int(other.to_int()),
    }
}

fn is_character_range(start: &Value, end: &Value) -> Option<(u8, u8)> {
    let (Value::Str(x), Value::Str(y)) = (start, end) else { return None };
    let (first, second) = (*x.as_bytes().first()?, *y.as_bytes().first()?);
    let single_bytes = x.len() == 1 && y.len() == 1;
    let both_numeric = numeric_string(x).is_some() && numeric_string(y).is_some();
    (single_bytes || !both_numeric).then_some((first, second))
}

fn step_error() -> Error {
    Error::of(
        "ValueError",
        "range(): Argument #3 ($step) must be less than the range spanned by argument #1 ($start) and argument #2 ($end)",
    )
}

fn zero_step_error() -> Error {
    Error::of("ValueError", "range(): Argument #3 ($step) cannot be 0")
}

fn negative_step_error() -> Error {
    Error::of("ValueError", "range(): Argument #3 ($step) must be greater than 0 for increasing ranges")
}

fn check_step(ascending: bool, equal: bool, signed_step: f64, span: f64) -> Result<f64> {
    if signed_step == 0.0 {
        return Err(zero_step_error());
    }
    if ascending && signed_step < 0.0 {
        return Err(negative_step_error());
    }
    let step = signed_step.abs();
    if !equal && step > span {
        return Err(step_error());
    }
    Ok(step)
}

fn int_range(start: i64, end: i64, signed_step: i64) -> Result<Value> {
    let span = start.abs_diff(end);
    check_step(start < end, start == end, signed_step as f64, span as f64)?;
    let step = signed_step.unsigned_abs();
    let mut out = Array::new();
    for i in 0..=(span / step) {
        let offset = (i * step) as i64;
        out.push(Value::Int(if start <= end { start + offset } else { start - offset }));
    }
    Ok(array_value(out))
}

fn float_range(start: f64, end: f64, signed_step: f64) -> Result<Value> {
    let span = (end - start).abs();
    let step = check_step(start < end, start == end, signed_step, span)?;
    let count = (span / step + 1.0) as usize;
    let direction = if start <= end { 1.0 } else { -1.0 };
    let mut out = Array::new();
    for i in 0..count {
        out.push(Value::Float(start + direction * i as f64 * step));
    }
    Ok(array_value(out))
}

fn char_range(start: u8, end: u8, step: i64) -> Result<Value> {
    let ints = int_range(i64::from(start), i64::from(end), step)?;
    let chars = ints.to_array().values().map(|v| Value::Str((v.to_int() as u8 as char).to_string())).collect::<Vec<_>>();
    Ok(Value::from(chars))
}

fn endpoint_float(endpoint: Endpoint) -> f64 {
    match endpoint {
        Endpoint::Int(i) => i as f64,
        Endpoint::Float(f) => f,
    }
}

pub fn range(args: &[Value]) -> Result<Value> {
    let a = Args::checked("range", args)?;
    let (low, high) = (a.value(0), a.value(1));
    let step_value = if a.get(2).is_some() { a.value(2) } else { Value::Int(1) };
    let step = match step_value.numeric() {
        Some(Numeric::Float(f)) if f.fract() != 0.0 => Numeric::Float(f),
        Some(Numeric::Float(f)) => Numeric::Int(f as i64),
        Some(Numeric::Int(i)) => Numeric::Int(i),
        None => Numeric::Int(step_value.to_int()),
    };
    if let (Some((x, y)), Numeric::Int(s)) = (is_character_range(&low, &high), &step) {
        return char_range(x, y, *s);
    }
    match (numeric_endpoint(&low), numeric_endpoint(&high), step) {
        (Endpoint::Int(x), Endpoint::Int(y), Numeric::Int(s)) => int_range(x, y, s),
        (x, y, Numeric::Int(s)) => float_range(endpoint_float(x), endpoint_float(y), s as f64),
        (x, y, Numeric::Float(s)) => float_range(endpoint_float(x), endpoint_float(y), s),
    }
}
