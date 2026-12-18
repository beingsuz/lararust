use std::borrow::Cow;
use std::cell::RefCell;

use super::args::Args;
use super::mbstring_data as data;
use super::support::{arity, text, value_error};
use super::util::find_bytes;
use crate::{Array, Error, Key, Result, Value};

pub(crate) const BAD: u32 = u32::MAX;
const UNTIL_END: usize = usize::MAX;
const FIRST_WIDE: u32 = 0x1100;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Enc(pub(crate) usize);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Order {
    Detect,
    Big,
    Little,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Codec {
    Utf8,
    Ascii,
    Latin1,
    Bit8,
    Bit7,
    Utf16(Order),
    Ucs2(Order),
    Utf32(Order),
    Ucs4(Order),
    Single(usize),
    Unsupported,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    None,
    Char,
    Long,
    Entity,
    BadUtf8,
}

struct State {
    internal: usize,
    mode: Mode,
    subst: u32,
    language: usize,
    illegal_chars: usize,
    default_detect: Vec<usize>,
    detect: Vec<usize>,
}

const LANGUAGES: &[(&str, &str, &[&str], &[&str])] = &[
    ("uni", "uni", &["universal"], &["ASCII", "UTF-8"]),
    ("Japanese", "ja", &[], &["ASCII", "JIS", "UTF-8", "EUC-JP", "SJIS"]),
    ("Korean", "ko", &[], &["ASCII", "UTF-8", "EUC-KR", "UHC"]),
    ("Simplified Chinese", "zh-cn", &[], &["ASCII", "UTF-8", "EUC-CN", "CP936"]),
    ("Traditional Chinese", "zh-tw", &[], &["ASCII", "UTF-8", "EUC-TW", "BIG-5"]),
    ("English", "en", &[], &["ASCII", "UTF-8"]),
    ("German", "de", &["Deutsch"], &["ASCII", "UTF-8"]),
    ("Russian", "ru", &[], &["ASCII", "UTF-8", "KOI8-R", "Windows-1251", "CP866"]),
    ("Ukrainian", "ua", &[], &["ASCII", "UTF-8", "KOI8-U"]),
    ("Armenian", "hy", &[], &["ASCII", "UTF-8", "ArmSCII-8"]),
    ("Turkish", "tr", &[], &["ASCII", "UTF-8", "Windows-1254", "ISO-8859-9"]),
    ("neutral", "neutral", &[], &["ASCII", "UTF-8"]),
];

const NEUTRAL: usize = 11;

fn orders(names: &[&str]) -> Vec<usize> {
    names.iter().filter_map(|n| lookup(n)).map(|e| e.0).collect()
}

impl State {
    fn initial() -> Self {
        let default_detect = orders(LANGUAGES[NEUTRAL].3);
        Self {
            internal: lookup("UTF-8").map_or(0, |e| e.0),
            mode: Mode::Char,
            subst: 63,
            language: NEUTRAL,
            illegal_chars: 0,
            detect: default_detect.clone(),
            default_detect,
        }
    }
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::initial());
}

pub(crate) fn reset() {
    STATE.with(|s| *s.borrow_mut() = State::initial());
}

fn internal() -> Enc {
    STATE.with(|s| Enc(s.borrow().internal))
}

pub(crate) fn illegal_state() -> (Mode, u32) {
    STATE.with(|s| {
        let s = s.borrow();
        (s.mode, s.subst)
    })
}

pub(crate) fn lookup(name: &str) -> Option<Enc> {
    let find = |f: &dyn Fn(&(&str, &str, &[&str])) -> bool| data::ENCODINGS.iter().position(f).map(Enc);
    find(&|e| e.0.eq_ignore_ascii_case(name))
        .or_else(|| find(&|e| !e.1.is_empty() && e.1.eq_ignore_ascii_case(name)))
        .or_else(|| find(&|e| e.2.iter().any(|a| a.eq_ignore_ascii_case(name))))
}

pub(crate) fn name(enc: Enc) -> &'static str {
    name_of(enc)
}

fn name_of(enc: Enc) -> &'static str {
    data::ENCODINGS[enc.0].0
}

fn order_of(name: &str) -> Order {
    if name.ends_with("BE") {
        Order::Big
    } else if name.ends_with("LE") {
        Order::Little
    } else {
        Order::Detect
    }
}

fn codec(enc: Enc) -> Codec {
    let name = name_of(enc);
    match name {
        "UTF-8" => Codec::Utf8,
        "ASCII" => Codec::Ascii,
        "ISO-8859-1" => Codec::Latin1,
        "8bit" => Codec::Bit8,
        "7bit" => Codec::Bit7,
        n if n.starts_with("UTF-16") => Codec::Utf16(order_of(n)),
        n if n.starts_with("UCS-2") => Codec::Ucs2(order_of(n)),
        n if n.starts_with("UTF-32") => Codec::Utf32(order_of(n)),
        n if n.starts_with("UCS-4") => Codec::Ucs4(order_of(n)),
        n => data::SINGLE_BYTE.iter().position(|(t, _)| *t == n).map_or(Codec::Unsupported, Codec::Single),
    }
}

pub(crate) fn is_supported(enc: Enc) -> bool {
    codec(enc) != Codec::Unsupported
}

fn usable(enc: Enc) -> Result<Codec> {
    match codec(enc) {
        Codec::Unsupported => Err(Error::of(
            "Error",
            format!("mbstring: the \"{}\" encoding is not available in this runtime", name_of(enc)),
        )),
        c => Ok(c),
    }
}

fn fixed_width(enc: Enc) -> Option<usize> {
    match codec(enc) {
        Codec::Ascii | Codec::Latin1 | Codec::Bit8 | Codec::Bit7 | Codec::Single(_) => Some(1),
        Codec::Ucs2(_) => Some(2),
        Codec::Utf32(_) | Codec::Ucs4(_) => Some(4),
        _ => None,
    }
}

fn word(b: &[u8], at: usize, little: bool) -> u32 {
    if little { u32::from(b[at + 1]) << 8 | u32::from(b[at]) } else { u32::from(b[at]) << 8 | u32::from(b[at + 1]) }
}

fn dword(b: &[u8], at: usize, little: bool) -> u32 {
    let w = [b[at], b[at + 1], b[at + 2], b[at + 3]];
    if little { u32::from_le_bytes(w) } else { u32::from_be_bytes(w) }
}

fn decode_utf8(raw: &[u8]) -> Vec<u32> {
    let mut out = Vec::with_capacity(raw.len());
    for chunk in raw.utf8_chunks() {
        out.extend(chunk.valid().chars().map(|c| c as u32));
        if !chunk.invalid().is_empty() {
            out.push(BAD);
        }
    }
    out
}

