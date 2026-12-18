use super::args::Args;
use super::support::{arity, bytes, text, value_error};
use crate::{Result, Value};

fn similar_str(a: &[u8], b: &[u8]) -> (usize, usize, usize, usize) {
    let (mut best, mut count, mut at_a, mut at_b) = (0, 0, 0, 0);
    for p in 0..a.len() {
        for q in 0..b.len() {
            let mut l = 0;
            while p + l < a.len() && q + l < b.len() && a[p + l] == b[q + l] {
                l += 1;
            }
            if l > best {
                best = l;
                count += 1;
                at_a = p;
                at_b = q;
            }
        }
    }
    (best, count, at_a, at_b)
}

fn similar_char(a: &[u8], b: &[u8]) -> usize {
    let (best, count, at_a, at_b) = similar_str(a, b);
    let mut sum = best;
    if best > 0 {
        if at_a > 0 && at_b > 0 && count > 1 {
            sum += similar_char(&a[..at_a], &b[..at_b]);
        }
        if at_a + best < a.len() && at_b + best < b.len() {
            sum += similar_char(&a[at_a + best..], &b[at_b + best..]);
        }
    }
    sum
}

pub fn similar_text(args: &[Value], outs: &mut [Value]) -> Result<Value> {
    let a = arity("similar_text", args, 2, 3)?;
    let (first, second) = (bytes(&a, 0, "string1")?, bytes(&a, 1, "string2")?);
    let similar = similar_char(&first, &second);
    let total = first.len() + second.len();
    outs[0] = Value::Float(if total == 0 { 0.0 } else { similar as f64 * 2.0 * 100.0 / total as f64 });
    Ok(Value::Int(similar as i64))
}

pub fn stripslashes(args: &[Value]) -> Result<Value> {
    let a = arity("stripslashes", args, 1, 1)?;
    let input = bytes(&a, 0, "string")?;
    let mut out = Vec::with_capacity(input.len());
    let mut iter = input.into_iter();
    while let Some(byte) = iter.next() {
        if byte != b'\\' {
            out.push(byte);
            continue;
        }
        match iter.next() {
            Some(b'0') => out.push(0),
            Some(next) => out.push(next),
            None => {}
        }
    }
    Ok(text(out))
}

pub fn stripcslashes(args: &[Value]) -> Result<Value> {
    let a = arity("stripcslashes", args, 1, 1)?;
    let input = bytes(&a, 0, "string")?;
    let mut out = Vec::with_capacity(input.len());
    let mut at = 0;
    while at < input.len() {
        if input[at] != b'\\' || at + 1 >= input.len() {
            out.push(input[at]);
            at += 1;
            continue;
        }
        at += 1;
        match input[at] {
            b'n' => out.push(b'\n'),
            b't' => out.push(b'\t'),
            b'r' => out.push(b'\r'),
            b'a' => out.push(7),
            b'v' => out.push(11),
            b'b' => out.push(8),
            b'f' => out.push(12),
            b'\\' => out.push(b'\\'),
            b'x' if input.get(at + 1).is_some_and(u8::is_ascii_hexdigit) => {
                let mut digits = 1;
                if input.get(at + 2).is_some_and(u8::is_ascii_hexdigit) {
                    digits = 2;
                }
                let hex = std::str::from_utf8(&input[at + 1..at + 1 + digits]).unwrap_or("0");
                out.push(u8::from_str_radix(hex, 16).unwrap_or(0));
                at += digits;
            }
            b'0'..=b'7' => {
                let end = (at..input.len().min(at + 3)).take_while(|i| matches!(input[*i], b'0'..=b'7')).count();
                let octal = std::str::from_utf8(&input[at..at + end]).unwrap_or("0");
                out.push(u32::from_str_radix(octal, 8).unwrap_or(0) as u8);
                at += end - 1;
            }
            other => out.push(other),
        }
        at += 1;
    }
    Ok(text(out))
}

pub fn chunk_split(args: &[Value]) -> Result<Value> {
    let a = arity("chunk_split", args, 1, 3)?;
    let input = bytes(&a, 0, "string")?;
    let length = a.int_or(1, "length", 76)?;
    let ending = Args::new("chunk_split", args).bytes_or(2, "separator", "\r\n")?;
    if length < 1 {
        return Err(value_error("chunk_split(): Argument #2 ($length) must be greater than 0"));
    }
    let length = length as usize;
    let mut out = Vec::with_capacity(input.len() + input.len() / length.max(1) * ending.len() + ending.len());
    if length > input.len() {
        out.extend_from_slice(&input);
        out.extend_from_slice(&ending);
        return Ok(text(out));
    }
    for chunk in input.chunks(length) {
        out.extend_from_slice(chunk);
        out.extend_from_slice(&ending);
    }
    Ok(text(out))
}

const HEX_UPPER: &[u8; 16] = b"0123456789ABCDEF";
const QP_MAX_LINE: usize = 75;

