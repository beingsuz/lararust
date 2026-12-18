use super::args::Args;
use super::iconv_data::TRANSLIT;
use super::mbstring::{self, BAD, Enc};
use super::support::{arity, text, value_error};
use crate::{Result, Value};

const NAME_LIMIT: usize = 64;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Variant {
    Plain,
    Utf16,
    Utf32,
}

#[derive(Clone, Copy)]
struct Charset {
    enc: Enc,
    variant: Variant,
    cp1252: bool,
}

struct Flags {
    translit: bool,
    ignore: bool,
}

const CP1252_HOLES: [u8; 5] = [0x81, 0x8D, 0x8F, 0x90, 0x9D];

fn canonical(upper: &str) -> Option<&'static str> {
    Some(match upper {
        "" | "UTF-8" | "UTF8" => "UTF-8",
        "ASCII" | "US-ASCII" | "ANSI_X3.4-1968" | "ANSI_X3.4-1986" | "ISO_646.IRV:1991" | "ISO646-US" | "US" | "IBM367" | "CP367" | "CSASCII" | "ISO-IR-6" => "ASCII",
        "ISO-8859-1" | "ISO8859-1" | "ISO_8859-1" | "ISO_8859-1:1987" | "ISO-IR-100" | "LATIN1" | "L1" | "IBM819" | "CP819" | "CSISOLATIN1" | "8859_1" => "ISO-8859-1",
        "LATIN2" | "L2" => "ISO-8859-2",
        "LATIN3" | "L3" => "ISO-8859-3",
        "LATIN4" | "L4" => "ISO-8859-4",
        "CYRILLIC" => "ISO-8859-5",
        "ARABIC" => "ISO-8859-6",
        "GREEK" | "GREEK8" | "ELOT_928" | "ECMA-118" => "ISO-8859-7",
        "HEBREW" => "ISO-8859-8",
        "LATIN5" | "L5" => "ISO-8859-9",
        "LATIN6" | "L6" => "ISO-8859-10",
        "LATIN7" | "L7" => "ISO-8859-13",
        "LATIN8" | "L8" => "ISO-8859-14",
        "LATIN-9" | "LATIN9" | "L9" => "ISO-8859-15",
        "LATIN10" | "L10" => "ISO-8859-16",
        "CP1252" | "WINDOWS-1252" | "MS-ANSI" => "Windows-1252",
        "CP1251" | "WINDOWS-1251" | "MS-CYRL" => "Windows-1251",
        "CP1254" | "WINDOWS-1254" | "MS-TURK" => "Windows-1254",
        "CP850" | "IBM850" | "850" => "CP850",
        "CP866" | "IBM866" | "866" => "CP866",
        "UNICODELITTLE" => "UCS-2LE",
        "UNICODEBIG" => "UCS-2BE",
        "ISO-10646/UCS2/" => "UCS-2LE",
        "ISO-10646/UCS4/" | "ISO-10646" | "10646-1:1993" => "UCS-4",
        _ => return None,
    })
}

fn resolve(raw: &str) -> Option<Charset> {
    let base = raw.split("//").next().unwrap_or("").trim().to_ascii_uppercase();
    let name = match canonical(&base) {
        Some(n) => n.to_owned(),
        None => {
            if let Some(n) = ["ISO-8859-", "ISO8859-", "ISO_8859-"].iter().find_map(|p| base.strip_prefix(p)) {
                format!("ISO-8859-{n}")
            } else {
                base.clone()
            }
        }
    };
    if matches!(name.as_str(), "8BIT" | "7BIT" | "BINARY" | "AUTO" | "PASS") {
        return None;
    }
    let enc = mbstring::lookup(&name)?;
    if !mbstring::is_supported(enc) {
        return None;
    }
    let canonical_name = mbstring::name(enc);
    let (target, variant) = match canonical_name {
        "UTF-16" => ("UTF-16LE", Variant::Utf16),
        "UTF-32" => ("UTF-32LE", Variant::Utf32),
        "UCS-2" => ("UCS-2LE", Variant::Plain),
        "UCS-4" => ("UCS-4BE", Variant::Plain),
        other => (other, Variant::Plain),
    };
    let enc = mbstring::lookup(target)?;
    Some(Charset { enc, variant, cp1252: canonical_name == "Windows-1252" })
}

fn flags(raw: &str) -> Flags {
    let mut f = Flags { translit: false, ignore: false };
    let tokens: Vec<&str> = raw.split("//").skip(1).collect();
    for token in tokens.iter().rev() {
        if token.eq_ignore_ascii_case("TRANSLIT") {
            f.translit = true;
        } else if *token == "IGNORE" {
            f.ignore = true;
        } else {
            break;
        }
    }
    f
}

fn utf8_ends_incomplete(raw: &[u8]) -> bool {
    match raw.utf8_chunks().last() {
        Some(chunk) if !chunk.invalid().is_empty() => {
            std::str::from_utf8(chunk.invalid()).err().is_some_and(|e| e.error_len().is_none())
        }
        _ => false,
    }
}

