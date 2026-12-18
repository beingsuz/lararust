use super::support::{arity, bytes, value_error};
use crate::{Array, Error, Key, Result, Value};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Count {
    Default,
    Star,
    Exact(usize),
}

struct Code {
    letter: u8,
    count: Count,
    name: String,
}

fn read_count(format: &[u8], at: &mut usize) -> Count {
    if format.get(*at) == Some(&b'*') {
        *at += 1;
        return Count::Star;
    }
    let start = *at;
    while format.get(*at).is_some_and(u8::is_ascii_digit) {
        *at += 1;
    }
    if *at == start {
        return Count::Default;
    }
    std::str::from_utf8(&format[start..*at]).ok().and_then(|d| d.parse().ok()).map_or(Count::Default, Count::Exact)
}

fn numeric_width(letter: u8) -> Option<usize> {
    Some(match letter {
        b'c' | b'C' => 1,
        b's' | b'S' | b'n' | b'v' => 2,
        b'i' | b'I' | b'l' | b'L' | b'N' | b'V' | b'f' | b'g' | b'G' => 4,
        b'q' | b'Q' | b'J' | b'P' | b'd' | b'e' | b'E' => 8,
        _ => return None,
    })
}

fn encode_number(letter: u8, value: &Value, out: &mut Vec<u8>) {
    let int = value.to_int();
    match letter {
        b'c' | b'C' => out.push(int as u8),
        b's' | b'S' | b'v' => out.extend_from_slice(&(int as u16).to_le_bytes()),
        b'n' => out.extend_from_slice(&(int as u16).to_be_bytes()),
        b'i' | b'I' | b'l' | b'L' | b'V' => out.extend_from_slice(&(int as u32).to_le_bytes()),
        b'N' => out.extend_from_slice(&(int as u32).to_be_bytes()),
        b'q' | b'Q' | b'P' => out.extend_from_slice(&int.to_le_bytes()),
        b'J' => out.extend_from_slice(&int.to_be_bytes()),
        b'f' | b'g' => out.extend_from_slice(&(value.to_float() as f32).to_le_bytes()),
        b'G' => out.extend_from_slice(&(value.to_float() as f32).to_be_bytes()),
        b'd' | b'e' => out.extend_from_slice(&value.to_float().to_le_bytes()),
        b'E' => out.extend_from_slice(&value.to_float().to_be_bytes()),
        _ => {}
    }
}

fn pack_hex(letter: u8, count: Count, text: &[u8], out: &mut Vec<u8>) -> Result<()> {
    let nibbles = match count {
        Count::Star => text.len(),
        Count::Default => 1,
        Count::Exact(n) => n.min(text.len()),
    };
    let mut byte = 0u8;
    for (i, c) in text[..nibbles].iter().enumerate() {
        let Some(n) = (*c as char).to_digit(16) else {
            return Err(Error::of("ValueError", format!("pack(): Type {}: illegal hex digit {}", letter as char, *c as char)));
        };
        let n = n as u8;
        let high = (i % 2 == 0) == (letter == b'H');
        byte |= if high { n << 4 } else { n };
        if i % 2 == 1 {
            out.push(byte);
            byte = 0;
        }
    }
    if nibbles % 2 == 1 {
        out.push(byte);
    }
    Ok(())
}

fn pack_text(letter: u8, count: Count, text: &[u8], out: &mut Vec<u8>) {
    let size = match count {
        Count::Star if letter == b'Z' => text.len() + 1,
        Count::Star => text.len(),
        Count::Default => 1,
        Count::Exact(n) => n,
    };
    let keep = if letter == b'Z' { text.len().min(size.saturating_sub(1)) } else { text.len().min(size) };
    out.extend_from_slice(&text[..keep]);
    let fill = if letter == b'A' { b' ' } else { 0 };
    out.extend(std::iter::repeat_n(fill, size - keep));
}

pub fn pack(args: &[Value]) -> Result<Value> {
    let a = arity("pack", args, 1, usize::MAX)?;
    let format = bytes(&a, 0, "format")?;
    let mut out = Vec::new();
    let mut next = 1;
    let mut at = 0;
    while at < format.len() {
        let letter = format[at];
        at += 1;
        let count = read_count(&format, &mut at);
        let missing = || value_error(format!("Type {}: not enough arguments", letter as char));
        match letter {
            b'a' | b'A' | b'Z' | b'h' | b'H' => {
                if next >= args.len() {
                    return Err(missing());
                }
                let text = crate::bytes::into_bytes(args[next].try_to_string()?);
                next += 1;
                if matches!(letter, b'h' | b'H') {
                    pack_hex(letter, count, &text, &mut out)?;
                } else {
                    pack_text(letter, count, &text, &mut out);
                }
            }
            b'x' => out.extend(std::iter::repeat_n(0, match count {
                Count::Exact(n) => n,
                _ => 1,
            })),
            b'X' => {
                let n = match count {
                    Count::Exact(n) => n,
                    _ => 1,
                };
                out.truncate(out.len().saturating_sub(n));
            }
            b'@' => {
                let n = match count {
                    Count::Exact(n) => n,
                    _ => 1,
                };
                out.resize(n, 0);
            }
            _ if numeric_width(letter).is_some() => {
                let repeat = match count {
                    Count::Star => args.len().saturating_sub(next),
                    Count::Default => 1,
                    Count::Exact(n) => n,
                };
                if next + repeat > args.len() {
                    return Err(Error::of("ValueError", format!("Type {}: too few arguments", letter as char)));
                }
                for value in &args[next..next + repeat] {
                    encode_number(letter, value, &mut out);
                }
                next += repeat;
            }
            _ => return Err(Error::of("ValueError", format!("pack(): Type {}: unknown format code", letter as char))),
        }
    }
    if next < args.len() {
        return Err(super::diag::warning(format!("pack(): {} arguments unused", args.len() - next)));
    }
    Ok(Value::Str(crate::bytes::from_vec(out)))
}

