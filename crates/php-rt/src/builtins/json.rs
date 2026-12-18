use std::cell::Cell;
use std::sync::{Arc, Mutex};

use indexmap::IndexMap;

use super::args::Args;
use super::shortest_float;
use crate::{Array, Error, Key, Object, ObjectRef, Result, Value};

pub const PRETTY_PRINT: i64 = 128;
pub const UNESCAPED_SLASHES: i64 = 64;
pub const UNESCAPED_UNICODE: i64 = 256;
pub const THROW_ON_ERROR: i64 = 4_194_304;
const HEX_TAG: i64 = 1;
const HEX_AMP: i64 = 2;
const HEX_APOS: i64 = 4;
const HEX_QUOT: i64 = 8;
const FORCE_OBJECT: i64 = 16;
const NUMERIC_CHECK: i64 = 32;
const PRESERVE_ZERO_FRACTION: i64 = 1024;
const UNESCAPED_LINE_TERMINATORS: i64 = 2048;
const BIGINT_AS_STRING: i64 = 2;
const OBJECT_AS_ARRAY: i64 = 1;
const PARTIAL_OUTPUT_ON_ERROR: i64 = 512;
const INVALID_UTF8_IGNORE: i64 = 1_048_576;
const INVALID_UTF8_SUBSTITUTE: i64 = 2_097_152;

#[derive(Default)]
pub struct StdClass {
    props: Mutex<IndexMap<String, Value>>,
}

impl StdClass {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_prop(&self, name: &str, value: Value) {
        self.props.lock().unwrap_or_else(|e| e.into_inner()).insert(name.to_owned(), value);
    }

    pub fn get_prop(&self, name: &str) -> Value {
        self.props.lock().unwrap_or_else(|e| e.into_inner()).get(name).cloned().unwrap_or_default()
    }

    pub fn as_array(&self) -> Value {
        let props = self.props.lock().unwrap_or_else(|e| e.into_inner());
        let pairs = props.iter().map(|(k, v)| (Key::from_str(k), v.clone()));
        Value::Array(Arc::new(Array::from_pairs(pairs)))
    }

    pub fn into_value(self) -> Value {
        Value::Object(ObjectRef::new(self))
    }
}

impl Object for StdClass {
    fn class(&self) -> &str {
        "stdClass"
    }

    fn get(&self, name: &str) -> Value {
        self.get_prop(name)
    }

    fn set(&self, name: &str, value: Value) -> Result<()> {
        self.set_prop(name, value);
        Ok(())
    }

    fn to_array(&self) -> Option<Value> {
        Some(self.as_array())
    }
}

thread_local! {
    static LAST_ERROR: Cell<i64> = const { Cell::new(0) };
}

fn error_message(code: i64) -> &'static str {
    match code {
        0 => "No error",
        1 => "Maximum stack depth exceeded",
        3 => "Control character error, possibly incorrectly encoded",
        4 => "Syntax error",
        5 => "Malformed UTF-8 characters, possibly incorrectly encoded",
        7 => "Inf and NaN cannot be JSON encoded",
        10 => "Single unpaired UTF-16 surrogate in unicode escape",
        _ => "Unknown error",
    }
}

pub fn json_last_error(_args: &[Value]) -> Result<Value> {
    Ok(Value::Int(LAST_ERROR.with(Cell::get)))
}

pub fn json_last_error_msg(_args: &[Value]) -> Result<Value> {
    Ok(Value::Str(error_message(LAST_ERROR.with(Cell::get)).into()))
}

fn fail(code: i64, flags: i64, failure: Value) -> Result<Value> {
    if flags & THROW_ON_ERROR != 0 {
        return Err(Error::Exception { class: "JsonException".into(), message: error_message(code).into(), code, response: None, thrown: None });
    }
    LAST_ERROR.with(|c| c.set(code));
    Ok(failure)
}

fn succeed(flags: i64, value: Value) -> Result<Value> {
    if flags & THROW_ON_ERROR == 0 {
        LAST_ERROR.with(|c| c.set(0));
    }
    Ok(value)
}

struct Encoder {
    flags: i64,
    partial: Cell<i64>,
    thrown: std::cell::RefCell<Option<crate::Error>>,
}

impl Encoder {
    fn has(&self, flag: i64) -> bool {
        self.flags & flag != 0
    }