fn width_of(cs: &Charset) -> usize {
    match mbstring::name(cs.enc) {
        "UTF-32LE" | "UTF-32BE" | "UCS-4" | "UCS-4LE" | "UCS-4BE" => 4,
        "UCS-2LE" | "UCS-2BE" | "UTF-16LE" | "UTF-16BE" => 2,
        _ => 1,
    }
}

struct Decoded {
    units: Vec<u32>,
    clean: bool,
}

fn decode_charset(cs: &Charset, raw: &[u8], ignore: bool) -> Result<Decoded> {
    let (enc, body) = match (cs.variant, raw) {
        (Variant::Utf16, [0xFF, 0xFE, rest @ ..]) => (cs.enc, rest),
        (Variant::Utf16, [0xFE, 0xFF, rest @ ..]) => (mbstring::lookup("UTF-16BE").unwrap_or(cs.enc), rest),
        (Variant::Utf32, [0xFF, 0xFE, 0, 0, rest @ ..]) => (cs.enc, rest),
        (Variant::Utf32, [0, 0, 0xFE, 0xFF, rest @ ..]) => (mbstring::lookup("UTF-32BE").unwrap_or(cs.enc), rest),
        _ => (cs.enc, raw),
    };
    let width = width_of(cs);
    let mut clean = if mbstring::name(enc) == "UTF-8" { !utf8_ends_incomplete(body) } else { width == 1 || body.len() % width == 0 };
    let mut units = mbstring::decode(enc, body)?;
    if cs.cp1252 {
        for (unit, byte) in units.iter_mut().zip(body) {
            if CP1252_HOLES.contains(byte) {
                *unit = BAD;
            }
        }
    }
    let ucs4 = mbstring::name(enc).starts_with("UCS-4");
    let limit = if ucs4 { 0x7FFF_FFFF } else { 0x10_FFFF };
    let bad = |w: u32| w == BAD || w > limit || (!ucs4 && (0xD800..=0xDFFF).contains(&w));
    if ignore {
        units.retain(|w| !bad(*w));
    } else if let Some(first) = units.iter().position(|w| bad(*w)) {
        units.truncate(first);
        clean = false;
    }
    Ok(Decoded { units, clean })
}

fn put_extended(w: u32, out: &mut Vec<u8>) {
    if w < 0x20_0000 {
        out.extend([0xF0 | (w >> 18) as u8, 0x80 | ((w >> 12) & 0x3F) as u8, 0x80 | ((w >> 6) & 0x3F) as u8, 0x80 | (w & 0x3F) as u8]);
    } else if w < 0x400_0000 {
        out.extend([0xF8 | (w >> 24) as u8, 0x80 | ((w >> 18) & 0x3F) as u8, 0x80 | ((w >> 12) & 0x3F) as u8, 0x80 | ((w >> 6) & 0x3F) as u8, 0x80 | (w & 0x3F) as u8]);
    } else {
        out.extend([
            0xFC | (w >> 30) as u8,
            0x80 | ((w >> 24) & 0x3F) as u8,
            0x80 | ((w >> 18) & 0x3F) as u8,
            0x80 | ((w >> 12) & 0x3F) as u8,
            0x80 | ((w >> 6) & 0x3F) as u8,
            0x80 | (w & 0x3F) as u8,
        ]);
    }
}

fn encode_charset(cs: &Charset, units: &[u32], flags: &Flags) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(units.len());
    if !units.is_empty() {
        match cs.variant {
            Variant::Utf16 => out.extend([0xFF, 0xFE]),
            Variant::Utf32 => out.extend([0xFF, 0xFE, 0, 0]),
            Variant::Plain => {}
        }
    }
    for &w in units {
        if w > 0x10_FFFF && mbstring::name(cs.enc) == "UTF-8" && w <= 0x7FFF_FFFF {
            put_extended(w, &mut out);
            continue;
        }
        let hole = cs.cp1252 && w < 0x100 && CP1252_HOLES.contains(&(w as u8));
        if !hole && mbstring::try_put(cs.enc, w, &mut out) {
            continue;
        }
        if flags.translit {
            let replacement = TRANSLIT.binary_search_by_key(&w, |e| e.0).ok().map_or("?", |i| TRANSLIT[i].1);
            for c in replacement.chars() {
                mbstring::try_put(cs.enc, c as u32, &mut out);
            }
            continue;
        }
        if flags.ignore {
            continue;
        }
        return None;
    }
    Some(out)
}

fn convert_string(raw: &[u8], from: &str, to: &str) -> Result<Option<Vec<u8>>> {
    let (Some(source), Some(target)) = (resolve(from), resolve(to)) else { return Ok(None) };
    let flags = flags(to);
    let decoded = decode_charset(&source, raw, flags.ignore)?;
    if !decoded.clean {
        return Ok(None);
    }
    Ok(encode_charset(&target, &decoded.units, &flags))
}