pub fn quoted_printable_encode(args: &[Value]) -> Result<Value> {
    let a = arity("quoted_printable_encode", args, 1, 1)?;
    let input = bytes(&a, 0, "string")?;
    let mut out = Vec::with_capacity(input.len() * 3 / 2);
    let mut line = 0usize;
    let mut at = 0;
    while at < input.len() {
        let c = input[at];
        let next = input.get(at + 1).copied().unwrap_or(0);
        at += 1;
        if c == b'\r' && next == b'\n' && at < input.len() {
            out.extend_from_slice(b"\r\n");
            at += 1;
            line = 0;
            continue;
        }
        let must_escape = c < 32 || c == 127 || c & 0x80 != 0 || c == b'=' || (c == b' ' && next == b'\r');
        if must_escape {
            line += 3;
            let wrap = (line > QP_MAX_LINE && c <= 0x7f)
                || (c > 0x7f && c <= 0xdf && line + 3 > QP_MAX_LINE)
                || (c > 0xdf && c <= 0xef && line + 6 > QP_MAX_LINE)
                || (c > 0xef && c <= 0xf4 && line + 9 > QP_MAX_LINE);
            if wrap {
                out.extend_from_slice(b"=\r\n");
                line = 3;
            }
            out.extend_from_slice(&[b'=', HEX_UPPER[(c >> 4) as usize], HEX_UPPER[(c & 15) as usize]]);
        } else {
            line += 1;
            if line > QP_MAX_LINE {
                out.extend_from_slice(b"=\r\n");
                line = 1;
            }
            out.push(c);
        }
    }
    Ok(text(out))
}

pub fn quoted_printable_decode(args: &[Value]) -> Result<Value> {
    let a = arity("quoted_printable_decode", args, 1, 1)?;
    let mut input = bytes(&a, 0, "string")?;
    if let Some(end) = input.iter().position(|b| *b == 0) {
        input.truncate(end);
    }
    let at = |i: usize| input.get(i).copied().unwrap_or(0);
    let mut out = Vec::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        if input[i] != b'=' {
            out.push(input[i]);
            i += 1;
            continue;
        }
        let (hi, lo) = (at(i + 1), at(i + 2));
        if hi != 0 && lo != 0 && hi.is_ascii_hexdigit() && lo.is_ascii_hexdigit() {
            let digit = |b: u8| (b as char).to_digit(16).unwrap_or(0) as u8;
            out.push((digit(hi) << 4) | digit(lo));
            i += 3;
            continue;
        }
        let mut k = 1;
        while at(i + k) != 0 && matches!(at(i + k), b' ' | b'\t') {
            k += 1;
        }
        if at(i + k) == 0 {
            i += k;
        } else if at(i + k) == 13 && at(i + k + 1) == 10 {
            i += k + 2;
        } else if matches!(at(i + k), 13 | 10) {
            i += k + 1;
        } else {
            out.push(input[i]);
            i += 1;
        }
    }
    Ok(text(out))
}

pub fn utf8_encode(args: &[Value]) -> Result<Value> {
    let a = arity("utf8_encode", args, 1, 1)?;
    let input = bytes(&a, 0, "string")?;
    let encoded: String = input.iter().map(|b| char::from(*b)).collect();
    Ok(text(encoded.into_bytes()))
}

fn is_trail(byte: u8) -> bool {
    (0x80..=0xbf).contains(&byte)
}

fn is_lead(byte: u8) -> bool {
    byte < 0x80 || (0xc2..=0xf4).contains(&byte)
}

fn next_code_point(input: &[u8], pos: &mut usize) -> Option<u32> {
    let c = input[*pos];
    let avail = input.len() - *pos;
    let at = |n: usize| input[*pos + n];
    let (result, advance) = if c < 0x80 {
        (Some(u32::from(c)), 1)
    } else if c < 0xc2 {
        (None, 1)
    } else if c < 0xe0 {
        if avail < 2 {
            (None, 1)
        } else if !is_trail(at(1)) {
            (None, if is_lead(at(1)) { 1 } else { 2 })
        } else {
            let value = (u32::from(c & 0x1f) << 6) | u32::from(at(1) & 0x3f);
            if value < 0x80 { (None, 2) } else { (Some(value), 2) }
        }
    } else if c < 0xf0 {
        if avail < 3 || !is_trail(at(1)) || !is_trail(at(2)) {
            let skip = if avail < 2 || is_lead(at(1)) {
                1
            } else if avail < 3 || is_lead(at(2)) {
                2
            } else {
                3
            };
            (None, skip)
        } else {
            let value = (u32::from(c & 0x0f) << 12) | (u32::from(at(1) & 0x3f) << 6) | u32::from(at(2) & 0x3f);
            if value < 0x800 || (0xd800..=0xdfff).contains(&value) { (None, 3) } else { (Some(value), 3) }
        }
    } else if c < 0xf5 {
        if avail < 4 || !is_trail(at(1)) || !is_trail(at(2)) || !is_trail(at(3)) {
            let skip = if avail < 2 || is_lead(at(1)) {
                1
            } else if avail < 3 || is_lead(at(2)) {
                2
            } else if avail < 4 || is_lead(at(3)) {
                3
            } else {
                4
            };
            (None, skip)
        } else {
            let value = (u32::from(c & 0x07) << 18) | (u32::from(at(1) & 0x3f) << 12) | (u32::from(at(2) & 0x3f) << 6) | u32::from(at(3) & 0x3f);
            if !(0x10000..=0x10ffff).contains(&value) { (None, 4) } else { (Some(value), 4) }
        }
    } else {
        (None, 1)
    };
    *pos += advance;
    result
}

pub fn utf8_decode(args: &[Value]) -> Result<Value> {
    let a = arity("utf8_decode", args, 1, 1)?;
    let input = bytes(&a, 0, "string")?;
    let mut out = Vec::with_capacity(input.len());
    let mut pos = 0;
    while pos < input.len() {
        match next_code_point(&input, &mut pos) {
            Some(point) if point <= 0xff => out.push(point as u8),
            _ => out.push(b'?'),
        }
    }
    Ok(text(out))
}