    fn string(&self, text: &str, out: &mut String) -> std::result::Result<(), i64> {
        if crate::bytes::is_utf8(text) {
            out.push('"');
            for c in text.chars() {
                self.character(c, out);
            }
            out.push('"');
            return Ok(());
        }
        let raw = crate::bytes::to_bytes(text);
        let mut body = String::new();
        for chunk in raw.utf8_chunks() {
            for c in chunk.valid().chars() {
                self.character(c, &mut body);
            }
            if chunk.invalid().is_empty() || self.has(INVALID_UTF8_IGNORE) {
                continue;
            }
            if !self.has(INVALID_UTF8_SUBSTITUTE) {
                if self.has(PARTIAL_OUTPUT_ON_ERROR) {
                    self.partial.set(5);
                    out.push_str("null");
                    return Ok(());
                }
                return Err(5);
            }
            self.character('\u{fffd}', &mut body);
        }
        out.push('"');
        out.push_str(&body);
        out.push('"');
        Ok(())
    }

    fn character(&self, c: char, out: &mut String) {
        match c {
            '"' if self.has(HEX_QUOT) => out.push_str("\\u0022"),
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '/' if self.has(UNESCAPED_SLASHES) => out.push('/'),
            '/' => out.push_str("\\/"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '<' | '>' if self.has(HEX_TAG) => out.push_str(if c == '<' { "\\u003C" } else { "\\u003E" }),
            '&' if self.has(HEX_AMP) => out.push_str("\\u0026"),
            '\'' if self.has(HEX_APOS) => out.push_str("\\u0027"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            '\u{2028}' | '\u{2029}' if self.has(UNESCAPED_UNICODE) && !self.has(UNESCAPED_LINE_TERMINATORS) => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c if (c as u32) > 0x7f && !self.has(UNESCAPED_UNICODE) => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
            c => out.push(c),
        }
    }

    fn float(&self, f: f64) -> std::result::Result<String, i64> {
        if !f.is_finite() {
            return Err(7);
        }
        let mut text = shortest_float(f).replace('E', "e");
        if self.has(PRESERVE_ZERO_FRACTION) && !text.contains(['.', 'e']) {
            text.push_str(".0");
        }
        Ok(text)
    }

    fn newline(&self, depth: usize, out: &mut String) {
        if self.has(PRETTY_PRINT) {
            out.push('\n');
            out.push_str(&"    ".repeat(depth));
        }
    }

    fn container(&self, entries: Vec<(Option<String>, Value)>, depth: usize, out: &mut String) -> std::result::Result<(), i64> {
        let is_object = entries.first().is_some_and(|(k, _)| k.is_some());
        let (open, close) = if is_object { ('{', '}') } else { ('[', ']') };
        out.push(open);
        for (i, (key, value)) in entries.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            self.newline(depth + 1, out);
            if let Some(key) = key {
                self.string(key, out)?;
                out.push(':');
                if self.has(PRETTY_PRINT) {
                    out.push(' ');
                }
            }
            self.value(value, depth + 1, out)?;
        }
        if !entries.is_empty() {
            self.newline(depth, out);
        }
        out.push(close);
        Ok(())
    }

    fn array(&self, array: &Array, depth: usize, out: &mut String) -> std::result::Result<(), i64> {
        if array.is_empty() {
            out.push_str(if self.has(FORCE_OBJECT) { "{}" } else { "[]" });
            return Ok(());
        }
        let as_object = self.has(FORCE_OBJECT) || !array.is_list();
        let entries = array
            .iter()
            .map(|(k, v)| (as_object.then(|| k.to_string()), v.clone()))
            .collect();
        self.container(entries, depth, out)
    }

    fn value(&self, value: &Value, depth: usize, out: &mut String) -> std::result::Result<(), i64> {
        match value {
            Value::Null => out.push_str("null"),
            Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Value::Int(i) => out.push_str(&i.to_string()),
            Value::Float(f) => out.push_str(&self.float(*f)?),
            Value::Str(s) => self.encode_string(s, out)?,
            Value::Array(a) => self.array(a, depth, out)?,
            Value::Object(o) if o.instance_of("JsonSerializable") => {
                match crate::class::block_on(value.call("jsonSerialize", vec![])) {
                    Ok(serialized) => self.value(&serialized, depth, out)?,
                    Err(error) => {
                        *self.thrown.borrow_mut() = Some(error);
                        return Err(0);
                    }
                }
            }
            Value::Object(o) if o.instance_of("UnitEnum") => {
                if !o.instance_of("BackedEnum") {
                    return Err(11);
                }
                self.value(&value.prop("value"), depth, out)?
            }
            Value::Object(o) => match o.to_array() {
                Some(Value::Array(a)) => {
                    let class_name = o.class().to_owned();
                    let entries: Vec<(Option<String>, Value)> = a
                        .iter()
                        .filter(|(k, _)| crate::class::property_scope(&class_name, &k.to_string()).0 == crate::class::Visibility::Public)
                        .map(|(k, v)| (Some(k.to_string()), v.clone()))
                        .collect();
                    if entries.is_empty() {
                        out.push_str("{}");
                    } else {
                        self.container(entries, depth, out)?;
                    }
                }
                _ => out.push_str("{}"),
            },
        }
        Ok(())
    }

    fn encode_string(&self, text: &str, out: &mut String) -> std::result::Result<(), i64> {
        if self.has(NUMERIC_CHECK) {
            match Value::Str(text.to_owned()).numeric() {
                Some(crate::value::Numeric::Int(i)) => {
                    out.push_str(&i.to_string());
                    return Ok(());
                }
                Some(crate::value::Numeric::Float(f)) if f.is_finite() => {
                    out.push_str(&shortest_float(f).replace('E', "e"));
                    return Ok(());
                }
                _ => {}
            }
        }
        self.string(text, out)
    }
}

pub fn json_encode(args: &[Value]) -> Result<Value> {
    let a = Args::checked("json_encode", args)?;
    let flags = a.int_or(1, "flags", 0)?;
    let mut out = String::new();
    let encoder = Encoder { flags, partial: Cell::new(0), thrown: std::cell::RefCell::new(None) };
    let outcome = encoder.value(&a.value(0), 0, &mut out);
    if let Some(error) = encoder.thrown.borrow_mut().take() {
        return Err(error);
    }
    match outcome {
        Ok(()) if encoder.partial.get() != 0 => {
            LAST_ERROR.with(|c| c.set(encoder.partial.get()));
            Ok(Value::Str(out))
        }
        Ok(()) => succeed(flags, Value::Str(out)),
        Err(code) => fail(code, flags, Value::Bool(false)),
    }
}

struct Decoder<'a> {
    bytes: &'a [u8],
    at: usize,
    assoc: bool,
    flags: i64,
    max_depth: usize,
}

