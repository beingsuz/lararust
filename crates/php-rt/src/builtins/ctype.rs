use super::args::Args;
use crate::{Result, Value};

fn check(name: &'static str, args: &[Value], test: fn(u8) -> bool) -> Result<Value> {
    let value = Args::checked(name, args)?.value(0);
    let text = match &value {
        Value::Str(s) => s.clone(),
        Value::Int(i) if (-128..=255).contains(i) => {
            let byte = if *i < 0 { (*i + 256) as u8 } else { *i as u8 };
            return Ok(Value::Bool(test(byte)));
        }
        Value::Int(i) => i.to_string(),
        _ => return Ok(Value::Bool(false)),
    };
    let bytes = crate::bytes::to_bytes(&text);
    Ok(Value::Bool(!bytes.is_empty() && bytes.iter().all(|b| test(*b))))
}

pub fn ctype_alnum(args: &[Value]) -> Result<Value> {
    check("ctype_alnum", args, |b| b.is_ascii_alphanumeric())
}

pub fn ctype_alpha(args: &[Value]) -> Result<Value> {
    check("ctype_alpha", args, |b| b.is_ascii_alphabetic())
}

pub fn ctype_cntrl(args: &[Value]) -> Result<Value> {
    check("ctype_cntrl", args, |b| b.is_ascii_control())
}

pub fn ctype_digit(args: &[Value]) -> Result<Value> {
    check("ctype_digit", args, |b| b.is_ascii_digit())
}

pub fn ctype_graph(args: &[Value]) -> Result<Value> {
    check("ctype_graph", args, |b| b.is_ascii_graphic())
}

pub fn ctype_lower(args: &[Value]) -> Result<Value> {
    check("ctype_lower", args, |b| b.is_ascii_lowercase())
}

pub fn ctype_print(args: &[Value]) -> Result<Value> {
    check("ctype_print", args, |b| b.is_ascii_graphic() || b == b' ')
}

pub fn ctype_punct(args: &[Value]) -> Result<Value> {
    check("ctype_punct", args, |b| b.is_ascii_punctuation())
}

pub fn ctype_space(args: &[Value]) -> Result<Value> {
    check("ctype_space", args, |b| matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c))
}

pub fn ctype_upper(args: &[Value]) -> Result<Value> {
    check("ctype_upper", args, |b| b.is_ascii_uppercase())
}

pub fn ctype_xdigit(args: &[Value]) -> Result<Value> {
    check("ctype_xdigit", args, |b| b.is_ascii_hexdigit())
}

pub fn fpow(args: &[Value]) -> Result<Value> {
    let a = Args::checked("fpow", args)?;
    Ok(Value::Float(a.value(0).to_float().powf(a.value(1).to_float())))
}

pub fn ini_parse_quantity(args: &[Value]) -> Result<Value> {
    let text = Args::checked("ini_parse_quantity", args)?.string(0, "shorthand")?;
    let trimmed = text.trim();
    let (number, suffix) = match trimmed.char_indices().last() {
        Some((at, c)) if c.is_ascii_alphabetic() => (&trimmed[..at], Some(c.to_ascii_lowercase())),
        _ => (trimmed, None),
    };
    let number = number.trim();
    let (negative, digits) = match number.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, number.strip_prefix('+').unwrap_or(number)),
    };
    let lower = digits.to_ascii_lowercase();
    let parsed = if let Some(hex) = lower.strip_prefix("0x") {
        i64::from_str_radix(hex, 16).ok()
    } else if let Some(oct) = lower.strip_prefix("0o") {
        i64::from_str_radix(oct, 8).ok()
    } else if let Some(bin) = lower.strip_prefix("0b") {
        i64::from_str_radix(bin, 2).ok()
    } else if lower.len() > 1 && lower.starts_with('0') {
        i64::from_str_radix(&lower[1..], 8).ok()
    } else {
        lower.parse::<i64>().ok()
    };
    let base = parsed.unwrap_or(0);
    let base = if negative { -base } else { base };
    let factor: i64 = match suffix {
        Some('k') => 1 << 10,
        Some('m') => 1 << 20,
        Some('g') => 1 << 30,
        _ => 1,
    };
    Ok(Value::Int(base.wrapping_mul(factor)))
}