fn decode_utf16(raw: &[u8], order: Order) -> Vec<u32> {
    let mut at = 0;
    let mut little = order == Order::Little;
    if order == Order::Detect && raw.len() >= 2 {
        match word(raw, 0, false) {
            0xFFFE => {
                little = true;
                at = 2;
            }
            0xFEFF => at = 2,
            _ => {}
        }
    }
    let end = at + ((raw.len() - at) & !1);
    let mut out = Vec::with_capacity(raw.len() / 2);
    while at < end {
        let n = word(raw, at, little);
        at += 2;
        if (0xD800..=0xDBFF).contains(&n) {
            if at < end {
                let n2 = word(raw, at, little);
                if (0xD800..=0xDBFF).contains(&n2) {
                    out.push(BAD);
                } else if (0xDC00..=0xDFFF).contains(&n2) {
                    at += 2;
                    out.push((((n & 0x3FF) << 10) | (n2 & 0x3FF)) + 0x10000);
                } else {
                    at += 2;
                    out.push(BAD);
                    out.push(n2);
                }
            } else {
                out.push(BAD);
            }
        } else if (0xDC00..=0xDFFF).contains(&n) {
            out.push(BAD);
        } else {
            out.push(n);
        }
    }
    if raw.len() & 1 == 1 {
        out.push(BAD);
    }
    out
}

fn decode_ucs2(raw: &[u8], order: Order) -> Vec<u32> {
    let mut at = 0;
    let mut little = order == Order::Little;
    if order == Order::Detect && raw.len() >= 2 {
        match word(raw, 0, false) {
            0xFFFE => {
                little = true;
                at = 2;
            }
            0xFEFF => at = 2,
            _ => {}
        }
    }
    let end = at + ((raw.len() - at) & !1);
    let mut out: Vec<u32> = (at..end).step_by(2).map(|i| word(raw, i, little)).collect();
    if raw.len() & 1 == 1 {
        out.push(BAD);
    }
    out
}

fn decode_wide(raw: &[u8], order: Order, utf32: bool) -> Vec<u32> {
    let mut at = 0;
    let mut little = order == Order::Little;
    if order == Order::Detect && raw.len() >= 4 {
        match dword(raw, 0, false) {
            0xFFFE_0000 => {
                little = true;
                at = 4;
            }
            0xFEFF => at = 4,
            _ => {}
        }
    }
    let end = at + ((raw.len() - at) & !3);
    let mut out: Vec<u32> = (at..end)
        .step_by(4)
        .map(|i| {
            let w = dword(raw, i, little);
            if utf32 && (w >= 0x11_0000 || (0xD800..=0xDFFF).contains(&w)) { BAD } else { w }
        })
        .collect();
    if (raw.len() - at) & 3 != 0 {
        out.push(BAD);
    }
    out
}

pub(crate) fn decode(enc: Enc, raw: &[u8]) -> Result<Vec<u32>> {
    Ok(match usable(enc)? {
        Codec::Utf8 => decode_utf8(raw),
        Codec::Ascii | Codec::Bit7 => raw.iter().map(|&c| if c < 0x80 { u32::from(c) } else { BAD }).collect(),
        Codec::Latin1 | Codec::Bit8 => raw.iter().map(|&c| u32::from(c)).collect(),
        Codec::Single(i) => {
            let table = &data::SINGLE_BYTE[i].1;
            raw.iter()
                .map(|&c| match c {
                    0..=0x7F => u32::from(c),
                    _ => match table[usize::from(c) - 128] {
                        0 => BAD,
                        v => u32::from(v),
                    },
                })
                .collect()
        }
        Codec::Utf16(o) => decode_utf16(raw, o),
        Codec::Ucs2(o) => decode_ucs2(raw, o),
        Codec::Utf32(o) => decode_wide(raw, o, true),
        Codec::Ucs4(o) => decode_wide(raw, o, false),
        Codec::Unsupported => Vec::new(),
    })
}

fn put_utf8(w: u32, out: &mut Vec<u8>, lenient: bool) -> bool {
    if w < 0x80 {
        out.push(w as u8);
    } else if w < 0x800 {
        out.extend([0xC0 | (w >> 6) as u8, 0x80 | (w & 0x3F) as u8]);
    } else if (0xD800..=0xDFFF).contains(&w) && !lenient {
        return false;
    } else if w < 0x10000 {
        out.extend([0xE0 | (w >> 12) as u8, 0x80 | ((w >> 6) & 0x3F) as u8, 0x80 | (w & 0x3F) as u8]);
    } else if w < 0x11_0000 {
        out.extend([
            0xF0 | (w >> 18) as u8,
            0x80 | ((w >> 12) & 0x3F) as u8,
            0x80 | ((w >> 6) & 0x3F) as u8,
            0x80 | (w & 0x3F) as u8,
        ]);
    } else {
        return false;
    }
    true
}

fn put_word(w: u32, little: bool, out: &mut Vec<u8>) {
    let v = (w as u16).to_be_bytes();
    if little { out.extend([v[1], v[0]]) } else { out.extend(v) }
}

fn put(c: Codec, w: u32, out: &mut Vec<u8>, lenient: bool) -> bool {
    match c {
        Codec::Utf8 => return put_utf8(w, out, lenient),
        Codec::Ascii | Codec::Bit7 if w < 0x80 => out.push(w as u8),
        Codec::Latin1 | Codec::Bit8 if w < 0x100 => out.push(w as u8),
        Codec::Single(i) => {
            if w < 0x80 {
                out.push(w as u8);
            } else if let Some(p) = data::SINGLE_BYTE[i].1.iter().position(|&v| u32::from(v) == w && v != 0) {
                out.push(p as u8 + 128);
            } else {
                return false;
            }
        }
        Codec::Utf16(o) => {
            let little = o == Order::Little;
            if w < 0x10000 {
                put_word(w, little, out);
            } else if w < 0x11_0000 {
                put_word(((w >> 10) - 0x40) | 0xD800, little, out);
                put_word((w & 0x3FF) | 0xDC00, little, out);
            } else {
                return false;
            }
        }
        Codec::Ucs2(o) if w < 0x10000 => put_word(w, o == Order::Little, out),
        Codec::Utf32(o) if w < 0x11_0000 => out.extend(if o == Order::Little { w.to_le_bytes() } else { w.to_be_bytes() }),
        Codec::Ucs4(o) if w != BAD => out.extend(if o == Order::Little { w.to_le_bytes() } else { w.to_be_bytes() }),
        _ => return false,
    }
    true
}

fn illegal(c: Codec, w: u32, mode: Mode, subst: u32, out: &mut Vec<u8>, errors: &mut usize) {
    *errors += 1;
    if mode == Mode::BadUtf8 {
        out.push(0xFF);
        return;
    }
    let mut marker: Vec<u32> = Vec::new();
    if w == BAD {
        if mode != Mode::None {
            marker.push(subst);
        }
    } else {
        match mode {
            Mode::Char => marker.push(subst),
            Mode::Long => marker.extend(format!("U+{w:X}").bytes().map(u32::from)),
            Mode::Entity => marker.extend(format!("&#x{w:X};").bytes().map(u32::from)),
            Mode::None | Mode::BadUtf8 => {}
        }
    }
    let (next_mode, next_subst) = if mode == Mode::Char && subst != 63 { (Mode::Char, 63) } else { (Mode::None, subst) };
    for m in marker {
        if !put(c, m, out, false) {
            illegal(c, m, next_mode, next_subst, out, errors);
        }
    }
}

