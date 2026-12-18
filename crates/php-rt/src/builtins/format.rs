use super::args::Args;
use super::math::php_round;
use super::util::{bytes_to_string, php_int};
use crate::value::Numeric;
use crate::{Error, Result, Value};

#[derive(Default, Clone)]
struct Spec {
    left: bool,
    plus: bool,
    pad: u8,
    width: usize,
    precision: Option<usize>,
    kind: u8,
}

fn parse_number(bytes: &[u8], at: &mut usize) -> Option<usize> {
    let start = *at;
    while *at < bytes.len() && bytes[*at].is_ascii_digit() {
        *at += 1;
    }
    std::str::from_utf8(&bytes[start..*at]).ok()?.parse().ok()
}

fn parse_spec(bytes: &[u8], at: &mut usize) -> Result<(Option<usize>, Spec)> {
    let mut spec = Spec { pad: b' ', ..Spec::default() };
    let mut position = None;
    let save = *at;
    if let Some(n) = parse_number(bytes, at) {
        if bytes.get(*at) == Some(&b'$') {
            if n == 0 {
                return Err(Error::of("ValueError", "Argument number specifier must be greater than zero and less than 2147483647"));
            }
            position = Some(n - 1);
            *at += 1;
        } else {
            *at = save;
        }
    }
    loop {
        match bytes.get(*at) {
            Some(b'-') => spec.left = true,
            Some(b'+') => spec.plus = true,
            Some(b'0') => spec.pad = b'0',
            Some(b' ') => spec.pad = b' ',
            Some(b'\'') if *at + 1 < bytes.len() => {
                *at += 1;
                spec.pad = bytes[*at];
            }
            _ => break,
        }
        *at += 1;
    }
    spec.width = parse_number(bytes, at).unwrap_or(0);
    if bytes.get(*at) == Some(&b'.') {
        *at += 1;
        spec.precision = Some(parse_number(bytes, at).unwrap_or(0));
    }
    if bytes.get(*at) == Some(&b'l') {
        *at += 1;
    }
    match bytes.get(*at) {
        Some(kind) => spec.kind = *kind,
        None => return Ok((position, spec)),
    }
    *at += 1;
    Ok((position, spec))
}

fn pad_field(body: Vec<u8>, spec: &Spec, numeric: bool) -> Vec<u8> {
    if body.len() >= spec.width {
        return body;
    }
    let fill = spec.width - body.len();
    if spec.left {
        let mut out = body;
        out.extend(std::iter::repeat_n(spec.pad, fill));
        return out;
    }
    let sign_first = numeric && spec.pad == b'0' && matches!(body.first(), Some(b'-' | b'+'));
    let (head, tail) = if sign_first { body.split_at(1) } else { body.split_at(0) };
    let mut out = head.to_vec();
    out.extend(std::iter::repeat_n(spec.pad, fill));
    out.extend_from_slice(tail);
    out
}

fn signed_text(text: String, negative: bool, plus: bool) -> String {
    if negative || !plus { text } else { format!("+{text}") }
}