pub fn iconv(args: &[Value]) -> Result<Value> {
    let a = arity("iconv", args, 3, 3)?;
    let from = a.string(0, "from_encoding")?;
    let to = a.string(1, "to_encoding")?;
    let raw = a.bytes(2, "string")?;
    if from.len() >= NAME_LIMIT || to.len() >= NAME_LIMIT {
        return Ok(Value::Bool(false));
    }
    Ok(convert_string(&raw, &from, &to)?.map_or(Value::Bool(false), text))
}

fn charset_arg(a: &Args, i: usize) -> Result<Option<Charset>> {
    let name = match a.get(i) {
        None | Some(Value::Null) => String::from("UTF-8"),
        Some(Value::Array(_)) => return Err(a.mismatch(i, "encoding", "?string")),
        Some(_) => a.string(i, "encoding")?,
    };
    if name.len() >= NAME_LIMIT {
        return Ok(None);
    }
    Ok(resolve(&name))
}

fn strict_units(cs: &Charset, raw: &[u8]) -> Result<Option<Vec<u32>>> {
    let decoded = decode_charset(cs, raw, false)?;
    Ok(decoded.clean.then_some(decoded.units))
}

pub fn iconv_strlen(args: &[Value]) -> Result<Value> {
    let a = arity("iconv_strlen", args, 1, 2)?;
    let raw = a.bytes(0, "string")?;
    let Some(cs) = charset_arg(&a, 1)? else { return Ok(Value::Bool(false)) };
    Ok(strict_units(&cs, &raw)?.map_or(Value::Bool(false), |u| Value::Int(u.len() as i64)))
}

pub fn iconv_substr(args: &[Value]) -> Result<Value> {
    let a = arity("iconv_substr", args, 2, 4)?;
    let raw = a.bytes(0, "string")?;
    let mut offset = a.int(1, "offset")?;
    let length = if a.present(2) { Some(a.int(2, "length").map_err(|_| a.mismatch(2, "length", "?int"))?) } else { None };
    let Some(cs) = charset_arg(&a, 3)? else { return Ok(Value::Bool(false)) };
    let mut len = length.unwrap_or(raw.len() as i64);
    let Some(units) = strict_units(&cs, &raw)? else { return Ok(Value::Bool(false)) };
    let total = units.len() as i64;
    if offset < 0 {
        offset += total;
        if offset < 0 {
            offset = 0;
        }
    } else if offset > total {
        offset = total;
    }
    if len < 0 {
        len += total - offset;
        if len < 0 {
            len = 0;
        }
    } else if len > total {
        len = total;
    }
    if offset + len > total {
        len = total - offset;
    }
    if len == 0 {
        return Ok(Value::Str(String::new()));
    }
    let slice = &units[offset as usize..(offset + len) as usize];
    let plain = Flags { translit: false, ignore: false };
    Ok(encode_charset(&cs, slice, &plain).map_or(Value::Bool(false), text))
}

fn search(
    name: &'static str,
    args: &[Value],
    reverse: bool,
) -> Result<Value> {
    let a = arity(name, args, 2, if reverse { 3 } else { 4 })?;
    let haystack = a.bytes(0, "haystack")?;
    let needle = a.bytes(1, "needle")?;
    let (mut offset, charset_at) = if reverse { (0, 2) } else { (a.int_or(2, "offset", 0)?, 3) };
    let Some(cs) = charset_arg(&a, charset_at)? else { return Ok(Value::Bool(false)) };
    if !reverse && offset < 0 {
        let Some(units) = strict_units(&cs, &haystack)? else { return Ok(Value::Bool(false)) };
        offset += units.len() as i64;
        if offset < 0 {
            return Err(value_error(format!("{name}(): Argument #3 ($offset) must be contained in argument #1 ($haystack)")));
        }
    }
    if needle.is_empty() {
        return Ok(Value::Bool(false));
    }
    let Some(needle_units) = strict_units(&cs, &needle)? else { return Ok(Value::Bool(false)) };
    let decoded = decode_charset(&cs, &haystack, false)?;
    let hay = decoded.units;
    let broken = !decoded.clean && !hay.is_empty();
    let offset = offset as usize;
    let m = needle_units.len();
    let found = if m == 0 || m > hay.len() {
        None
    } else {
        let last_start = hay.len() - m;
        let matches = |i: &usize| hay[*i..*i + m] == needle_units[..];
        if offset > last_start {
            None
        } else if reverse {
            (offset..=last_start).rev().find(matches)
        } else {
            (offset..=last_start).find(matches)
        }
    };
    let error_flagged = match found {
        Some(i) if !reverse => broken && i + m == hay.len(),
        _ => broken,
    };
    if error_flagged {
        return Ok(Value::Bool(false));
    }
    if found.is_none() && offset > hay.len() {
        return Err(value_error(format!("{name}(): Argument #3 ($offset) must be contained in argument #1 ($haystack)")));
    }
    Ok(found.map_or(Value::Bool(false), |i| Value::Int(i as i64)))
}

pub fn iconv_strpos(args: &[Value]) -> Result<Value> {
    search("iconv_strpos", args, false)
}

pub fn iconv_strrpos(args: &[Value]) -> Result<Value> {
    search("iconv_strrpos", args, true)
}