pub(crate) fn encode_with(enc: Enc, units: &[u32], mode: Mode, subst: u32) -> Result<(Vec<u8>, usize)> {
    let c = usable(enc)?;
    let mut out = Vec::with_capacity(units.len());
    let mut errors = 0;
    for &w in units {
        if !put(c, w, &mut out, mode == Mode::BadUtf8) {
            illegal(c, w, mode, subst, &mut out, &mut errors);
        }
    }
    Ok((out, errors))
}

pub(crate) fn encode(enc: Enc, units: &[u32]) -> Result<Vec<u8>> {
    let (mode, subst) = illegal_state();
    encode_with(enc, units, mode, subst).map(|r| r.0)
}

pub(crate) fn try_put(enc: Enc, w: u32, out: &mut Vec<u8>) -> bool {
    match codec(enc) {
        Codec::Unsupported => false,
        c => put(c, w, out, false),
    }
}

pub(crate) fn utf8_enc() -> Enc {
    lookup("UTF-8").unwrap_or(Enc(0))
}

fn is_utf8(enc: Enc) -> bool {
    codec(enc) == Codec::Utf8
}

pub(crate) fn convert(from: Enc, to: Enc, raw: &[u8]) -> Result<(Vec<u8>, usize)> {
    let (mode, subst) = illegal_state();
    let result = encode_with(to, &decode(from, raw)?, mode, subst)?;
    STATE.with(|s| s.borrow_mut().illegal_chars += result.1);
    Ok(result)
}

fn char_count(enc: Enc, raw: &[u8]) -> Result<usize> {
    if let Some(w) = fixed_width(enc) {
        return Ok(raw.len() / w);
    }
    if is_utf8(enc) && std::str::from_utf8(raw).is_ok() {
        return Ok(raw.iter().filter(|b| (**b & 0xC0) != 0x80).count());
    }
    Ok(decode(enc, raw)?.len())
}

fn get_substr(enc: Enc, input: &[u8], from: usize, len: usize) -> Result<Vec<u8>> {
    if len == 0 || from >= input.len() {
        return Ok(Vec::new());
    }
    if let Some(w) = fixed_width(enc) {
        let from = from.saturating_mul(w);
        if from >= input.len() {
            return Ok(Vec::new());
        }
        let len = len.saturating_mul(w).min(input.len() - from);
        return Ok(input[from..from + len].to_vec());
    }
    let units = decode(enc, input)?;
    if from >= units.len() {
        return Ok(Vec::new());
    }
    let end = from.saturating_add(len).min(units.len());
    encode(enc, &units[from..end])
}

fn utf8_len_at(b: u8) -> usize {
    match b {
        0xC2..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF4 => 4,
        _ => 1,
    }
}

fn enc_error(func: &str, position: usize, name: &str, given: &str) -> Error {
    value_error(format!("{func}(): Argument #{position} (${name}) must be a valid encoding, \"{given}\" given"))
}

fn nullable_string(a: &Args, i: usize, name: &str) -> Result<Option<String>> {
    match a.get(i) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(_)) => Err(a.mismatch(i, name, "?string")),
        Some(_) => a.string(i, name).map(Some),
    }
}

fn nullable_int(a: &Args, i: usize, name: &str) -> Result<i64> {
    a.int(i, name).map_err(|_| a.mismatch(i, name, "?int"))
}

fn enc_arg(a: &Args, i: usize, name: &str) -> Result<Enc> {
    match nullable_string(a, i, name)? {
        None => Ok(internal()),
        Some(n) => lookup(&n).ok_or_else(|| enc_error(a.func, i + 1, name, &n)),
    }
}

fn require_name(a: &Args, i: usize, name: &str) -> Result<Enc> {
    let n = a.string(i, name)?;
    lookup(&n).ok_or_else(|| enc_error(a.func, i + 1, name, &n))
}

fn lookup_list(func: &str, position: usize, name: &str, names: &[String]) -> Result<Vec<Enc>> {
    let mut out: Vec<Enc> = Vec::new();
    let mut included_auto = false;
    for n in names {
        if n.eq_ignore_ascii_case("auto") {
            if !included_auto {
                included_auto = true;
                out.extend(STATE.with(|s| s.borrow().default_detect.clone()).into_iter().map(Enc));
            }
        } else {
            out.push(lookup(n).ok_or_else(|| {
                value_error(format!("{func}(): Argument #{position} (${name}) contains invalid encoding \"{n}\""))
            })?);
        }
    }
    Ok(out)
}

fn split_list(raw: &str) -> Vec<String> {
    if raw.is_empty() {
        return Vec::new();
    }
    let trimmed = if raw.len() > 2 && raw.starts_with('"') && raw.ends_with('"') { &raw[1..raw.len() - 1] } else { raw };
    trimmed.split(',').map(|p| p.trim_matches([' ', '\t']).to_owned()).collect()
}

fn encoding_list(a: &Args, i: usize, name: &str) -> Result<Option<Vec<Enc>>> {
    let names = match a.get(i) {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Array(arr)) => arr.iter().map(|(_, v)| v.to_php_string()).collect::<Vec<_>>(),
        Some(_) => split_list(&a.string(i, name)?),
    };
    lookup_list(a.func, i + 1, name, &names).map(Some)
}

pub fn mb_internal_encoding(args: &[Value]) -> Result<Value> {
    let a = arity("mb_internal_encoding", args, 0, 1)?;
    match nullable_string(&a, 0, "encoding")? {
        None => Ok(Value::Str(name_of(internal()).into())),
        Some(n) => {
            let enc = lookup(&n).ok_or_else(|| enc_error(a.func, 1, "encoding", &n))?;
            STATE.with(|s| s.borrow_mut().internal = enc.0);
            Ok(Value::Bool(true))
        }
    }
}

pub fn mb_language(args: &[Value]) -> Result<Value> {
    let a = arity("mb_language", args, 0, 1)?;
    let Some(n) = nullable_string(&a, 0, "language")? else {
        return Ok(Value::Str(STATE.with(|s| LANGUAGES[s.borrow().language].0.to_owned())));
    };
    let found = [
        LANGUAGES.iter().position(|l| l.0.eq_ignore_ascii_case(&n)),
        LANGUAGES.iter().position(|l| l.1.eq_ignore_ascii_case(&n)),
        LANGUAGES.iter().position(|l| l.2.iter().any(|x| x.eq_ignore_ascii_case(&n))),
    ]
    .into_iter()
    .flatten()
    .next();
    match found {
        Some(i) => {
            let defaults = orders(LANGUAGES[i].3);
            STATE.with(|s| {
                let mut s = s.borrow_mut();
                s.language = i;
                s.default_detect = defaults;
            });
            Ok(Value::Bool(true))
        }
        None => {
            STATE.with(|s| s.borrow_mut().language = NEUTRAL);
            Err(value_error(format!("mb_language(): Argument #1 ($language) must be a valid language, \"{n}\" given")))
        }
    }
}