fn parse_unpack(format: &[u8]) -> Vec<Code> {
    format
        .split(|b| *b == b'/')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut at = 1;
            let count = read_count(part, &mut at);
            Code { letter: part[0], count, name: String::from_utf8_lossy(&part[at..]).into_owned() }
        })
        .collect()
}

fn decode_number(letter: u8, raw: &[u8]) -> Value {
    let mut buf = [0u8; 8];
    buf[..raw.len()].copy_from_slice(raw);
    let two = [raw[0], *raw.get(1).unwrap_or(&0)];
    let four = || [raw[0], raw[1], raw[2], raw[3]];
    match letter {
        b'c' => Value::Int(i64::from(raw[0] as i8)),
        b'C' => Value::Int(i64::from(raw[0])),
        b's' => Value::Int(i64::from(i16::from_le_bytes(two))),
        b'S' | b'v' => Value::Int(i64::from(u16::from_le_bytes(two))),
        b'n' => Value::Int(i64::from(u16::from_be_bytes(two))),
        b'i' | b'l' => Value::Int(i64::from(i32::from_le_bytes(four()))),
        b'I' | b'L' | b'V' => Value::Int(i64::from(u32::from_le_bytes(four()))),
        b'N' => Value::Int(i64::from(u32::from_be_bytes(four()))),
        b'q' | b'Q' | b'P' => Value::Int(i64::from_le_bytes(buf)),
        b'J' => Value::Int(i64::from_be_bytes(buf)),
        b'f' | b'g' => Value::Float(f64::from(f32::from_le_bytes(four()))),
        b'G' => Value::Float(f64::from(f32::from_be_bytes(four()))),
        b'd' | b'e' => Value::Float(f64::from_le_bytes(buf)),
        b'E' => Value::Float(f64::from_be_bytes(buf)),
        _ => Value::Null,
    }
}

fn hex_digits(letter: u8, raw: &[u8], nibbles: usize) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    (0..nibbles)
        .map(|i| {
            let byte = raw[i / 2];
            let high = (i % 2 == 0) == (letter == b'H');
            DIGITS[usize::from(if high { byte >> 4 } else { byte & 0x0f })] as char
        })
        .collect()
}

fn unpack_text(letter: u8, raw: &[u8]) -> Vec<u8> {
    match letter {
        b'A' => {
            let end = raw.iter().rposition(|b| !matches!(b, 0 | b' ' | b'\t' | b'\r' | b'\n')).map_or(0, |p| p + 1);
            raw[..end].to_vec()
        }
        b'Z' => raw[..raw.iter().position(|b| *b == 0).unwrap_or(raw.len())].to_vec(),
        _ => raw.to_vec(),
    }
}

fn short_input(letter: u8, need: usize, have: usize) -> Error {
    super::diag::warning(format!("unpack(): Type {}: not enough input values, need {need} values but only {have} was provided", letter as char))
}

