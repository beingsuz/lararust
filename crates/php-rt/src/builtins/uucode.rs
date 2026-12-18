use super::diag::warning;
use super::support::{arity, bytes, text};
use crate::{Result, Value};

fn encode_char(c: u8) -> u8 {
    if c == 0 { b'`' } else { (c & 0o77) + b' ' }
}

fn decode_char(c: u8) -> u8 {
    c.wrapping_sub(b' ') & 0o77
}

pub fn convert_uuencode(args: &[Value]) -> Result<Value> {
    let a = arity("convert_uuencode", args, 1, 1)?;
    let src = bytes(&a, 0, "string")?;
    let at = |i: usize| src.get(i).copied().unwrap_or(0);
    let mut out = Vec::with_capacity(src.len() * 4 / 3 + 16);
    let mut s = 0usize;
    let mut len = 45usize;
    let e = src.len();
    let group = |out: &mut Vec<u8>, s: usize, full: bool, second: bool, third: bool| {
        out.push(encode_char(at(s) >> 2));
        out.push(encode_char(((at(s) << 4) & 0o60) | ((at(s + 1) >> 4) & 0o17)));
        out.push(if full || second { encode_char(((at(s + 1) << 2) & 0o74) | ((at(s + 2) >> 6) & 0o3)) } else { encode_char(0) });
        out.push(if full || third { encode_char(at(s + 2) & 0o77) } else { encode_char(0) });
    };
    while s + 3 < e {
        let mut ee = s + len;
        if ee > e {
            ee = e;
            len = ee - s;
            if len % 3 != 0 {
                ee = s + (len / 3) * 3;
            }
        }
        out.push(encode_char(len as u8));
        while s < ee {
            group(&mut out, s, true, true, true);
            s += 3;
        }
        if len == 45 {
            out.push(b'\n');
        }
    }
    if s < e {
        if len == 45 {
            out.push(encode_char((e - s) as u8));
            len = 0;
        }
        group(&mut out, s, false, e - s > 1, e - s > 2);
    }
    if len < 45 {
        out.push(b'\n');
    }
    out.push(encode_char(0));
    out.push(b'\n');
    Ok(text(out))
}

fn decode(src: &[u8]) -> Option<Vec<u8>> {
    let e = src.len();
    let mut s = 0usize;
    let mut out = Vec::with_capacity(e);
    let mut total = 0usize;
    while s < e {
        let len = usize::from(decode_char(src[s]));
        s += 1;
        if len == 0 {
            break;
        }
        if len > e {
            return None;
        }
        total += len;
        let ee = s + if len == 45 { 60 } else { (len as f64 * 1.33).floor() as usize };
        if ee > e {
            return None;
        }
        while s < ee {
            if s + 4 > e {
                return None;
            }
            let (c0, c1, c2, c3) = (decode_char(src[s]), decode_char(src[s + 1]), decode_char(src[s + 2]), decode_char(src[s + 3]));
            out.push((c0 << 2) | (c1 >> 4));
            out.push((c1 << 4) | (c2 >> 2));
            out.push((c2 << 6) | c3);
            s += 4;
        }
        if len < 45 {
            break;
        }
        s += 1;
    }
    out.truncate(total);
    Some(out)
}

pub fn convert_uudecode(args: &[Value]) -> Result<Value> {
    let a = arity("convert_uudecode", args, 1, 1)?;
    let src = bytes(&a, 0, "string")?;
    match decode(&src).filter(|_| !src.is_empty()) {
        Some(out) => Ok(text(out)),
        None => Err(warning("convert_uudecode(): Argument #1 ($data) is not a valid uuencoded string")),
    }
}