pub fn mb_substitute_character(args: &[Value]) -> Result<Value> {
    let a = arity("mb_substitute_character", args, 0, 1)?;
    let number = match a.get(0) {
        None | Some(Value::Null) => {
            let (mode, subst) = illegal_state();
            return Ok(match mode {
                Mode::None => Value::Str("none".into()),
                Mode::Long => Value::Str("long".into()),
                Mode::Entity => Value::Str("entity".into()),
                _ => Value::Int(i64::from(subst)),
            });
        }
        Some(Value::Str(s)) => {
            let mode = match s.to_ascii_lowercase().as_str() {
                "none" => Mode::None,
                "long" => Mode::Long,
                "entity" => Mode::Entity,
                _ => {
                    return Err(value_error(
                        "mb_substitute_character(): Argument #1 ($substitute_character) must be \"none\", \"long\", \"entity\" or a valid codepoint",
                    ));
                }
            };
            STATE.with(|st| st.borrow_mut().mode = mode);
            return Ok(Value::Bool(true));
        }
        Some(Value::Int(n)) => *n,
        Some(Value::Bool(b)) => i64::from(*b),
        Some(Value::Float(f)) if f.fract() == 0.0 => *f as i64,
        Some(_) => return Err(a.mismatch(0, "substitute_character", "string|int|null")),
    };
    if !(0..0x11_0000).contains(&number) || (0xD800..=0xDFFF).contains(&number) {
        return Err(value_error("mb_substitute_character(): Argument #1 ($substitute_character) is not a valid codepoint"));
    }
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.mode = Mode::Char;
        s.subst = number as u32;
    });
    Ok(Value::Bool(true))
}

pub fn mb_list_encodings(args: &[Value]) -> Result<Value> {
    arity("mb_list_encodings", args, 0, 0)?;
    Ok(Value::from(data::ENCODINGS.iter().map(|e| Value::Str(e.0.into())).collect::<Vec<_>>()))
}

pub fn mb_encoding_aliases(args: &[Value]) -> Result<Value> {
    let a = arity("mb_encoding_aliases", args, 1, 1)?;
    let enc = require_name(&a, 0, "encoding")?;
    Ok(Value::from(data::ENCODINGS[enc.0].2.iter().map(|x| Value::Str((*x).into())).collect::<Vec<_>>()))
}

pub fn mb_detect_order(args: &[Value]) -> Result<Value> {
    let a = arity("mb_detect_order", args, 0, 1)?;
    match encoding_list(&a, 0, "encoding")? {
        None => Ok(Value::from(
            STATE.with(|s| s.borrow().detect.iter().map(|i| Value::Str(data::ENCODINGS[*i].0.into())).collect::<Vec<_>>()),
        )),
        Some(list) if list.is_empty() => Err(value_error("mb_detect_order(): Argument #1 ($encoding) must specify at least one encoding")),
        Some(list) => {
            STATE.with(|s| s.borrow_mut().detect = list.into_iter().map(|e| e.0).collect());
            Ok(Value::Bool(true))
        }
    }
}

pub fn mb_strlen(args: &[Value]) -> Result<Value> {
    let a = arity("mb_strlen", args, 1, 2)?;
    let raw = a.bytes(0, "string")?;
    let enc = enc_arg(&a, 1, "encoding")?;
    Ok(Value::Int(char_count(enc, &raw)? as i64))
}

pub fn mb_substr(args: &[Value]) -> Result<Value> {
    let a = arity("mb_substr", args, 2, 4)?;
    let raw = a.bytes(0, "string")?;
    let from = a.int(1, "start")?;
    let length = if a.present(2) { Some(nullable_int(&a, 2, "length")?) } else { None };
    if from == i64::MIN {
        return Err(value_error("mb_substr(): Argument #2 ($start) must be between -9223372036854775807 and 9223372036854775807"));
    }
    if length == Some(i64::MIN) {
        return Err(value_error("mb_substr(): Argument #3 ($length) must be between -9223372036854775807 and 9223372036854775807"));
    }
    let enc = enc_arg(&a, 3, "encoding")?;
    let mblen = if from < 0 || length.is_some_and(|l| l < 0) { char_count(enc, &raw)? as i128 } else { 0 };
    let real_from: i128 = if from >= 0 {
        i128::from(from)
    } else if i128::from(-from) < mblen {
        mblen + i128::from(from)
    } else {
        0
    };
    let real_len: i128 = match length {
        None => UNTIL_END as i128,
        Some(l) if l >= 0 => i128::from(l),
        Some(l) if real_from < mblen && i128::from(-l) < mblen - real_from => (mblen - real_from) + i128::from(l),
        Some(_) => 0,
    };
    Ok(text(get_substr(enc, &raw, real_from.min(UNTIL_END as i128) as usize, real_len.min(UNTIL_END as i128) as usize)?))
}

pub fn mb_str_split(args: &[Value]) -> Result<Value> {
    let a = arity("mb_str_split", args, 1, 3)?;
    let raw = a.bytes(0, "string")?;
    let mut split = a.int_or(1, "length", 1)?;
    if split <= 0 {
        return Err(value_error("mb_str_split(): Argument #2 ($length) must be greater than 0"));
    }
    if split > i64::from(u32::MAX / 4) {
        return Err(value_error("mb_str_split(): Argument #2 ($length) is too large"));
    }
    if split as usize > raw.len() {
        split = raw.len() as i64;
    }
    let split = split as usize;
    let enc = enc_arg(&a, 2, "encoding")?;
    if raw.is_empty() {
        return Ok(Value::from(Vec::<Value>::new()));
    }
    let mut parts: Vec<Value> = Vec::new();
    if let Some(w) = fixed_width(enc) {
        let chunk = w * split;
        parts.extend(raw.chunks(chunk).map(|c| text(c.to_vec())));
    } else if is_utf8(enc) {
        let mut p = 0;
        while p < raw.len() {
            let start = p;
            let mut n = 0;
            while n < split && p < raw.len() {
                p += utf8_len_at(raw[p]);
                n += 1;
            }
            parts.push(text(raw[start..p.min(raw.len())].to_vec()));
        }
    } else {
        let units = decode(enc, &raw)?;
        for chunk in units.chunks(split) {
            parts.push(text(encode(enc, chunk)?));
        }
    }
    Ok(Value::from(parts))
}

fn to_utf8_marked<'a>(enc: Enc, raw: &'a [u8]) -> Result<Cow<'a, [u8]>> {
    if is_utf8(enc) {
        return Ok(Cow::Borrowed(raw));
    }
    let (out, _) = encode_with(utf8_enc(), &decode(enc, raw)?, Mode::BadUtf8, 0)?;
    Ok(Cow::Owned(out))
}