type Parsed = std::result::Result<Value, i64>;

impl Decoder<'_> {
    fn skip_whitespace(&mut self) {
        while self.at < self.bytes.len() && matches!(self.bytes[self.at], b' ' | b'\t' | b'\n' | b'\r') {
            self.at += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn expect_word(&mut self, word: &str, value: Value) -> Parsed {
        if self.bytes[self.at..].starts_with(word.as_bytes()) {
            self.at += word.len();
            Ok(value)
        } else {
            Err(4)
        }
    }

    fn value(&mut self, depth: usize) -> Parsed {
        self.skip_whitespace();
        match self.peek() {
            Some(b'{') => self.object(depth + 1),
            Some(b'[') => self.list(depth + 1),
            Some(b'"') => self.string().map(Value::Str),
            Some(b't') => self.expect_word("true", Value::Bool(true)),
            Some(b'f') => self.expect_word("false", Value::Bool(false)),
            Some(b'n') => self.expect_word("null", Value::Null),
            Some(b'-' | b'0'..=b'9') => self.number(),
            _ => Err(4),
        }
    }

    fn number(&mut self) -> Parsed {
        let start = self.at;
        if self.peek() == Some(b'-') {
            self.at += 1;
        }
        match self.peek() {
            Some(b'0') => self.at += 1,
            Some(b'1'..=b'9') => self.digits(),
            _ => return Err(4),
        }
        let mut is_float = false;
        if self.peek() == Some(b'.') {
            self.at += 1;
            if !self.peek().is_some_and(|c| c.is_ascii_digit()) {
                return Err(4);
            }
            self.digits();
            is_float = true;
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.at += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.at += 1;
            }
            if !self.peek().is_some_and(|c| c.is_ascii_digit()) {
                return Err(4);
            }
            self.digits();
            is_float = true;
        }
        let text = std::str::from_utf8(&self.bytes[start..self.at]).map_err(|_| 4)?;
        if !is_float {
            if let Ok(i) = text.parse::<i64>() {
                return Ok(Value::Int(i));
            }
            if self.flags & BIGINT_AS_STRING != 0 {
                return Ok(Value::Str(text.to_owned()));
            }
        }
        text.parse::<f64>().map(Value::Float).map_err(|_| 4)
    }

    fn digits(&mut self) {
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.at += 1;
        }
    }

    fn hex4(&mut self) -> std::result::Result<u32, i64> {
        let slice = self.bytes.get(self.at..self.at + 4).ok_or(4)?;
        let text = std::str::from_utf8(slice).map_err(|_| 4)?;
        self.at += 4;
        u32::from_str_radix(text, 16).map_err(|_| 4)
    }

    fn unicode_escape(&mut self) -> std::result::Result<char, i64> {
        let first = self.hex4()?;
        if (0xD800..0xDC00).contains(&first) {
            if !self.bytes[self.at..].starts_with(b"\\u") {
                return Err(10);
            }
            self.at += 2;
            let second = self.hex4()?;
            if !(0xDC00..0xE000).contains(&second) {
                return Err(10);
            }
            return char::from_u32(0x10000 + ((first - 0xD800) << 10) + (second - 0xDC00)).ok_or(4);
        }
        char::from_u32(first).ok_or(10)
    }

    fn string(&mut self) -> std::result::Result<String, i64> {
        self.at += 1;
        let mut out: Vec<u8> = Vec::new();
        loop {
            let c = self.peek().ok_or(4)?;
            self.at += 1;
            match c {
                b'"' => break,
                b'\\' => {
                    let escape = self.peek().ok_or(4)?;
                    self.at += 1;
                    match escape {
                        b'"' => out.push(b'"'),
                        b'\\' => out.push(b'\\'),
                        b'/' => out.push(b'/'),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'u' => {
                            let ch = self.unicode_escape()?;
                            out.extend_from_slice(ch.to_string().as_bytes());
                        }
                        _ => return Err(4),
                    }
                }
                c if c < 0x20 => return Err(3),
                c => out.push(c),
            }
        }
        std::str::from_utf8(&out).map_err(|_| 5)?;
        Ok(crate::bytes::from_vec(out))
    }

    fn list(&mut self, depth: usize) -> Parsed {
        if depth >= self.max_depth {
            return Err(1);
        }
        self.at += 1;
        let mut items = Array::new();
        self.skip_whitespace();
        if self.peek() == Some(b']') {
            self.at += 1;
            return Ok(Value::Array(Arc::new(items)));
        }
        loop {
            items.push(self.value(depth)?);
            self.skip_whitespace();
            match self.peek() {
                Some(b',') => self.at += 1,
                Some(b']') => {
                    self.at += 1;
                    return Ok(Value::Array(Arc::new(items)));
                }
                _ => return Err(4),
            }
        }
    }

    fn object(&mut self, depth: usize) -> Parsed {
        if depth >= self.max_depth {
            return Err(1);
        }
        self.at += 1;
        let mut pairs: Vec<(String, Value)> = Vec::new();
        self.skip_whitespace();
        if self.peek() == Some(b'}') {
            self.at += 1;
            return Ok(self.finish_object(pairs));
        }
        loop {
            self.skip_whitespace();
            if self.peek() != Some(b'"') {
                return Err(4);
            }
            let key = self.string()?;
            self.skip_whitespace();
            if self.peek() != Some(b':') {
                return Err(4);
            }
            self.at += 1;
            pairs.push((key, self.value(depth)?));
            self.skip_whitespace();
            match self.peek() {
                Some(b',') => self.at += 1,
                Some(b'}') => {
                    self.at += 1;
                    return Ok(self.finish_object(pairs));
                }
                _ => return Err(4),
            }
        }
    }

    fn finish_object(&self, pairs: Vec<(String, Value)>) -> Value {
        if self.assoc {
            let mut array = Array::new();
            for (key, value) in pairs {
                array.insert_key(Key::from_str(&key), value);
            }
            return Value::Array(Arc::new(array));
        }
        let object = StdClass::new();
        for (key, value) in pairs {
            object.set_prop(&key, value);
        }
        object.into_value()
    }
}

pub fn json_decode(args: &[Value]) -> Result<Value> {
    let a = Args::checked("json_decode", args)?;
    let text = a.string(0, "json")?;
    let depth = a.int_or(2, "depth", 512)?;
    let flags = a.int_or(3, "flags", 0)?;
    let assoc = match a.get(1) {
        Some(Value::Null) | None => flags & OBJECT_AS_ARRAY != 0,
        Some(v) => v.truthy(),
    };
    if depth <= 0 {
        return Err(Error::of("ValueError", "json_decode(): Argument #3 ($depth) must be greater than 0"));
    }
    let raw = crate::bytes::to_bytes(&text);
    let mut decoder = Decoder { bytes: &raw, at: 0, assoc, flags, max_depth: depth as usize };
    let parsed = decoder.value(0).and_then(|v| {
        decoder.skip_whitespace();
        if decoder.at == decoder.bytes.len() { Ok(v) } else { Err(4) }
    });
    match parsed {
        Ok(value) => succeed(flags, value),
        Err(code) => fail(code, flags, Value::Null),
    }
}

