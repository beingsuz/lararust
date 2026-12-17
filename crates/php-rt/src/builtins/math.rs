use super::args::Args;
use crate::value::Numeric;
use crate::{Error, Result, Value};

fn pow10(exponent: u32) -> f64 {
    10f64.powi(exponent as i32)
}

fn round_to_integer(value: f64, mode: i64) -> f64 {
    let floor = value.floor();
    if value - floor == 0.5 {
        let even = floor % 2.0 == 0.0;
        match mode {
            2 => return if value >= 0.0 { floor } else { floor + 1.0 },
            3 => return if even { floor } else { floor + 1.0 },
            4 => return if even { floor + 1.0 } else { floor },
            _ => {}
        }
    }
    if value >= 0.0 { (value + 0.5).floor() } else { (value - 0.5).ceil() }
}

pub fn php_round(value: f64, places: i64, mode: i64) -> f64 {
    if !value.is_finite() || value == 0.0 {
        return value;
    }
    let places = places.clamp(-400, 400);
    let factor = pow10(places.unsigned_abs() as u32);
    let scaled = if places >= 0 { value * factor } else { value / factor };
    let settled = if scaled.abs() < 1e15 { format!("{scaled:.14e}").parse::<f64>().unwrap_or(scaled) } else { scaled };
    let rounded = round_to_integer(settled, mode);
    let result = if places > 0 { rounded / factor } else { rounded * factor };
    if result.is_finite() { result } else { value }
}

pub fn round(args: &[Value]) -> Result<Value> {
    let a = Args::checked("round", args)?;
    let number = a.number(0, "num")?;
    let places = a.int_or(1, "precision", 0)?;
    let mode = a.int_or(2, "mode", 1)?;
    Ok(Value::Float(match number {
        Numeric::Int(n) if places >= 0 => n as f64,
        Numeric::Int(n) => php_round(n as f64, places, mode),
        Numeric::Float(f) => php_round(f, places, mode),
    }))
}

pub fn ceil(args: &[Value]) -> Result<Value> {
    let a = Args::checked("ceil", args)?;
    Ok(Value::Float(match a.number(0, "num")? {
        Numeric::Int(n) => n as f64,
        Numeric::Float(f) => f.ceil(),
    }))
}

pub fn floor(args: &[Value]) -> Result<Value> {
    let a = Args::checked("floor", args)?;
    Ok(Value::Float(match a.number(0, "num")? {
        Numeric::Int(n) => n as f64,
        Numeric::Float(f) => f.floor(),
    }))
}

pub fn abs(args: &[Value]) -> Result<Value> {
    let a = Args::checked("abs", args)?;
    Ok(match a.number(0, "num")? {
        Numeric::Int(n) => n.checked_abs().map_or(Value::Float(-(n as f64)), Value::Int),
        Numeric::Float(f) => Value::Float(f.abs()),
    })
}

pub fn intdiv(args: &[Value]) -> Result<Value> {
    let a = Args::checked("intdiv", args)?;
    let (x, y) = (a.int(0, "num1")?, a.int(1, "num2")?);
    if y == 0 {
        return Err(Error::of("DivisionByZeroError", "Division by zero"));
    }
    if x == i64::MIN && y == -1 {
        return Err(Error::of("ArithmeticError", "Division of PHP_INT_MIN by -1 is not an integer"));
    }
    Ok(Value::Int(x / y))
}

fn extreme(name: &'static str, args: &[Value], want_greater: bool) -> Result<Value> {
    let candidates: Vec<Value> = match args {
        [] => return Err(Error::of("ArgumentCountError", format!("{name}() expects at least 1 argument, 0 given"))),
        [Value::Array(items)] if items.is_empty() => {
            return Err(Error::of("ValueError", format!("{name}(): Argument #1 ($value) must contain at least one element")));
        }
        [Value::Array(items)] => items.values().cloned().collect(),
        [other] => {
            return Err(Error::type_error(format!(
                "{name}(): Argument #1 ($value) must be of type array, {} given",
                super::args::given_name(other)
            )));
        }
        many => many.to_vec(),
    };
    let mut best = candidates[0].clone();
    for item in &candidates[1..] {
        let replace = if want_greater { !item.le(&best) } else { item.lt(&best) };
        if replace {
            best = item.clone();
        }
    }
    Ok(best)
}

pub fn max(args: &[Value]) -> Result<Value> {
    extreme("max", args, true)
}

pub fn min(args: &[Value]) -> Result<Value> {
    extreme("min", args, false)
}

fn parse_with_base(text: &str, base: i64) -> i64 {
    let trimmed = text.trim_start_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
    let (negative, digits) = match trimmed.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, trimmed.strip_prefix('+').unwrap_or(trimmed)),
    };
    let lower = digits.to_ascii_lowercase();
    let (base, body) = match base {
        0 => match lower.as_str() {
            s if s.starts_with("0x") => (16, &s[2..]),
            s if s.starts_with("0b") => (2, &s[2..]),
            s if s.starts_with('0') && s.len() > 1 => (8, &s[1..]),
            s => (10, s),
        },
        16 => (16, lower.strip_prefix("0x").unwrap_or(&lower)),
        2 => (2, lower.strip_prefix("0b").unwrap_or(&lower)),
        b => (b, lower.as_str()),
    };
    let mut total: i128 = 0;
    for c in body.chars() {
        let Some(digit) = c.to_digit(36).filter(|d| (*d as i64) < base) else { break };
        total = (total * base as i128 + digit as i128).min(i128::from(i64::MAX) + 1);
    }
    let signed = if negative { -total } else { total };
    signed.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64
}

pub fn intval(args: &[Value]) -> Result<Value> {
    let a = Args::checked("intval", args)?;
    let base = a.int_or(1, "base", 10)?;
    Ok(Value::Int(match (a.get(0), base) {
        (Some(Value::Str(s)), b) if b != 10 => parse_with_base(s, b),
        (Some(v), _) => super::util::php_int(v),
        (None, _) => 0,
    }))
}

pub fn floatval(args: &[Value]) -> Result<Value> {
    let value = Args::checked("floatval", args)?.value(0);
    let negative_zero = matches!(&value, Value::Str(s) if s.trim_start().starts_with('-'))
        && matches!(value.to_float(), f if f == 0.0);
    Ok(Value::Float(if negative_zero { -0.0 } else { value.to_float() }))
}

pub fn doubleval(args: &[Value]) -> Result<Value> {
    floatval(args)
}

pub fn strval(args: &[Value]) -> Result<Value> {
    Ok(Value::Str(Args::checked("strval", args)?.value(0).try_to_string()?))
}

pub fn boolval(args: &[Value]) -> Result<Value> {
    Ok(Value::Bool(Args::checked("boolval", args)?.value(0).truthy()))
}