fn utf8_pointer(h: &[u8], start: usize, offset: i64) -> Option<usize> {
    let end = h.len();
    if offset < 0 {
        let mut pos = end;
        let mut left = offset;
        while left < 0 {
            if pos <= start {
                return None;
            }
            pos -= 1;
            let c = h[pos];
            if c < 0x80 || (c & 0xC0) != 0x80 {
                left += 1;
            }
        }
        Some(pos)
    } else {
        let mut pos = start;
        let mut left = offset;
        while left > 0 {
            if pos >= end {
                return None;
            }
            pos += utf8_len_at(h[pos]);
            left -= 1;
        }
        Some(pos.min(end))
    }
}

fn utf8_offset(b: &[u8]) -> usize {
    b.iter().filter(|c| (**c & 0xC0) != 0x80).count()
}

fn memnstr(h: &[u8], from: usize, n: &[u8]) -> Option<usize> {
    if n.is_empty() {
        return Some(from);
    }
    find_bytes(h, n, from)
}

fn memnrstr(h: &[u8], start: usize, end: usize, n: &[u8]) -> Option<usize> {
    if n.is_empty() {
        return Some(end);
    }
    let window = h.get(start..end)?;
    if n.len() > window.len() {
        return None;
    }
    (0..=window.len() - n.len()).rev().find(|i| &window[*i..*i + n.len()] == n).map(|i| i + start)
}

enum Found {
    At(usize),
    Missing,
    BadOffset,
}

fn find_pos(h: &[u8], n: &[u8], offset: i64, reverse: bool) -> Found {
    let Some(pointer) = utf8_pointer(h, 0, offset) else { return Found::BadOffset };
    if h.len() < n.len() {
        return Found::Missing;
    }
    let found = if !reverse {
        memnstr(h, pointer, n)
    } else if offset >= 0 {
        memnrstr(h, pointer, h.len(), n)
    } else {
        let needle_chars = utf8_offset(n) as i64;
        let limit = utf8_pointer(&h[..], pointer, needle_chars).unwrap_or(h.len());
        memnrstr(h, 0, limit, n)
    };
    found.map_or(Found::Missing, |p| Found::At(utf8_offset(&h[..p])))
}

fn locate(haystack: &[u8], needle: &[u8], offset: i64, enc: Enc, reverse: bool, fold: bool) -> Result<Found> {
    let (h, n) = if fold {
        let fold_one = |raw: &[u8]| -> Result<Vec<u8>> {
            let units = fold_simple_units(&decode(enc, raw)?);
            Ok(encode_with(utf8_enc(), &units, Mode::BadUtf8, 0)?.0)
        };
        (Cow::Owned(fold_one(haystack)?), Cow::Owned(fold_one(needle)?))
    } else {
        (to_utf8_marked(enc, haystack)?, to_utf8_marked(enc, needle)?)
    };
    Ok(find_pos(&h, &n, offset, reverse))
}

fn strpos_family(name: &'static str, args: &[Value], reverse: bool, fold: bool) -> Result<Value> {
    let a = arity(name, args, 2, 4)?;
    let haystack = a.bytes(0, "haystack")?;
    let needle = a.bytes(1, "needle")?;
    let offset = a.int_or(2, "offset", 0)?;
    let enc = enc_arg(&a, 3, "encoding")?;
    match locate(&haystack, &needle, offset, enc, reverse, fold)? {
        Found::At(p) => Ok(Value::Int(p as i64)),
        Found::Missing => Ok(Value::Bool(false)),
        Found::BadOffset => Err(value_error(format!("{name}(): Argument #3 ($offset) must be contained in argument #1 ($haystack)"))),
    }
}

pub fn mb_strpos(args: &[Value]) -> Result<Value> {
    strpos_family("mb_strpos", args, false, false)
}

pub fn mb_strrpos(args: &[Value]) -> Result<Value> {
    strpos_family("mb_strrpos", args, true, false)
}

pub fn mb_stripos(args: &[Value]) -> Result<Value> {
    strpos_family("mb_stripos", args, false, true)
}

pub fn mb_strripos(args: &[Value]) -> Result<Value> {
    strpos_family("mb_strripos", args, true, true)
}

fn strstr_family(name: &'static str, args: &[Value], reverse: bool, fold: bool) -> Result<Value> {
    let a = arity(name, args, 2, 4)?;
    let haystack = a.bytes(0, "haystack")?;
    let needle = a.bytes(1, "needle")?;
    let before = a.bool_or(2, "before_needle", false)?;
    let enc = enc_arg(&a, 3, "encoding")?;
    match locate(&haystack, &needle, 0, enc, reverse, fold)? {
        Found::At(n) => Ok(text(if before { get_substr(enc, &haystack, 0, n)? } else { get_substr(enc, &haystack, n, UNTIL_END)? })),
        _ => Ok(Value::Bool(false)),
    }
}

pub fn mb_strstr(args: &[Value]) -> Result<Value> {
    strstr_family("mb_strstr", args, false, false)
}

pub fn mb_strrchr(args: &[Value]) -> Result<Value> {
    strstr_family("mb_strrchr", args, true, false)
}

pub fn mb_stristr(args: &[Value]) -> Result<Value> {
    strstr_family("mb_stristr", args, false, true)
}

pub fn mb_strrichr(args: &[Value]) -> Result<Value> {
    strstr_family("mb_strrichr", args, true, true)
}

pub fn mb_substr_count(args: &[Value]) -> Result<Value> {
    let a = arity("mb_substr_count", args, 2, 3)?;
    let haystack = a.bytes(0, "haystack")?;
    let needle = a.bytes(1, "needle")?;
    if needle.is_empty() {
        return Err(value_error("mb_substr_count(): Argument #2 ($needle) must not be empty"));
    }
    let enc = enc_arg(&a, 2, "encoding")?;
    let h = to_utf8_marked(enc, &haystack)?;
    let n = to_utf8_marked(enc, &needle)?;
    if n.is_empty() {
        return Err(value_error("mb_substr_count(): Argument #2 ($needle) must not be empty"));
    }
    let mut count = 0;
    let mut at = 0;
    while let Some(p) = find_bytes(&h, &n, at) {
        count += 1;
        at = p + n.len();
    }
    Ok(Value::Int(count))
}

pub(crate) fn character_width(c: u32) -> usize {
    if c < FIRST_WIDE {
        return 1;
    }
    match data::WIDE.binary_search_by(|(lo, hi)| {
        if c < *lo {
            std::cmp::Ordering::Greater
        } else if c > *hi {
            std::cmp::Ordering::Less
        } else {
            std::cmp::Ordering::Equal
        }
    }) {
        Ok(_) => 2,
        Err(_) => 1,
    }
}

pub fn mb_strwidth(args: &[Value]) -> Result<Value> {
    let a = arity("mb_strwidth", args, 1, 2)?;
    let raw = a.bytes(0, "string")?;
    let enc = enc_arg(&a, 1, "encoding")?;
    Ok(Value::Int(decode(enc, &raw)?.iter().map(|c| character_width(*c)).sum::<usize>() as i64))
}

