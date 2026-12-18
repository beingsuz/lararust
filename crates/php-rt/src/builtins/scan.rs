use std::sync::Arc;

use super::array::array_value;
use super::json::StdClass;
use super::support::{arity, bytes, text, value_error};
use crate::{Array, Key, Result, Value};

fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}

struct Spec {
    suppress: bool,
    width: usize,
    conversion: u8,
}

fn parse_spec(format: &[u8], at: &mut usize) -> Option<Spec> {
    let suppress = format.get(*at) == Some(&b'*');
    if suppress {
        *at += 1;
    }
    let mut width = 0usize;
    while let Some(d) = format.get(*at).filter(|b| b.is_ascii_digit()) {
        width = width.saturating_mul(10).saturating_add(usize::from(d - b'0'));
        *at += 1;
    }
    while matches!(format.get(*at), Some(b'h' | b'l' | b'L')) {
        *at += 1;
    }
    let conversion = *format.get(*at)?;
    *at += 1;
    Some(Spec { suppress, width: if width == 0 { usize::MAX } else { width }, conversion })
}

fn scan_set(format: &[u8], at: &mut usize) -> Option<[bool; 256]> {
    let mut set = [false; 256];
    let negate = format.get(*at) == Some(&b'^');
    if negate {
        *at += 1;
    }
    let mut first = true;
    loop {
        let c = *format.get(*at)?;
        *at += 1;
        if c == b']' && !first {
            break;
        }
        first = false;
        if format.get(*at) == Some(&b'-') && format.get(*at + 1).is_some_and(|n| *n != b']') {
            let end = format[*at + 1];
            *at += 2;
            let (lo, hi) = if c <= end { (c, end) } else { (end, c) };
            for b in lo..=hi {
                set[b as usize] = true;
            }
        } else {
            set[c as usize] = true;
        }
    }
    if negate {
        for slot in set.iter_mut() {
            *slot = !*slot;
        }
    }
    Some(set)
}

fn scan_integer(input: &[u8], at: &mut usize, width: usize, base: u32, unsigned: bool) -> Option<Value> {
    let limit = (*at).saturating_add(width).min(input.len());
    let mut i = *at;
    let mut negative = false;
    if i < limit && matches!(input[i], b'+' | b'-') {
        negative = input[i] == b'-';
        i += 1;
    }
    let mut base = base;
    if (base == 0 || base == 16) && i < limit && input[i] == b'0' {
        if i + 1 < limit && matches!(input[i + 1], b'x' | b'X') && input.get(i + 2).is_some_and(u8::is_ascii_hexdigit) && i + 2 < limit {
            base = 16;
            i += 2;
        } else if base == 0 {
            base = 8;
        }
    }
    if base == 0 {
        base = 10;
    }
    let digits_start = i;
    let mut magnitude: u128 = 0;
    while i < limit {
        let Some(d) = (input[i] as char).to_digit(base) else { break };
        magnitude = (magnitude * u128::from(base) + u128::from(d)).min(u128::from(u64::MAX) * 2);
        i += 1;
    }
    if i == digits_start {
        return None;
    }
    *at = i;
    let signed = if negative { -(magnitude.min(1 << 64) as i128) } else { magnitude.min(1 << 64) as i128 };
    if unsigned {
        let wrapped = signed as u64;
        return Some(if wrapped > i64::MAX as u64 { Value::Str(wrapped.to_string()) } else { Value::Int(wrapped as i64) });
    }
    Some(Value::Int(signed.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64))
}