pub fn unpack(args: &[Value]) -> Result<Value> {
    let a = arity("unpack", args, 2, 3)?;
    let format = bytes(&a, 0, "format")?;
    let data = bytes(&a, 1, "string")?;
    let offset = a.int_or(2, "offset", 0)?;
    if offset < 0 || offset as usize > data.len() {
        return Err(value_error("unpack(): Argument #3 ($offset) must be contained in argument #2 ($data)"));
    }
    let data = &data[offset as usize..];
    let mut out = Array::new();
    let mut at = 0usize;
    for code in parse_unpack(&format) {
        let letter = code.letter;
        let key = |i: usize, repeat_named: bool| -> Key {
            if repeat_named || code.name.is_empty() {
                Key::from_str(&format!("{}{}", code.name, i + 1))
            } else {
                Key::from_str(&code.name)
            }
        };
        let left = data.len().saturating_sub(at);
        match letter {
            b'a' | b'A' | b'Z' => {
                let size = match code.count {
                    Count::Star => left,
                    Count::Default => 1,
                    Count::Exact(n) => n,
                };
                if size > left {
                    return Err(short_input(letter, size, left));
                }
                out.insert_key(key(0, false), Value::Str(crate::bytes::from_vec(unpack_text(letter, &data[at..at + size]))));
                at += size;
            }
            b'h' | b'H' => {
                let nibbles = match code.count {
                    Count::Star => left * 2,
                    Count::Default => 1,
                    Count::Exact(n) => n,
                };
                let size = nibbles.div_ceil(2);
                if size > left {
                    return Err(short_input(letter, size, left));
                }
                out.insert_key(key(0, false), Value::Str(hex_digits(letter, &data[at..at + size], nibbles)));
                at += size;
            }
            b'x' => {
                at += match code.count {
                    Count::Exact(n) => n,
                    Count::Star => 0,
                    Count::Default => 1,
                }
            }
            b'X' => {
                let n = match code.count {
                    Count::Exact(n) => n,
                    Count::Star => 0,
                    Count::Default => 1,
                };
                at = at.saturating_sub(n);
            }
            b'@' => {
                at = match code.count {
                    Count::Exact(n) => n,
                    _ => 0,
                }
            }
            _ => {
                let Some(width) = numeric_width(letter) else {
                    return Err(Error::of("ValueError", format!("unpack(): Type {}: unknown format code", letter as char)));
                };
                let (repeat, star) = match code.count {
                    Count::Star => (left / width, true),
                    Count::Default => (1, false),
                    Count::Exact(n) => (n, false),
                };
                let named = star || code.count != Count::Default && repeat != 1;
                for i in 0..repeat {
                    let left = data.len().saturating_sub(at);
                    if width > left {
                        return Err(short_input(letter, width, left));
                    }
                    out.insert_key(key(i, named), decode_number(letter, &data[at..at + width]));
                    at += width;
                }
            }
        }
    }
    Ok(Value::from(out))
}

enum Encoding {
    Utf8,
    Single,
    Ascii,
}

fn encoding(func: &str, position: usize, value: Option<&Value>) -> Result<Encoding> {
    let name = match value {
        None | Some(Value::Null) => return Ok(Encoding::Utf8),
        Some(v) => v.to_php_string(),
    };
    Ok(match name.to_ascii_lowercase().as_str() {
        "utf-8" | "utf8" => Encoding::Utf8,
        "8bit" | "binary" | "iso-8859-1" | "latin1" | "windows-1252" | "cp1252" => Encoding::Single,
        "ascii" | "us-ascii" => Encoding::Ascii,
        _ => {
            return Err(value_error(format!(
                "{func}(): Argument #{position} ($encoding) must be a valid encoding, \"{name}\" given"
            )));
        }
    })
}

fn utf8_units(raw: &[u8]) -> Vec<Option<char>> {
    let mut units = Vec::with_capacity(raw.len());
    for chunk in raw.utf8_chunks() {
        units.extend(chunk.valid().chars().map(Some));
        if !chunk.invalid().is_empty() {
            units.push(None);
        }
    }
    units
}

pub fn mb_strlen(args: &[Value]) -> Result<Value> {
    let a = arity("mb_strlen", args, 1, 2)?;
    let raw = bytes(&a, 0, "string")?;
    Ok(Value::Int(match encoding("mb_strlen", 2, a.get(1))? {
        Encoding::Utf8 => utf8_units(&raw).len(),
        Encoding::Single | Encoding::Ascii => raw.len(),
    } as i64))
}

pub fn mb_substr(args: &[Value]) -> Result<Value> {
    let a = arity("mb_substr", args, 2, 4)?;
    let raw = bytes(&a, 0, "string")?;
    let start = a.int(1, "start")?;
    let length = a.opt_int(2, "length")?;
    match encoding("mb_substr", 4, a.get(3))? {
        Encoding::Utf8 => {
            let units = utf8_units(&raw);
            let (from, to) = super::string::substr_range(units.len(), start, length);
            Ok(Value::Str(units[from..to].iter().map(|u| u.unwrap_or('?')).collect()))
        }
        Encoding::Single | Encoding::Ascii => {
            let (from, to) = super::string::substr_range(raw.len(), start, length);
            Ok(Value::Str(crate::bytes::from_bytes(&raw[from..to])))
        }
    }
}

fn encoding_ok(raw: &[u8], kind: &Encoding) -> bool {
    match kind {
        Encoding::Utf8 => std::str::from_utf8(raw).is_ok(),
        Encoding::Single => true,
        Encoding::Ascii => raw.is_ascii(),
    }
}

fn check_value(value: &Value, kind: &Encoding) -> bool {
    match value {
        Value::Array(items) => items.iter().all(|(k, v)| {
            let key_ok = match k {
                Key::Str(s) => encoding_ok(&crate::bytes::to_bytes(s), kind),
                Key::Int(_) => true,
            };
            key_ok && check_value(v, kind)
        }),
        other => encoding_ok(&crate::bytes::to_bytes(&other.to_php_string()), kind),
    }
}

pub fn mb_check_encoding(args: &[Value]) -> Result<Value> {
    let a = arity("mb_check_encoding", args, 0, 2)?;
    let kind = encoding("mb_check_encoding", 2, a.get(1))?;
    Ok(Value::Bool(match a.get(0) {
        None | Some(Value::Null) => true,
        Some(value) => check_value(value, &kind),
    }))
}