pub fn mb_str_pad(args: &[Value]) -> Result<Value> {
    let a = arity("mb_str_pad", args, 2, 5)?;
    let input = a.bytes(0, "string")?;
    let target = a.int(1, "length")?;
    let pad = if a.get(2).is_none() { b" ".to_vec() } else { a.bytes(2, "pad_string")? };
    let kind = a.int_or(3, "pad_type", 1)?;
    let enc = enc_arg(&a, 4, "encoding")?;
    let length = char_count(enc, &input)?;
    if target < 0 || target as usize <= length {
        return Ok(text(input));
    }
    if pad.is_empty() {
        return Err(value_error("mb_str_pad(): Argument #3 ($pad_string) must not be empty"));
    }
    if !(0..=2).contains(&kind) {
        return Err(value_error("mb_str_pad(): Argument #4 ($pad_type) must be STR_PAD_LEFT, STR_PAD_RIGHT, or STR_PAD_BOTH"));
    }
    let pad_length = char_count(enc, &pad)?;
    if pad_length == 0 {
        return Err(value_error("mb_str_pad(): Argument #3 ($pad_string) must not be empty"));
    }
    let total = target as usize - length;
    let (left, right) = match kind {
        0 => (total, 0),
        1 => (0, total),
        _ => (total / 2, total - total / 2),
    };
    let fill = |count: usize| -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        for _ in 0..count / pad_length {
            bytes.extend_from_slice(&pad);
        }
        bytes.extend(get_substr(enc, &pad, 0, count % pad_length)?);
        Ok(bytes)
    };
    let mut out = fill(left)?;
    out.extend_from_slice(&input);
    out.extend(fill(right)?);
    Ok(text(out))
}

pub fn mb_ord(args: &[Value]) -> Result<Value> {
    let a = arity("mb_ord", args, 1, 2)?;
    let raw = a.bytes(0, "string")?;
    if raw.is_empty() {
        return Err(value_error("mb_ord(): Argument #1 ($string) must not be empty"));
    }
    let enc = enc_arg(&a, 1, "encoding")?;
    unsupported_for_codepoints("mb_ord", enc)?;
    let units = decode(enc, &raw[..raw.len().min(16)])?;
    Ok(match units.first() {
        Some(w) if *w != BAD => Value::Int(i64::from(*w)),
        _ => Value::Bool(false),
    })
}

fn unsupported_for_codepoints(func: &str, enc: Enc) -> Result<()> {
    let name = name_of(enc);
    let blocked = matches!(name, "BASE64" | "UUENCODE" | "HTML-ENTITIES" | "Quoted-Printable" | "UTF-7" | "UTF7-IMAP")
        || name.starts_with("JIS")
        || name.starts_with("ISO-2022")
        || name.starts_with("CP5022");
    if blocked {
        return Err(value_error(format!("{func}() does not support the \"{name}\" encoding")));
    }
    Ok(())
}

pub fn mb_chr(args: &[Value]) -> Result<Value> {
    let a = arity("mb_chr", args, 1, 2)?;
    let cp = a.int(0, "codepoint")?;
    let enc = enc_arg(&a, 1, "encoding")?;
    unsupported_for_codepoints("mb_chr", enc)?;
    if !(0..=0x10_FFFF).contains(&cp) {
        return Ok(Value::Bool(false));
    }
    let cp = cp as u32;
    if is_utf8(enc) {
        let mut out = Vec::new();
        return Ok(if put_utf8(cp, &mut out, false) { text(out) } else { Value::Bool(false) });
    }
    let (mode, subst) = illegal_state();
    let (out, errors) = encode_with(enc, &[cp], mode, subst)?;
    Ok(if errors == 0 { text(out) } else { Value::Bool(false) })
}

pub fn mb_scrub(args: &[Value]) -> Result<Value> {
    let a = arity("mb_scrub", args, 1, 2)?;
    let raw = a.bytes(0, "string")?;
    let enc = enc_arg(&a, 1, "encoding")?;
    if is_utf8(enc) && std::str::from_utf8(&raw).is_ok() {
        return Ok(text(raw));
    }
    Ok(text(convert(enc, enc, &raw)?.0))
}

pub(crate) fn check_bytes(enc: Enc, raw: &[u8]) -> Result<bool> {
    if is_utf8(enc) {
        return Ok(std::str::from_utf8(raw).is_ok());
    }
    Ok(!decode(enc, raw)?.contains(&BAD))
}

