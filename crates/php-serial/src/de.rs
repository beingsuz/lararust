use std::collections::HashMap;
use std::fmt;

use crate::value::{Key, Value};

const MAX_DEPTH: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub offset: usize,
    pub reason: &'static str,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid serialized PHP value at byte {}: {}", self.offset, self.reason)
    }
}

impl std::error::Error for Error {}

pub fn unserialize(input: &[u8]) -> Result<Value, Error> {
    let mut parser = Parser { input, pos: 0, slots: Vec::new(), depth: 0 };
    let value = parser.value()?;
    if parser.pos != input.len() {
        return Err(parser.error("trailing bytes"));
    }
    Ok(value)
}

struct Parser<'a> {
    input: &'a [u8],
    pos: usize,
    slots: Vec<Option<Value>>,
    depth: usize,
}

impl Parser<'_> {
    fn error(&self, reason: &'static str) -> Error {
        Error { offset: self.pos, reason }
    }

    fn peek(&self) -> Option<u8> {
        self.input.get(self.pos).copied()
    }

    fn expect(&mut self, byte: u8) -> Result<(), Error> {
        if self.peek() == Some(byte) {
            self.pos += 1;
            Ok(())
        } else {
            Err(self.error("unexpected byte"))
        }
    }

    fn until(&mut self, end: u8) -> Result<&[u8], Error> {
        let start = self.pos;
        let len = self.input[start..].iter().position(|b| *b == end).ok_or_else(|| self.error("unterminated token"))?;
        self.pos = start + len + 1;
        Ok(&self.input[start..start + len])
    }

    fn int_until(&mut self, end: u8) -> Result<i64, Error> {
        let at = self.pos;
        let text = self.until(end)?;
        let text = std::str::from_utf8(text).map_err(|_| Error { offset: at, reason: "invalid integer" })?;
        let digits = text.strip_prefix(['-', '+']).unwrap_or(text);
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err(Error { offset: at, reason: "invalid integer" });
        }
        text.parse().map_err(|_| Error { offset: at, reason: "integer out of range" })
    }

    fn length(&mut self, end: u8) -> Result<usize, Error> {
        let at = self.pos;
        let n = self.int_until(end)?;
        usize::try_from(n).map_err(|_| Error { offset: at, reason: "negative length" })
    }

    fn quoted(&mut self, len: usize) -> Result<Vec<u8>, Error> {
        self.expect(b'"')?;
        let end = self.pos.checked_add(len).filter(|end| *end <= self.input.len()).ok_or_else(|| self.error("string too long"))?;
        let bytes = self.input[self.pos..end].to_vec();
        self.pos = end;
        self.expect(b'"')?;
        Ok(bytes)
    }

    fn escaped(&mut self, len: usize) -> Result<Vec<u8>, Error> {
        self.expect(b'"')?;
        let mut out = Vec::with_capacity(len);
        while out.len() < len {
            let byte = self.peek().ok_or_else(|| self.error("string too long"))?;
            self.pos += 1;
            if byte != b'\\' {
                out.push(byte);
                continue;
            }
            let hex = self.input.get(self.pos..self.pos + 2).ok_or_else(|| self.error("bad escape"))?;
            let text = std::str::from_utf8(hex).map_err(|_| self.error("bad escape"))?;
            out.push(u8::from_str_radix(text, 16).map_err(|_| self.error("bad escape"))?);
            self.pos += 2;
        }
        self.expect(b'"')?;
        Ok(out)
    }

    fn string_body(&mut self, tag: u8) -> Result<Vec<u8>, Error> {
        self.expect(b':')?;
        let len = self.length(b':')?;
        let bytes = if tag == b'S' { self.escaped(len)? } else { self.quoted(len)? };
        self.expect(b';')?;
        Ok(bytes)
    }

    fn key(&mut self) -> Result<Key, Error> {
        let tag = self.peek().ok_or_else(|| self.error("missing key"))?;
        self.pos += 1;
        match tag {
            b'i' => {
                self.expect(b':')?;
                Ok(Key::Int(self.int_until(b';')?))
            }
            b's' | b'S' => {
                let bytes = self.string_body(tag)?;
                Ok(match std::str::from_utf8(&bytes) {
                    Ok(text) => Key::from_text(text),
                    Err(_) => Key::Str(bytes),
                })
            }
            _ => Err(self.error("invalid key")),
        }
    }

    fn entries(&mut self, count: usize) -> Result<Vec<(Key, Value)>, Error> {
        self.expect(b'{')?;
        let mut entries: Vec<(Key, Value)> = Vec::with_capacity(count.min(1024));
        let mut seen = HashMap::with_capacity(count.min(1024));
        for _ in 0..count {
            let key = self.key()?;
            let value = self.value()?;
            match seen.get(&key) {
                Some(&index) => entries[index] = (key, value),
                None => {
                    seen.insert(key.clone(), entries.len());
                    entries.push((key, value));
                }
            }
        }
        self.expect(b'}')?;
        Ok(entries)
    }

    fn reference(&mut self) -> Result<Value, Error> {
        self.expect(b':')?;
        let at = self.pos;
        let index = self.length(b';')?;
        index
            .checked_sub(1)
            .and_then(|i| self.slots.get(i))
            .and_then(Clone::clone)
            .ok_or(Error { offset: at, reason: "unresolvable reference" })
    }

    fn value(&mut self) -> Result<Value, Error> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(self.error("nested too deeply"));
        }
        let tag = self.peek().ok_or_else(|| self.error("unexpected end"))?;
        self.pos += 1;
        let slot = (tag != b'R').then(|| {
            self.slots.push(None);
            self.slots.len() - 1
        });
        let value = self.tagged(tag)?;
        if let Some(slot) = slot {
            self.slots[slot] = Some(value.clone());
        }
        self.depth -= 1;
        Ok(value)
    }

    fn tagged(&mut self, tag: u8) -> Result<Value, Error> {
        match tag {
            b'N' => {
                self.expect(b';')?;
                Ok(Value::Null)
            }
            b'b' => {
                self.expect(b':')?;
                match self.until(b';')? {
                    b"0" => Ok(Value::Bool(false)),
                    b"1" => Ok(Value::Bool(true)),
                    _ => Err(self.error("invalid boolean")),
                }
            }
            b'i' => {
                self.expect(b':')?;
                Ok(Value::Int(self.int_until(b';')?))
            }
            b'd' => {
                self.expect(b':')?;
                let at = self.pos;
                let text = self.until(b';')?;
                parse_float(text).map(Value::Float).ok_or(Error { offset: at, reason: "invalid float" })
            }
            b's' | b'S' => Ok(Value::Str(self.string_body(tag)?)),
            b'a' => {
                self.expect(b':')?;
                let count = self.length(b':')?;
                Ok(Value::Array(self.entries(count)?))
            }
            b'O' => {
                self.expect(b':')?;
                let len = self.length(b':')?;
                let class = self.quoted(len)?;
                self.expect(b':')?;
                let count = self.length(b':')?;
                Ok(Value::Object { class, props: self.entries(count)? })
            }
            b'C' => {
                self.expect(b':')?;
                let len = self.length(b':')?;
                let class = self.quoted(len)?;
                self.expect(b':')?;
                let len = self.length(b':')?;
                self.expect(b'{')?;
                let end = self.pos.checked_add(len).filter(|end| *end <= self.input.len()).ok_or_else(|| self.error("data too long"))?;
                let data = self.input[self.pos..end].to_vec();
                self.pos = end;
                self.expect(b'}')?;
                Ok(Value::Custom { class, data })
            }
            b'E' => {
                self.expect(b':')?;
                let len = self.length(b':')?;
                let name = self.quoted(len)?;
                self.expect(b';')?;
                Ok(Value::Enum(name))
            }
            b'r' | b'R' => self.reference(),
            _ => Err(self.error("unknown type")),
        }
    }
}

fn parse_float(text: &[u8]) -> Option<f64> {
    match text {
        b"INF" => Some(f64::INFINITY),
        b"-INF" => Some(f64::NEG_INFINITY),
        b"NAN" => Some(f64::NAN),
        _ => {
            let text = std::str::from_utf8(text).ok()?;
            let valid = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'+' | b'e' | b'E'));
            if valid { text.parse().ok() } else { None }
        }
    }
}