fn exponent_form(value: f64, precision: usize, upper: bool) -> String {
    let text = format!("{value:.precision$e}");
    let (mantissa, exponent) = text.split_once('e').unwrap_or((&text, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let marker = if upper { 'E' } else { 'e' };
    format!("{mantissa}{marker}{}{}", if exponent < 0 { '-' } else { '+' }, exponent.abs())
}

fn general_form(value: f64, precision: usize, upper: bool) -> String {
    if value == 0.0 {
        return "0".into();
    }
    let precision = precision.max(1);
    let sci = format!("{:.*e}", precision - 1, value);
    let exponent: i32 = sci.split_once('e').and_then(|(_, e)| e.parse().ok()).unwrap_or(0);
    if exponent < -4 || exponent >= precision as i32 {
        let (mantissa, _) = sci.split_once('e').unwrap_or((&sci, "0"));
        let mantissa = if mantissa.contains('.') { mantissa.trim_end_matches('0').trim_end_matches('.') } else { mantissa };
        let mantissa = if mantissa.contains('.') { mantissa.to_owned() } else { format!("{mantissa}.0") };
        let marker = if upper { 'E' } else { 'e' };
        return format!("{mantissa}{marker}{}{}", if exponent < 0 { '-' } else { '+' }, exponent.abs());
    }
    let decimals = (precision as i32 - 1 - exponent).max(0) as usize;
    let fixed = format!("{value:.decimals$}");
    if fixed.contains('.') { fixed.trim_end_matches('0').trim_end_matches('.').to_owned() } else { fixed }
}

fn format_float(value: f64, spec: &Spec) -> String {
    if value.is_nan() {
        return "NaN".into();
    }
    if value.is_infinite() {
        return if value > 0.0 { signed_text("Inf".into(), false, spec.plus) } else { "-Inf".into() };
    }
    let precision = spec.precision.unwrap_or(6);
    let body = match spec.kind {
        b'e' | b'E' => exponent_form(value, precision, spec.kind == b'E'),
        b'g' | b'G' => general_form(value, precision, spec.kind == b'G'),
        _ => format!("{value:.precision$}"),
    };
    let negative = body.starts_with('-');
    signed_text(body, negative, spec.plus)
}

fn format_one(spec: &Spec, value: &Value) -> Result<Vec<u8>> {
    let (text, numeric) = match spec.kind {
        b's' => {
            let mut text = crate::bytes::into_bytes(value.try_to_string()?);
            if let Some(p) = spec.precision {
                text.truncate(p);
            }
            (text, false)
        }
        b'd' | b'i' => {
            let n = php_int(value);
            (signed_text(n.to_string(), n < 0, spec.plus).into_bytes(), true)
        }
        b'u' => (php_int(value).cast_unsigned().to_string().into_bytes(), true),
        b'f' | b'F' | b'e' | b'E' | b'g' | b'G' => (format_float(value.to_float(), spec).into_bytes(), true),
        b'x' => (format!("{:x}", php_int(value)).into_bytes(), true),
        b'X' => (format!("{:X}", php_int(value)).into_bytes(), true),
        b'o' => (format!("{:o}", php_int(value)).into_bytes(), true),
        b'b' => (format!("{:b}", php_int(value)).into_bytes(), true),
        b'c' => (vec![php_int(value) as u8], false),
        0 => return Err(Error::of("ValueError", "Missing format specifier at end of string")),
        other => {
            return Err(Error::of("ValueError", format!("Unknown format specifier \"{}\"", other as char)));
        }
    };
    if spec.kind == b'c' {
        return Ok(text);
    }
    Ok(pad_field(text, spec, numeric))
}

pub fn format_values(format: &str, values: &[Value], vformat: bool) -> Result<String> {
    let bytes = format.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let (mut at, mut next_arg, mut needed) = (0, 0, 0);
    while at < bytes.len() {
        if bytes[at] != b'%' {
            out.push(bytes[at]);
            at += 1;
            continue;
        }
        at += 1;
        if bytes.get(at) == Some(&b'%') {
            out.push(b'%');
            at += 1;
            continue;
        }
        let (position, spec) = parse_spec(bytes, &mut at)?;
        let index = position.unwrap_or_else(|| {
            next_arg += 1;
            next_arg - 1
        });
        needed = needed.max(index + 1);
        let Some(value) = values.get(index) else { continue };
        out.extend(format_one(&spec, value)?);
    }
    if needed > values.len() {
        return Err(missing_arguments(vformat, needed, values.len()));
    }
    Ok(bytes_to_string(out))
}

fn missing_arguments(vformat: bool, needed: usize, given: usize) -> Error {
    if vformat {
        Error::of("ValueError", format!("The arguments array must contain {needed} items, {given} given"))
    } else {
        Error::of("ArgumentCountError", format!("{} arguments are required, {} given", needed + 1, given + 1))
    }
}

pub fn sprintf(args: &[Value]) -> Result<Value> {
    let a = Args::checked("sprintf", args)?;
    let format = a.string(0, "format")?;
    Ok(Value::Str(format_values(&format, args.get(1..).unwrap_or(&[]), false)?))
}

pub fn vsprintf(args: &[Value]) -> Result<Value> {
    let a = Args::checked("vsprintf", args)?;
    let format = a.string(0, "format")?;
    let values: Vec<Value> = a.array(1, "values")?.values().cloned().collect();
    Ok(Value::Str(format_values(&format, &values, true)?))
}

fn group_thousands(digits: &str, separator: &str) -> String {
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push_str(separator);
        }
        out.push(c);
    }
    out
}

fn decimal_digits(number: Numeric, decimals: i64) -> Option<(bool, String)> {
    let places = decimals.max(0) as usize;
    match number {
        Numeric::Int(i) if decimals >= 0 => {
            let fraction = if places > 0 { format!(".{}", "0".repeat(places)) } else { String::new() };
            Some((i < 0, format!("{}{fraction}", i.unsigned_abs())))
        }
        other => {
            let value = match other {
                Numeric::Int(i) => i as f64,
                Numeric::Float(f) => f,
            };
            let rounded = php_round(value, decimals, 1);
            if !rounded.is_finite() {
                return None;
            }
            let plain = format!("{:.places$}", rounded.abs());
            let negative = rounded < 0.0 && plain.chars().any(|c| c.is_ascii_digit() && c != '0');
            Some((negative, plain))
        }
    }
}

pub fn number_format(args: &[Value]) -> Result<Value> {
    let a = Args::checked("number_format", args)?;
    let number = a.number(0, "num")?;
    let decimals = a.int_or(1, "decimals", 0)?;
    let point = if a.present(2) { a.string(2, "decimal_separator")? } else { ".".into() };
    let separator = if a.present(3) { a.string(3, "thousands_separator")? } else { ",".into() };
    let is_nan = matches!(&number, Numeric::Float(f) if f.is_nan());
    let Some((negative, plain)) = decimal_digits(number, decimals) else {
        return Ok(Value::Str(if is_nan { "nan".into() } else { "inf".into() }));
    };
    let (whole, fraction) = plain.split_once('.').map_or((plain.as_str(), None), |(w, f)| (w, Some(f)));
    let mut out = String::new();
    if negative {
        out.push('-');
    }
    out.push_str(&group_thousands(whole, &separator));
    if let Some(fraction) = fraction {
        out.push_str(&point);
        out.push_str(fraction);
    }
    Ok(Value::Str(out))
}