fn scan_float(input: &[u8], at: &mut usize, width: usize) -> Option<Value> {
    let limit = (*at).saturating_add(width).min(input.len());
    let mut i = *at;
    if i < limit && matches!(input[i], b'+' | b'-') {
        i += 1;
    }
    let mut digits = 0;
    while i < limit && input[i].is_ascii_digit() {
        i += 1;
        digits += 1;
    }
    if i < limit && input[i] == b'.' {
        i += 1;
        while i < limit && input[i].is_ascii_digit() {
            i += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return None;
    }
    if i < limit && matches!(input[i], b'e' | b'E') {
        let mut j = i + 1;
        if j < limit && matches!(input[j], b'+' | b'-') {
            j += 1;
        }
        let exp_start = j;
        while j < limit && input[j].is_ascii_digit() {
            j += 1;
        }
        if j > exp_start {
            i = j;
        }
    }
    let number = std::str::from_utf8(&input[*at..i]).ok()?.parse::<f64>().ok()?;
    *at = i;
    Some(Value::Float(number))
}

pub fn sscanf(args: &[Value]) -> Result<Value> {
    let a = arity("sscanf", args, 2, usize::MAX)?;
    let input = bytes(&a, 0, "string")?;
    let format = bytes(&a, 1, "format")?;
    let mut slots = 0usize;
    {
        let mut f = 0;
        while f < format.len() {
            if format[f] != b'%' {
                f += 1;
                continue;
            }
            f += 1;
            if format.get(f) == Some(&b'%') {
                f += 1;
                continue;
            }
            let Some(spec) = parse_spec(&format, &mut f) else {
                return Err(value_error("Bad scan conversion character \"\""));
            };
            if spec.conversion == b'[' && scan_set(&format, &mut f).is_none() {
                return Err(value_error("Unmatched [ in format string"));
            }
            if !matches!(spec.conversion, b'n' | b'd' | b'D' | b'i' | b'o' | b'x' | b'X' | b'u' | b'f' | b'e' | b'E' | b'g' | b's' | b'c' | b'[') {
                return Err(value_error(format!("Bad scan conversion character \"{}\"", spec.conversion as char)));
            }
            if !spec.suppress {
                slots += 1;
            }
        }
    }
    let mut results: Vec<Value> = vec![Value::Null; slots];
    let (mut si, mut fi, mut slot, mut converted) = (0usize, 0usize, 0usize, 0usize);
    let mut underflow = false;
    'scan: while fi < format.len() {
        let c = format[fi];
        fi += 1;
        if is_space(c) {
            while si < input.len() && is_space(input[si]) {
                si += 1;
            }
            continue;
        }
        if c != b'%' {
            if si >= input.len() {
                underflow = true;
                break;
            }
            if input[si] != c {
                break;
            }
            si += 1;
            continue;
        }
        if format.get(fi) == Some(&b'%') {
            fi += 1;
            if si >= input.len() {
                underflow = true;
                break;
            }
            if input[si] != b'%' {
                break;
            }
            si += 1;
            continue;
        }
        let Some(spec) = parse_spec(&format, &mut fi) else { break };
        if spec.conversion == b'n' {
            if !spec.suppress {
                results[slot] = Value::Int(si as i64);
                slot += 1;
            }
            continue;
        }
        let set = if spec.conversion == b'[' { scan_set(&format, &mut fi) } else { None };
        if !matches!(spec.conversion, b'c' | b'[') {
            while si < input.len() && is_space(input[si]) {
                si += 1;
            }
        }
        if si >= input.len() {
            underflow = true;
            break;
        }
        let value = match spec.conversion {
            b'd' | b'D' => scan_integer(&input, &mut si, spec.width, 10, false),
            b'i' => scan_integer(&input, &mut si, spec.width, 0, false),
            b'o' => scan_integer(&input, &mut si, spec.width, 8, false),
            b'x' | b'X' => scan_integer(&input, &mut si, spec.width, 16, false),
            b'u' => scan_integer(&input, &mut si, spec.width, 10, true),
            b'f' | b'e' | b'E' | b'g' => scan_float(&input, &mut si, spec.width),
            b's' => {
                let start = si;
                while si < input.len() && si - start < spec.width && !is_space(input[si]) {
                    si += 1;
                }
                Some(text(input[start..si].to_vec()))
            }
            b'c' => {
                let count = if spec.width == usize::MAX { 1 } else { spec.width };
                let end = (si + count).min(input.len());
                let mut taken = input[si..end].to_vec();
                if taken.len() == 1 && is_space(taken[0]) {
                    taken.clear();
                }
                si = end;
                Some(text(taken))
            }
            _ => {
                let set = set.unwrap_or([false; 256]);
                let start = si;
                while si < input.len() && si - start < spec.width && set[input[si] as usize] {
                    si += 1;
                }
                (si > start).then(|| text(input[start..si].to_vec()))
            }
        };
        let Some(value) = value else {
            let rest = &input[si..];
            if rest.is_empty() || (rest.len() == 1 && matches!(rest[0], b'+' | b'-')) {
                underflow = true;
            }
            break 'scan;
        };
        converted += 1;
        if !spec.suppress {
            results[slot] = value;
            slot += 1;
        }
    }
    if underflow && converted == 0 {
        return Ok(Value::Null);
    }
    Ok(array_value(Array::from_values(results)))
}

pub fn settype(target: &mut Value, args: &[Value]) -> Result<Value> {
    if args.len() != 1 {
        let given = args.len() + 1;
        let message = format!("settype() expects exactly 2 arguments, {given} given");
        return Err(crate::Error::of("ArgumentCountError", message));
    }
    let a = arity("settype", args, 1, 1)?;
    let kind = a.string(0, "type")?.to_ascii_lowercase();
    let current = std::mem::take(target);
    *target = match kind.as_str() {
        "int" | "integer" => Value::Int(current.to_int()),
        "float" | "double" => Value::Float(current.to_float()),
        "string" => Value::Str(current.try_to_string()?),
        "bool" | "boolean" => Value::Bool(current.truthy()),
        "null" => Value::Null,
        "array" => Value::Array(match current {
            Value::Array(_) | Value::Object(_) | Value::Null => current.to_array(),
            other => Arc::new(Array::from_values([other])),
        }),
        "object" => {
            let object = StdClass::new();
            match &current {
                Value::Object(_) => {
                    *target = current;
                    return Ok(Value::Bool(true));
                }
                Value::Array(items) => {
                    for (key, value) in items.iter() {
                        object.set_prop(&key_name(key), value.clone());
                    }
                }
                Value::Null => {}
                other => object.set_prop("scalar", other.clone()),
            }
            object.into_value()
        }
        "resource" => {
            *target = current;
            return Err(value_error("Cannot convert to resource type"));
        }
        _ => {
            *target = current;
            return Err(value_error("settype(): Argument #2 ($type) must be a valid type"));
        }
    };
    Ok(Value::Bool(true))
}

fn key_name(key: &Key) -> String {
    key.to_string()
}