fn check_value(value: &Value, enc: Enc) -> Result<bool> {
    match value {
        Value::Array(items) => {
            for (k, v) in items.iter() {
                if let Key::Str(s) = k
                    && !check_bytes(enc, &crate::bytes::to_bytes(s))?
                {
                    return Ok(false);
                }
                if !check_value(v, enc)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        Value::Str(s) => check_bytes(enc, &crate::bytes::to_bytes(s)),
        Value::Int(_) | Value::Float(_) | Value::Null | Value::Bool(_) => Ok(true),
        Value::Object(_) => Ok(false),
    }
}

pub fn mb_check_encoding(args: &[Value]) -> Result<Value> {
    let a = arity("mb_check_encoding", args, 0, 2)?;
    let enc = enc_arg(&a, 1, "encoding")?;
    match a.get(0) {
        None | Some(Value::Null) => Ok(Value::Bool(STATE.with(|s| s.borrow().illegal_chars == 0))),
        Some(Value::Array(_)) => Ok(Value::Bool(check_value(a.get(0).unwrap_or(&Value::Null), enc)?)),
        Some(_) => Ok(Value::Bool(check_bytes(enc, &a.bytes(0, "value")?)?)),
    }
}

fn lookup_range(table: &[(u32, u32)], cp: u32) -> bool {
    table
        .binary_search_by(|(lo, hi)| {
            if cp < *lo {
                std::cmp::Ordering::Greater
            } else if cp > *hi {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

fn is_cased(cp: u32) -> bool {
    lookup_range(data::CASED, cp)
}

fn is_ignorable(cp: u32) -> bool {
    lookup_range(data::CASE_IGNORABLE, cp)
}

fn table_entry(table: &'static [(u32, &'static str)], cp: u32) -> Option<&'static str> {
    table.binary_search_by_key(&cp, |e| e.0).ok().map(|i| table[i].1)
}

fn push_str(out: &mut Vec<u32>, s: &str) {
    out.extend(s.chars().map(|c| c as u32));
}

fn upper_raw(cp: u32, out: &mut Vec<u32>) {
    if let Some(s) = table_entry(data::UPPER, cp) {
        push_str(out, s);
    } else if let Some(c) = char::from_u32(cp) {
        out.extend(c.to_uppercase().map(|c| c as u32));
    } else {
        out.push(cp);
    }
}

fn lower_raw(cp: u32, out: &mut Vec<u32>) {
    if let Some(s) = table_entry(data::LOWER, cp) {
        push_str(out, s);
    } else if let Some(c) = char::from_u32(cp) {
        out.extend(c.to_lowercase().map(|c| c as u32));
    } else {
        out.push(cp);
    }
}

fn title_raw(cp: u32, out: &mut Vec<u32>) {
    match table_entry(data::TITLE, cp) {
        Some(s) => push_str(out, s),
        None => upper_raw(cp, out),
    }
}

fn fold_raw(cp: u32, out: &mut Vec<u32>) {
    if let Some(s) = table_entry(data::FOLD, cp) {
        push_str(out, s);
    } else if let Some(c) = char::from_u32(cp) {
        out.extend(c.to_lowercase().map(|c| c as u32));
    } else {
        out.push(cp);
    }
}

fn single_or_self(cp: u32, mapped: impl Iterator<Item = char>) -> u32 {
    let m: Vec<char> = mapped.collect();
    if m.len() == 1 { m[0] as u32 } else { cp }
}

fn simple(table: &'static [(u32, &'static str)], cp: u32, rust: fn(char) -> Vec<char>) -> u32 {
    if let Some(s) = table_entry(table, cp) {
        return s.chars().next().map_or(cp, |c| c as u32);
    }
    match char::from_u32(cp) {
        Some(c) => single_or_self(cp, rust(c).into_iter()),
        None => cp,
    }
}

fn rust_upper(c: char) -> Vec<char> {
    c.to_uppercase().collect()
}

fn rust_lower(c: char) -> Vec<char> {
    c.to_lowercase().collect()
}

fn upper_simple(cp: u32) -> u32 {
    simple(data::UPPER_S, cp, rust_upper)
}

fn lower_simple(cp: u32) -> u32 {
    simple(data::LOWER_S, cp, rust_lower)
}

fn title_simple(cp: u32) -> u32 {
    simple(data::TITLE_S, cp, rust_upper)
}

fn fold_simple(cp: u32) -> u32 {
    simple(data::FOLD_S, cp, rust_lower)
}

fn fold_simple_units(units: &[u32]) -> Vec<u32> {
    units.iter().map(|w| if *w > 0xFF_FFFF { *w } else { fold_simple(*w) }).collect()
}

fn final_sigma(w: &[u32], i: usize) -> bool {
    let mut j = i;
    while j > 0 && is_ignorable(w[j - 1]) {
        j -= 1;
    }
    if j == 0 || !is_cased(w[j - 1]) {
        return false;
    }
    let mut k = i + 1;
    while k < w.len() && is_ignorable(w[k]) {
        k += 1;
    }
    !(k < w.len() && is_cased(w[k]))
}

pub(crate) fn convert_case_units(mode: i64, w: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(w.len());
    let mut title_mode = false;
    for (i, &cp) in w.iter().enumerate() {
        if cp > 0xFF_FFFF {
            out.push(cp);
            continue;
        }
        match mode {
            0 => upper_raw(cp, &mut out),
            1 => {
                if cp == 0x3A3 && final_sigma(w, i) {
                    out.push(0x3C2);
                } else {
                    lower_raw(cp, &mut out);
                }
            }
            2 => {
                if title_mode {
                    if cp == 0x3A3 && final_sigma(w, i) {
                        out.push(0x3C2);
                    } else {
                        lower_raw(cp, &mut out);
                    }
                } else {
                    title_raw(cp, &mut out);
                }
                if !is_ignorable(cp) {
                    title_mode = is_cased(cp);
                }
            }
            3 => fold_raw(cp, &mut out),
            4 => out.push(upper_simple(cp)),
            5 => out.push(lower_simple(cp)),
            6 => {
                out.push(if title_mode { lower_simple(cp) } else { title_simple(cp) });
                if !is_ignorable(cp) {
                    title_mode = is_cased(cp);
                }
            }
            _ => out.push(fold_simple(cp)),
        }
    }
    out
}

fn convert_case_bytes(mode: i64, enc: Enc, raw: &[u8]) -> Result<Vec<u8>> {
    encode(enc, &convert_case_units(mode, &decode(enc, raw)?))
}

pub fn mb_convert_case(args: &[Value]) -> Result<Value> {
    let a = arity("mb_convert_case", args, 2, 3)?;
    let raw = a.bytes(0, "string")?;
    let mode = a.int(1, "mode")?;
    let enc = enc_arg(&a, 2, "encoding")?;
    if !(0..8).contains(&mode) {
        return Err(value_error("mb_convert_case(): Argument #2 ($mode) must be one of the MB_CASE_* constants"));
    }
    Ok(text(convert_case_bytes(mode, enc, &raw)?))
}

pub fn mb_strtoupper(args: &[Value]) -> Result<Value> {
    let a = arity("mb_strtoupper", args, 1, 2)?;
    let raw = a.bytes(0, "string")?;
    let enc = enc_arg(&a, 1, "encoding")?;
    Ok(text(convert_case_bytes(0, enc, &raw)?))
}

pub fn mb_strtolower(args: &[Value]) -> Result<Value> {
    let a = arity("mb_strtolower", args, 1, 2)?;
    let raw = a.bytes(0, "string")?;
    let enc = enc_arg(&a, 1, "encoding")?;
    Ok(text(convert_case_bytes(1, enc, &raw)?))
}

fn first_char_case(name: &'static str, args: &[Value], mode: i64) -> Result<Value> {
    let a = arity(name, args, 1, 2)?;
    let raw = a.bytes(0, "string")?;
    let enc = enc_arg(&a, 1, "encoding")?;
    let first = get_substr(enc, &raw, 0, 1)?;
    let head = convert_case_bytes(mode, enc, &first)?;
    if first == head {
        return Ok(text(raw));
    }
    let mut out = head;
    out.extend(get_substr(enc, &raw, 1, UNTIL_END)?);
    Ok(text(out))
}

pub fn mb_ucfirst(args: &[Value]) -> Result<Value> {
    first_char_case("mb_ucfirst", args, 2)
}

pub fn mb_lcfirst(args: &[Value]) -> Result<Value> {
    first_char_case("mb_lcfirst", args, 1)
}

const TRIM_DEFAULT: &[u32] = &[
    0x20, 0x0C, 0x0A, 0x0D, 0x09, 0x0B, 0x00, 0xA0, 0x1680, 0x2000, 0x2001, 0x2002, 0x2003, 0x2004, 0x2005, 0x2006, 0x2007,
    0x2008, 0x2009, 0x200A, 0x2028, 0x2029, 0x202F, 0x205F, 0x3000, 0x85, 0x180E,
];

fn trim_family(name: &'static str, args: &[Value], left_side: bool, right_side: bool) -> Result<Value> {
    let a = arity(name, args, 1, 3)?;
    let raw = a.bytes(0, "string")?;
    let what = match nullable_string(&a, 1, "characters")? {
        None => None,
        Some(s) => Some(crate::bytes::into_bytes(s)),
    };
    let enc = enc_arg(&a, 2, "encoding")?;
    let set: Vec<u32> = match &what {
        None => TRIM_DEFAULT.to_vec(),
        Some(w) if w.is_empty() => return Ok(text(raw)),
        Some(w) => decode(enc, w)?,
    };
    let units = decode(enc, &raw)?;
    let (mut left, mut right) = (0usize, 0usize);
    let (mut trim_left, trim_right) = (left_side, right_side);
    for w in &units {
        if set.contains(w) {
            if trim_left {
                left += 1;
            }
            if trim_right {
                right += 1;
            }
        } else {
            trim_left = false;
            if trim_right {
                right = 0;
            }
        }
    }
    if left == 0 && right == 0 {
        return Ok(text(raw));
    }
    Ok(text(get_substr(enc, &raw, left, units.len().wrapping_sub(right + left))?))
}

pub fn mb_trim(args: &[Value]) -> Result<Value> {
    trim_family("mb_trim", args, true, true)
}

pub fn mb_ltrim(args: &[Value]) -> Result<Value> {
    trim_family("mb_ltrim", args, true, false)
}

pub fn mb_rtrim(args: &[Value]) -> Result<Value> {
    trim_family("mb_rtrim", args, false, true)
}

fn rare(w: u32) -> bool {
    data::RARE.get((w >> 5) as usize).is_some_and(|word| (word >> (w & 0x1F)) & 1 == 1)
}

fn demerits_for(w: u32) -> u64 {
    if w > 0xFFFF {
        40
    } else if (0x21..=0x2F).contains(&w) {
        6
    } else if rare(w) {
        30
    } else {
        1
    }
}

fn skip_bom(enc: Enc, raw: &[u8]) -> &[u8] {
    match (name_of(enc), raw) {
        ("UTF-8", [0xEF, 0xBB, 0xBF, rest @ ..]) => rest,
        ("UTF-16BE", [0xFE, 0xFF, rest @ ..]) => rest,
        ("UTF-16LE", [0xFF, 0xFE, rest @ ..]) => rest,
        _ => raw,
    }
}

pub(crate) fn guess_encoding(raw: &[u8], list: &[Enc], strict: bool, order_significant: bool) -> Result<Option<Enc>> {
    if list.is_empty() {
        return Ok(None);
    }
    if list.len() == 1 {
        if strict && !check_bytes(list[0], raw)? {
            return Ok(None);
        }
        return Ok(Some(list[0]));
    }
    if raw.is_empty() {
        return Ok(Some(list[0]));
    }
    let length = list.len();
    let mut best: Option<(u64, Enc)> = None;
    for (i, enc) in list.iter().enumerate() {
        let units = decode(*enc, skip_bom(*enc, raw))?;
        let mut demerits: u64 = 0;
        let mut eliminated = false;
        for w in units {
            if w == BAD {
                if strict {
                    eliminated = true;
                    break;
                }
                demerits += 1000;
            } else {
                demerits += demerits_for(w);
            }
        }
        if eliminated {
            continue;
        }
        let multiplier: f32 = if order_significant { (1.0 + (0.3 * i as f64) / length as f64) as f32 } else { 1.0 };
        let scaled = (demerits as f64 * f64::from(multiplier)) as u64;
        if best.is_none_or(|(d, _)| scaled < d) {
            best = Some((scaled, *enc));
        }
    }
    Ok(best.map(|b| b.1))
}

fn remove_non_encodings(list: Vec<Enc>) -> Vec<Enc> {
    list.into_iter().filter(|e| !matches!(name_of(*e), "BASE64" | "UUENCODE" | "HTML-ENTITIES" | "Quoted-Printable" | "7bit" | "8bit")).collect()
}

pub fn mb_detect_encoding(args: &[Value]) -> Result<Value> {
    let a = arity("mb_detect_encoding", args, 1, 3)?;
    let raw = a.bytes(0, "string")?;
    let all_listed = matches!(a.get(1), Some(Value::Array(arr))
        if arr.len() == data::ENCODINGS.len()
            && arr.iter().zip(data::ENCODINGS.iter()).all(|((_, v), e)| matches!(v, Value::Str(s) if s == e.0)));
    let list = match encoding_list(&a, 1, "encodings")? {
        Some(l) => l,
        None => STATE.with(|s| s.borrow().detect.iter().map(|i| Enc(*i)).collect()),
    };
    if list.is_empty() {
        return Err(value_error("mb_detect_encoding(): Argument #2 ($encodings) must specify at least one encoding"));
    }
    let list = remove_non_encodings(list);
    if list.is_empty() {
        return Ok(Value::Bool(false));
    }
    let strict = a.bool_or(2, "strict", false)?;
    if list.len() == 1 && is_utf8(list[0]) && std::str::from_utf8(&raw).is_ok() {
        return Ok(Value::Str(name_of(list[0]).into()));
    }
    Ok(match guess_encoding(&raw, &list, strict, !all_listed)? {
        Some(e) => Value::Str(name_of(e).into()),
        None => Value::Bool(false),
    })
}

fn convert_one(raw: &[u8], to: Enc, from: &[Enc]) -> Result<Option<Vec<u8>>> {
    let source = if from.len() == 1 {
        from[0]
    } else {
        match guess_encoding(raw, from, false, true)? {
            Some(e) => e,
            None => return Ok(None),
        }
    };
    Ok(Some(convert(source, to, raw)?.0))
}

fn convert_array(items: &Array, to: Enc, from: &[Enc]) -> Result<Array> {
    let mut out = Array::new();
    for (k, v) in items.iter() {
        let key = match k {
            Key::Str(s) => match convert_one(&crate::bytes::to_bytes(s), to, from)? {
                Some(b) => Key::Str(crate::bytes::from_vec(b)),
                None => continue,
            },
            Key::Int(i) => Key::Int(*i),
        };
        let value = match v {
            Value::Str(s) => match convert_one(&crate::bytes::to_bytes(s), to, from)? {
                Some(b) => text(b),
                None => continue,
            },
            Value::Array(inner) => Value::Array(std::sync::Arc::new(convert_array(inner, to, from)?)),
            Value::Object(_) => continue,
            other => other.clone(),
        };
        out.insert_key(key, value);
    }
    Ok(out)
}

pub fn mb_convert_encoding(args: &[Value]) -> Result<Value> {
    let a = arity("mb_convert_encoding", args, 2, 3)?;
    let to = require_name(&a, 1, "to_encoding")?;
    let from = match encoding_list(&a, 2, "from_encoding")? {
        Some(l) => l,
        None => vec![internal()],
    };
    let from = if from.len() > 1 { remove_non_encodings(from) } else { from };
    if from.is_empty() {
        return Err(value_error("mb_convert_encoding(): Argument #3 ($from_encoding) must specify at least one encoding"));
    }
    match a.get(0) {
        Some(Value::Array(items)) => Ok(Value::Array(std::sync::Arc::new(convert_array(items, to, &from)?))),
        _ => {
            let raw = a.bytes(0, "string")?;
            Ok(match convert_one(&raw, to, &from)? {
                Some(b) => text(b),
                None => Value::Bool(false),
            })
        }
    }
}
