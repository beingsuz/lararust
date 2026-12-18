use std::fmt::Write as _;
use std::sync::Arc;

use super::args::{Args, given_name};
use super::json::StdClass;
use super::shortest_float;
use crate::class::{ClassDef, ancestry, bare, class, class_constant, declared_props, find_method, insert_class, is_a, put, raw_props};
use crate::bytes::{byte_len, from_bytes, to_bytes};
use crate::object::same_class;
use crate::{Array, Error, Key, ObjectRef, Result, Value};

const INCOMPLETE: &str = "__PHP_Incomplete_Class";
const INCOMPLETE_NAME: &str = "__PHP_Incomplete_Class_Name";
const DEFAULT_MAX_DEPTH: i64 = 4096;
const NOT_SERIALIZABLE: &[&str] = &["Closure", "Generator", "Fiber", "WeakMap", "WeakReference", "SplFileInfo"];

static SERIALIZABLE: ClassDef = ClassDef { is_interface: true, ..ClassDef::new("Serializable") };
static INCOMPLETE_CLASS: ClassDef = ClassDef { is_final: true, ..ClassDef::new(INCOMPLETE) };

pub(crate) fn register() {
    insert_class(&SERIALIZABLE);
    insert_class(&INCOMPLETE_CLASS);
}

fn warning(function: &str, message: impl std::fmt::Display) -> Error {
    Error::of("ErrorException", format!("{function}(): {message}"))
}

fn engine_warning(message: impl Into<String>) -> Error {
    Error::of("ErrorException", message)
}

fn is_anonymous(class_name: &str) -> bool {
    class(class_name).is_some_and(|def| def.name.starts_with("Anon_"))
}

fn not_serializable(class_name: &str) -> bool {
    class_name.starts_with("Reflection")
        || is_anonymous(class_name)
        || NOT_SERIALIZABLE.iter().any(|base| same_class(class_name, base) || is_a(class_name, base))
}

fn shown_class(class_name: &str) -> String {
    match class(class_name) {
        Some(def) if is_anonymous(class_name) => {
            let base = def.parent.or_else(|| def.interfaces.first().copied()).unwrap_or("class");
            format!("{}@anonymous", base.trim_start_matches('\\'))
        }
        _ => class_name.to_owned(),
    }
}

fn props_of(value: &Value) -> Array {
    raw_props(value).and_then(|p| p.as_array().cloned()).unwrap_or_default()
}

fn is_enum_case(value: &Value) -> bool {
    props_of(value).get_key(&Key::from_str("__enum_case")).is_some()
}

fn implements_serializable(class_name: &str) -> bool {
    is_a(class_name, "Serializable") && find_method(class_name, "serialize").is_some()
}

fn unmangled(name: &str) -> Option<(&str, &str)> {
    name.strip_prefix('\0')?.split_once('\0')
}

pub async fn serialize(args: &[Value]) -> Result<Value> {
    if args.len() != 1 {
        return Err(Error::of("ArgumentCountError", format!("serialize() expects exactly 1 argument, {} given", args.len())));
    }
    let mut writer = Writer::default();
    writer.run(args[0].clone()).await?;
    Ok(Value::Str(writer.out))
}

enum Task {
    Value(Value),
    Key(Key, bool),
    Close,
}

#[derive(Default)]
struct Writer {
    out: String,
    counter: i64,
    seen: Vec<(ObjectRef, i64)>,
}

impl Writer {
    async fn run(&mut self, root: Value) -> Result<()> {
        let mut tasks = vec![Task::Value(root)];
        while let Some(task) = tasks.pop() {
            match task {
                Task::Close => self.out.push('}'),
                Task::Key(key, as_property) => self.key(&key, as_property),
                Task::Value(value) => {
                    if let Some((items, as_properties)) = self.value(&value).await? {
                        tasks.push(Task::Close);
                        for (key, item) in items.iter().rev() {
                            tasks.push(Task::Value(item.clone()));
                            tasks.push(Task::Key(key.clone(), as_properties));
                        }
                    }
                }
            }
        }
        Ok(())
    }

    async fn value(&mut self, value: &Value) -> Result<Option<(Arc<Array>, bool)>> {
        self.counter += 1;
        match value {
            Value::Null => self.out.push_str("N;"),
            Value::Bool(b) => self.out.push_str(if *b { "b:1;" } else { "b:0;" }),
            Value::Int(i) => self.int(*i),
            Value::Float(f) => {
                let _ = write!(self.out, "d:{};", shortest_float(*f));
            }
            Value::Str(s) => self.string(s),
            Value::Array(items) => {
                let _ = write!(self.out, "a:{}:{{", items.len());
                return Ok(Some((items.clone(), false)));
            }
            Value::Object(object) => return self.object(value, object).await,
        }
        Ok(None)
    }

    fn int(&mut self, i: i64) {
        let _ = write!(self.out, "i:{i};");
    }

    fn string(&mut self, s: &str) {
        let _ = write!(self.out, "s:{}:\"{s}\";", byte_len(s));
    }

    fn key(&mut self, key: &Key, as_property: bool) {
        match key {
            Key::Int(i) if as_property => self.string(&i.to_string()),
            Key::Int(i) => self.int(*i),
            Key::Str(s) => self.string(s),
        }
    }

    fn header(&mut self, class_name: &str, count: usize) {
        let _ = write!(self.out, "O:{}:\"{class_name}\":{count}:{{", byte_len(class_name));
    }

    fn open(&mut self, class_name: &str, items: Array, as_properties: bool) -> Option<(Arc<Array>, bool)> {
        self.header(class_name, items.len());
        Some((Arc::new(items), as_properties))
    }

    async fn object(&mut self, value: &Value, object: &ObjectRef) -> Result<Option<(Arc<Array>, bool)>> {
        if let Some((_, slot)) = self.seen.iter().find(|(seen, _)| seen.ptr_eq(object)) {
            if *slot < 0 {
                self.out.push_str("N;");
            } else {
                let _ = write!(self.out, "r:{slot};");
            }
            return Ok(None);
        }
        let class_name = object.class().to_owned();
        if class_name == "__StreamResource" {
            self.out.push_str("i:0;");
            return Ok(None);
        }
        self.seen.push((object.clone(), self.counter));
        if not_serializable(&class_name) {
            return Err(Error::exception(format!("Serialization of '{}' is not allowed", shown_class(&class_name))));
        }
        if is_enum_case(value) {
            let case = value.prop("name").to_php_string();
            let _ = write!(self.out, "E:{}:\"{class_name}:{case}\";", byte_len(&class_name) + 1 + byte_len(&case));
            return Ok(None);
        }
        if class(&class_name).is_none() {
            let props = object.to_array().and_then(|p| p.as_array().cloned()).unwrap_or_default();
            return Ok(self.open(&class_name, props, true));
        }
        if find_method(&class_name, "__serialize").is_some() {
            let Value::Array(data) = value.call("__serialize", vec![]).await? else {
                return Err(Error::type_error(format!("{class_name}::__serialize() must return an array")));
            };
            return Ok(self.open(&class_name, (*data).clone(), false));
        }
        if implements_serializable(&class_name) {
            return self.custom(value, object, &class_name).await;
        }
        if same_class(&class_name, INCOMPLETE) {
            let props = props_of(value);
            let marker = Key::from_str(INCOMPLETE_NAME);
            let original = props.get_key(&marker).map(Value::to_php_string).unwrap_or_else(|| INCOMPLETE.to_owned());
            let rest = Array::from_pairs(props.iter().filter(|(k, _)| **k != marker).map(|(k, v)| (k.clone(), v.clone())));
            return Ok(self.open(&original, rest, true));
        }
        if find_method(&class_name, "__sleep").is_some() {
            let picked = sleep_props(value, &class_name).await?;
            return Ok(self.open(&class_name, mangle(&class_name, &picked), true));
        }
        let visible = declared_props(value).and_then(|p| p.as_array().cloned()).unwrap_or_default();
        Ok(self.open(&class_name, mangle(&class_name, &visible), true))
    }

    async fn custom(&mut self, value: &Value, object: &ObjectRef, class_name: &str) -> Result<Option<(Arc<Array>, bool)>> {
        match value.call("serialize", vec![]).await? {
            Value::Str(data) => {
                let _ = write!(self.out, "C:{}:\"{class_name}\":{}:{{{data}}}", byte_len(class_name), byte_len(&data));
                Ok(None)
            }
            Value::Null => {
                if let Some(entry) = self.seen.iter_mut().find(|(seen, _)| seen.ptr_eq(object)) {
                    entry.1 = -1;
                }
                self.out.push_str("N;");
                Ok(None)
            }
            _ => Err(Error::exception(format!("{class_name}::serialize() must return a string or NULL"))),
        }
    }
}

fn mangle(class_name: &str, props: &Array) -> Array {
    let mut out = Array::new();
    for (key, value) in props.iter() {
        let key = match key {
            Key::Str(name) if !name.starts_with('\0') => Key::Str(crate::class::mangled_property(class_name, name).into()),
            other => other.clone(),
        };
        out.insert_key(key, value.clone());
    }
    out
}

async fn sleep_props(value: &Value, class_name: &str) -> Result<Array> {
    let not_names = || {
        warning("serialize", format!("{class_name}::__sleep() should return an array only containing the names of instance-variables to serialize"))
    };
    let Value::Array(names) = value.call("__sleep", vec![]).await? else { return Err(not_names()) };
    let props = props_of(value);
    let mut picked = Array::new();
    for name in names.values() {
        let Value::Str(name) = name else { return Err(not_names()) };
        let plain = unmangled(name).map_or(name.as_str(), |(_, prop)| prop);
        let Some(found) = props.get_key(&Key::from_str(name)).or_else(|| props.get_key(&Key::from_str(plain))) else {
            return Err(warning("serialize", format!("\"{name}\" returned as member variable from __sleep() but does not exist")));
        };
        let key = Key::Str(name.clone());
        if picked.get_key(&key).is_some() {
            return Err(warning("serialize", format!("\"{name}\" is returned from __sleep() multiple times")));
        }
        picked.insert_key(key, found.clone());
    }
    Ok(picked)
}

enum Target {
    Std,
    Incomplete(String),
    Class(&'static ClassDef),
}

impl Target {
    fn name(&self) -> &str {
        match self {
            Target::Std => "stdClass",
            Target::Incomplete(_) => INCOMPLETE,
            Target::Class(def) => def.name,
        }
    }
}

enum Delayed {
    Wakeup(Value),
    Unserialize(Value, Value),
}

struct Options {
    allowed: Option<Vec<String>>,
    max_depth: i64,
}

fn options(given: Option<&Value>) -> Result<Options> {
    let mut parsed = Options { allowed: None, max_depth: DEFAULT_MAX_DEPTH };
    let Some(given) = given.and_then(Value::as_array) else { return Ok(parsed) };
    match given.get_key(&Key::from_str("allowed_classes")) {
        None | Some(Value::Bool(true)) => {}
        Some(Value::Bool(false)) => parsed.allowed = Some(Vec::new()),
        Some(Value::Array(list)) => {
            let mut names = Vec::new();
            for entry in list.values() {
                let Value::Str(name) = entry else {
                    return Err(Error::type_error(format!(
                        "unserialize(): Option \"allowed_classes\" must be an array of class names, {} given",
                        given_name(entry)
                    )));
                };
                names.push(name.to_ascii_lowercase());
            }
            parsed.allowed = Some(names);
        }
        Some(other) => {
            return Err(Error::type_error(format!(
                "unserialize(): Option \"allowed_classes\" must be of type array|bool, {} given",
                given_name(other)
            )));
        }
    }
    if let Some(depth) = given.get_key(&Key::from_str("max_depth")) {
        let Value::Int(depth) = depth else {
            return Err(Error::type_error(format!("unserialize(): Option \"max_depth\" must be of type int, {} given", given_name(depth))));
        };
        if *depth < 0 {
            return Err(Error::of("ValueError", "unserialize(): Option \"max_depth\" must be greater than or equal to 0"));
        }
        parsed.max_depth = *depth;
    }
    Ok(parsed)
}

pub async fn unserialize(args: &[Value]) -> Result<Value> {
    let data = Args::new("unserialize", args).string(0, "data")?;
    let given = match args.get(1) {
        None => None,
        Some(options @ Value::Array(_)) => Some(options),
        Some(other) => {
            return Err(Error::type_error(format!(
                "unserialize(): Argument #2 ($options) must be of type array, {} given",
                given_name(other)
            )));
        }
    };
    if data.is_empty() {
        return Ok(Value::Bool(false));
    }
    let options = options(given)?;
    let raw = to_bytes(&data);
    let mut reader = Reader { bytes: &raw, pos: 0, slots: Vec::new(), options, depth: 0, delayed: Vec::new() };
    let total = raw.len();
    let Some(value) = reader.run().await? else {
        return Err(warning("unserialize", format!("Error at offset {} of {total} bytes", reader.pos)));
    };
    if reader.pos < total {
        return Err(warning("unserialize", format!("Extra data starting at offset {} of {total} bytes", reader.pos)));
    }
    for call in std::mem::take(&mut reader.delayed) {
        match call {
            Delayed::Wakeup(object) => object.call("__wakeup", vec![]).await?,
            Delayed::Unserialize(object, data) => object.call("__unserialize", vec![data]).await?,
        };
    }
    Ok(value)
}

fn text(bytes: &[u8]) -> String {
    from_bytes(bytes)
}

fn valid_class_name(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'\\' || b >= 0x80)
}

enum Nest {
    Array { items: Array, slot: usize },
    Properties { object: Value, target: Target, wakeup: bool },
    Magic { object: Value, data: Array },
}

struct Frame {
    nest: Nest,
    remaining: i64,
    key: Option<Key>,
}

enum Step {
    Done(Value),
    Open(Frame),
    Fail,
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
    slots: Vec<Value>,
    options: Options,
    depth: i64,
    delayed: Vec<Delayed>,
}

type Parsed = Result<Option<Value>>;

impl Reader<'_> {
    async fn run(&mut self) -> Parsed {
        let mut frames: Vec<Frame> = Vec::new();
        loop {
            let mut produced = match self.start().await? {
                Step::Fail => return Ok(None),
                Step::Done(value) => Some(value),
                Step::Open(frame) => {
                    frames.push(frame);
                    None
                }
            };
            loop {
                let Some(top) = frames.last_mut() else { return Ok(produced) };
                if let Some(value) = produced.take() {
                    let key = top.key.take().unwrap_or(Key::Int(0));
                    top.remaining -= 1;
                    match &mut top.nest {
                        Nest::Array { items, .. } => items.insert_key(key, value),
                        Nest::Magic { data, .. } => data.insert_key(key, value),
                        Nest::Properties { object, .. } => assign(object, &key.to_string(), value)?,
                    }
                }
                if top.remaining > 0 {
                    let Some(key) = self.key(&top.nest)? else { return Ok(None) };
                    top.key = Some(key);
                    break;
                }
                let Some(frame) = frames.pop() else { return Ok(None) };
                self.depth -= 1;
                let value = match frame.nest {
                    Nest::Array { items, slot } => {
                        let value = Value::from(items);
                        self.slots[slot] = value.clone();
                        value
                    }
                    Nest::Magic { object, data } => {
                        self.delayed.push(Delayed::Unserialize(object.clone(), Value::from(data)));
                        object
                    }
                    Nest::Properties { object, wakeup, .. } => {
                        if wakeup {
                            self.delayed.push(Delayed::Wakeup(object.clone()));
                        }
                        object
                    }
                };
                if !self.finish() {
                    return Ok(None);
                }
                produced = Some(value);
            }
        }
    }

    fn key(&mut self, nest: &Nest) -> Result<Option<Key>> {
        let start = self.pos;
        let parsed = match self.byte(start) {
            Some(b'a') => {
                if let Some(cursor) = self.sized_prefix(start, b'{') {
                    self.iv(start + 2)?;
                    self.pos = cursor;
                }
                None
            }
            Some(b'r' | b'R') => {
                self.back_reference(start, false, true);
                None
            }
            Some(_) => self.scalar(start)?,
            None => None,
        };
        Ok(match (parsed, nest) {
            (Some(Value::Int(i)), Nest::Properties { object, target, .. }) => Some(Key::Str(property_name(object, target, i.to_string())?)),
            (Some(Value::Str(s)), Nest::Properties { object, target, .. }) => Some(Key::Str(property_name(object, target, s)?)),
            (Some(Value::Int(i)), _) => Some(Key::Int(i)),
            (Some(Value::Str(s)), _) => Some(Key::from_str(&s)),
            _ => None,
        })
    }

    fn byte(&self, at: usize) -> Option<u8> {
        self.bytes.get(at).copied()
    }

    fn digits(&self, from: usize) -> usize {
        self.bytes.get(from..).map_or(0, |rest| rest.iter().take_while(|b| b.is_ascii_digit()).count())
    }

    fn uiv(&self, from: usize) -> u64 {
        let count = self.digits(from);
        self.bytes[from..from + count].iter().fold(0u64, |acc, b| acc.wrapping_mul(10).wrapping_add(u64::from(b - b'0')))
    }

    fn iv(&self, mut at: usize) -> Result<(i64, usize)> {
        let negative = self.byte(at) == Some(b'-');
        if negative || self.byte(at) == Some(b'+') {
            at += 1;
        }
        while self.byte(at) == Some(b'0') {
            at += 1;
        }
        let start = at;
        let mut result: u64 = 0;
        while let Some(b) = self.byte(at).filter(u8::is_ascii_digit) {
            result = result.wrapping_mul(10).wrapping_add(u64::from(b - b'0'));
            at += 1;
        }
        if at - start > 19 || result > i64::MAX as u64 + u64::from(negative) {
            return Err(warning("unserialize", "Numerical result out of range"));
        }
        let value = if negative { (result as i64).wrapping_neg() } else { result as i64 };
        Ok((value, at))
    }

    fn sized_prefix(&self, start: usize, close: u8) -> Option<usize> {
        if self.byte(start + 1) != Some(b':') {
            return None;
        }
        let count = self.digits(start + 2);
        let after = start + 2 + count;
        (count > 0 && self.byte(after) == Some(b':') && self.byte(after + 1) == Some(close)).then_some(after + 2)
    }

    fn fake_count(&self, elements: i64, from: usize) -> bool {
        elements > ((self.bytes.len() - from.min(self.bytes.len())) / 2) as i64
    }

    fn reserve(&mut self) -> usize {
        self.slots.push(Value::Null);
        self.slots.len() - 1
    }

    async fn start(&mut self) -> Result<Step> {
        let start = self.pos;
        let Some(tag) = self.byte(start) else { return Ok(Step::Fail) };
        if tag == b'R' {
            return Ok(self.back_reference(start, true, false).map_or(Step::Fail, Step::Done));
        }
        let slot = self.reserve();
        let step = match tag {
            b'r' => self.back_reference(start, true, true).map_or(Step::Fail, Step::Done),
            b'a' => self.array(start, slot)?,
            b'O' | b'C' => self.object(start, slot).await?,
            b'E' => self.enum_case(start).await?.map_or(Step::Fail, Step::Done),
            _ => self.scalar(start)?.map_or(Step::Fail, Step::Done),
        };
        if let Step::Done(value) = &step {
            self.slots[slot] = value.clone();
        }
        Ok(step)
    }

    fn scalar(&mut self, start: usize) -> Parsed {
        let Some(tag) = self.byte(start) else { return Ok(None) };
        match tag {
            b'N' if self.byte(start + 1) == Some(b';') => {
                self.pos = start + 2;
                Ok(Some(Value::Null))
            }
            b'b' if self.byte(start + 1) == Some(b':') && matches!(self.byte(start + 2), Some(b'0' | b'1')) && self.byte(start + 3) == Some(b';') => {
                self.pos = start + 4;
                Ok(Some(Value::Bool(self.byte(start + 2) == Some(b'1'))))
            }
            b'i' => self.int(start),
            b'd' => Ok(self.float(start)),
            b's' => Ok(self.plain_string(start)),
            b'S' => Ok(self.escaped_string(start)),
            b'}' => Err(warning("unserialize", "Unexpected end of serialized data")),
            _ => Ok(None),
        }
    }

    fn int(&mut self, start: usize) -> Parsed {
        if self.byte(start + 1) != Some(b':') {
            return Ok(None);
        }
        let signed = usize::from(matches!(self.byte(start + 2), Some(b'+' | b'-')));
        let count = self.digits(start + 2 + signed);
        let end = start + 2 + signed + count;
        if count == 0 || self.byte(end) != Some(b';') {
            return Ok(None);
        }
        let (value, _) = self.iv(start + 2)?;
        self.pos = end + 1;
        Ok(Some(Value::Int(value)))
    }

    fn float(&mut self, start: usize) -> Option<Value> {
        if self.byte(start + 1) != Some(b':') {
            return None;
        }
        let body = start + 2;
        for (literal, value) in [("NAN;", f64::NAN), ("INF;", f64::INFINITY), ("-INF;", f64::NEG_INFINITY)] {
            if self.bytes[body..].starts_with(literal.as_bytes()) {
                self.pos = body + literal.len();
                return Some(Value::Float(value));
            }
        }
        let mut at = body;
        let negative = self.byte(at) == Some(b'-');
        if matches!(self.byte(at), Some(b'+' | b'-')) {
            at += 1;
        }
        let whole = self.digits(at);
        let whole_text = text(&self.bytes[at..at + whole]);
        at += whole;
        let mut fraction_text = String::new();
        let mut dotted = false;
        if self.byte(at) == Some(b'.') {
            let fraction = self.digits(at + 1);
            if whole > 0 || fraction > 0 {
                dotted = true;
                fraction_text = text(&self.bytes[at + 1..at + 1 + fraction]);
                at += 1 + fraction;
            }
        }
        if whole == 0 && !dotted {
            return None;
        }
        let mut exponent_text = String::from("0");
        if matches!(self.byte(at), Some(b'e' | b'E')) {
            let mut exp_at = at + 1;
            if matches!(self.byte(exp_at), Some(b'+' | b'-')) {
                exp_at += 1;
            }
            let exp_digits = self.digits(exp_at);
            if exp_digits > 0 {
                exponent_text = text(&self.bytes[at + 1..exp_at + exp_digits]);
                at = exp_at + exp_digits;
            }
        }
        if self.byte(at) != Some(b';') {
            return None;
        }
        self.pos = at + 1;
        let whole_text = if whole_text.is_empty() { "0".to_owned() } else { whole_text };
        let fraction_text = if fraction_text.is_empty() { "0".to_owned() } else { fraction_text };
        let sign = if negative { "-" } else { "" };
        let number: f64 = format!("{sign}{whole_text}.{fraction_text}e{exponent_text}").parse().unwrap_or(0.0);
        Some(Value::Float(number))
    }

    fn string_tail(&mut self, cursor: usize, terminator: u8) -> Option<()> {
        if self.byte(cursor) != Some(b'"') {
            self.pos = cursor;
            return None;
        }
        if self.byte(cursor + 1) != Some(terminator) {
            self.pos = cursor + 1;
            return None;
        }
        Some(())
    }

    fn sized_name(&mut self, start: usize, terminator: u8, allow_empty: bool) -> Option<(usize, usize)> {
        let cursor = self.sized_prefix(start, b'"')?;
        let len = self.uiv(start + 2);
        if ((self.bytes.len() - cursor) as u64) < len || (len == 0 && !allow_empty) {
            self.pos = start + 2;
            return None;
        }
        let end = cursor + len as usize;
        self.string_tail(end, terminator)?;
        Some((cursor, end))
    }

    fn plain_string(&mut self, start: usize) -> Option<Value> {
        let (cursor, end) = self.sized_name(start, b';', true)?;
        self.pos = end + 2;
        Some(Value::Str(text(&self.bytes[cursor..end])))
    }

    fn escaped_string(&mut self, start: usize) -> Option<Value> {
        let mut cursor = self.sized_prefix(start, b'"')?;
        let len = self.uiv(start + 2);
        if ((self.bytes.len() - cursor) as u64) < len {
            self.pos = start + 2;
            return None;
        }
        let mut out = Vec::with_capacity(len as usize);
        for _ in 0..len {
            let byte = self.byte(cursor)?;
            if byte == b'\\' {
                let high = (self.byte(cursor + 1)? as char).to_digit(16)?;
                let low = (self.byte(cursor + 2)? as char).to_digit(16)?;
                out.push((high * 16 + low) as u8);
                cursor += 3;
            } else {
                out.push(byte);
                cursor += 1;
            }
        }
        self.string_tail(cursor, b';')?;
        self.pos = cursor + 2;
        Some(Value::Str(text(&out)))
    }

    fn back_reference(&mut self, start: usize, tracked: bool, object_only: bool) -> Option<Value> {
        if self.byte(start + 1) != Some(b':') {
            return None;
        }
        let count = self.digits(start + 2);
        let end = start + 2 + count;
        if count == 0 || self.byte(end) != Some(b';') {
            return None;
        }
        self.pos = end + 1;
        if !tracked {
            return None;
        }
        let id = self.uiv(start + 2);
        let target = usize::try_from(id).ok().filter(|id| *id > 0).and_then(|id| self.slots.get(id - 1))?;
        if object_only && !matches!(target, Value::Object(_)) {
            return None;
        }
        Some(target.clone())
    }

    fn enter(&mut self) -> Result<()> {
        if self.options.max_depth > 0 && self.depth >= self.options.max_depth {
            return Err(warning(
                "unserialize",
                format!(
                    "Maximum depth of {} exceeded. The depth limit can be changed using the max_depth unserialize() option or the unserialize_max_depth ini setting",
                    self.options.max_depth
                ),
            ));
        }
        self.depth += 1;
        Ok(())
    }

    fn finish(&mut self) -> bool {
        if self.byte(self.pos) != Some(b'}') {
            return false;
        }
        self.pos += 1;
        true
    }

    fn open(&mut self, nest: Nest, remaining: i64) -> Result<Step> {
        self.enter()?;
        Ok(Step::Open(Frame { nest, remaining, key: None }))
    }

    fn array(&mut self, start: usize, slot: usize) -> Result<Step> {
        let Some(cursor) = self.sized_prefix(start, b'{') else { return Ok(Step::Fail) };
        let (elements, _) = self.iv(start + 2)?;
        self.pos = cursor;
        if elements < 0 || self.fake_count(elements, cursor) {
            return Ok(Step::Fail);
        }
        if elements > 0 {
            return self.open(Nest::Array { items: Array::new(), slot }, elements);
        }
        Ok(if self.finish() { Step::Done(Value::from(Array::new())) } else { Step::Fail })
    }

    fn allowed(&self, name: &str) -> bool {
        self.options.allowed.as_ref().is_none_or(|list| list.iter().any(|allowed| *allowed == name.to_ascii_lowercase()))
    }

    fn target(&self, name: &str) -> Option<Target> {
        if !self.allowed(name) {
            return Some(Target::Incomplete(name.to_owned()));
        }
        if name.eq_ignore_ascii_case("stdClass") {
            return Some(Target::Std);
        }
        if let Some(def) = class(name) {
            return Some(Target::Class(def));
        }
        valid_class_name(name).then(|| Target::Incomplete(name.to_owned()))
    }

    async fn create(&mut self, target: &Target, slot: usize) -> Result<Value> {
        let object = match target {
            Target::Std => StdClass::new().into_value(),
            Target::Incomplete(name) => {
                let object = bare(&INCOMPLETE_CLASS).await?;
                put(&object, INCOMPLETE_NAME, Value::Str(name.clone()));
                object
            }
            Target::Class(def) => {
                if def.is_interface {
                    return Err(Error::of("Error", format!("Cannot instantiate interface {}", def.name)));
                }
                if is_a(def.name, "UnitEnum") {
                    return Err(Error::of("Error", format!("Cannot instantiate enum {}", def.name)));
                }
                if def.is_abstract {
                    return Err(Error::of("Error", format!("Cannot instantiate abstract class {}", def.name)));
                }
                bare(def).await?
            }
        };
        self.slots[slot] = object.clone();
        Ok(object)
    }

    async fn object(&mut self, start: usize, slot: usize) -> Result<Step> {
        let custom = self.byte(start) == Some(b'C');
        let Some((cursor, name_end)) = self.sized_name(start, b':', false) else { return Ok(Step::Fail) };
        if matches!(self.bytes[cursor], 0 | b'\\') {
            return Ok(Step::Fail);
        }
        let name = text(&self.bytes[cursor..name_end]);
        let Some(target) = self.target(&name) else { return Ok(Step::Fail) };
        self.pos = name_end;
        if let Target::Class(def) = &target
            && not_serializable(def.name)
        {
            return Err(Error::exception(format!("Unserialization of '{}' is not allowed", def.name)));
        }
        if custom {
            return self.custom_object(&target, slot).await;
        }
        if self.pos + 2 >= self.bytes.len() {
            return Err(engine_warning("Bad unserialize data"));
        }
        let (elements, after) = self.iv(self.pos + 2)?;
        self.pos = after;
        if elements < 0 || self.fake_count(elements, name_end) || self.byte(after) != Some(b':') {
            return Ok(Step::Fail);
        }
        if self.byte(after + 1) != Some(b'{') {
            self.pos = after + 1;
            return Ok(Step::Fail);
        }
        self.pos = after + 2;
        let has_unserialize = matches!(&target, Target::Class(def) if find_method(def.name, "__unserialize").is_some());
        if let Target::Class(def) = &target
            && implements_serializable(def.name)
            && !has_unserialize
        {
            return Err(engine_warning(format!("Erroneous data format for unserializing '{}'", def.name)));
        }
        let object = self.create(&target, slot).await?;
        if has_unserialize {
            return self.open(Nest::Magic { object, data: Array::new() }, elements);
        }
        let wakeup = matches!(&target, Target::Class(def) if find_method(def.name, "__wakeup").is_some());
        self.open(Nest::Properties { object, target, wakeup }, elements)
    }

    async fn custom_object(&mut self, target: &Target, slot: usize) -> Result<Step> {
        let (length, after) = self.iv(self.pos + 2)?;
        self.pos = after;
        if self.bytes.len() - after < 2 || self.byte(after) != Some(b':') {
            return Ok(Step::Fail);
        }
        if self.byte(after + 1) != Some(b'{') {
            self.pos = after + 1;
            return Ok(Step::Fail);
        }
        self.pos = after + 2;
        let remaining = (self.bytes.len() - self.pos) as i64;
        if length < 0 || remaining <= length {
            return Err(engine_warning(format!("Insufficient data for unserializing - {length} required, {remaining} present")));
        }
        let end = self.pos + length as usize;
        if self.byte(end) != Some(b'}') {
            self.pos = end;
            return Ok(Step::Fail);
        }
        let Target::Class(def) = target else {
            return Err(engine_warning(format!("Class {} has no unserializer", target.name())));
        };
        if !implements_serializable(def.name) {
            return Err(engine_warning(format!("Class {} has no unserializer", def.name)));
        }
        let payload = text(&self.bytes[self.pos..end]);
        let object = self.create(target, slot).await?;
        object.call("unserialize", vec![Value::Str(payload)]).await?;
        self.pos = end + 1;
        Ok(Step::Done(object))
    }

    async fn enum_case(&mut self, start: usize) -> Parsed {
        let Some((cursor, end)) = self.sized_name(start, b';', false) else { return Ok(None) };
        let full = text(&self.bytes[cursor..end]);
        let Some((enum_name, case_name)) = full.split_once(':') else {
            return Err(warning("unserialize", format!("Invalid enum name '{full}' (missing colon)")));
        };
        if !valid_class_name(enum_name) {
            return Ok(None);
        }
        let Some(def) = class(enum_name) else {
            return Err(warning("unserialize", format!("Class '{enum_name}' not found")));
        };
        if !is_a(def.name, "UnitEnum") {
            return Err(warning("unserialize", format!("Class '{enum_name}' is not an enum")));
        }
        self.pos = end + 2;
        let Some(case) = class_constant(def.name, case_name).await? else {
            return Err(warning("unserialize", format!("Undefined constant {enum_name}::{case_name}")));
        };
        if !is_enum_case(&case) || case.prop("name").to_php_string() != case_name {
            return Err(warning("unserialize", format!("{enum_name}::{case_name} is not an enum case")));
        }
        Ok(Some(case))
    }
}

fn assign(object: &Value, name: &str, value: Value) -> Result<()> {
    match object {
        Value::Object(o) if o.0.as_instance().is_some() => {
            put(object, name, value);
            Ok(())
        }
        Value::Object(o) => o.set(name, value),
        _ => Ok(()),
    }
}

fn property_name(object: &Value, target: &Target, key: String) -> Result<String> {
    let Target::Class(def) = target else { return Ok(key) };
    if !key.starts_with('\0') {
        return Ok(key);
    }
    let existing = props_of(object);
    let lineage = ancestry(def.name);
    let has_declared = !existing.is_empty() || lineage.iter().any(|d| !d.property_names.is_empty());
    if !has_declared || existing.get_key(&Key::from_str(&key)).is_some() {
        return Ok(key);
    }
    if key.len() < 3 || key.as_bytes()[1] == 0 {
        return Err(engine_warning("Illegal member variable name"));
    }
    let Some(split) = key[1..key.len() - 1].find('\0') else {
        return Err(engine_warning("Corrupt member variable name"));
    };
    let (owner, prop) = (&key[1..1 + split], &key[2 + split..]);
    let owner_matches = owner == "*" || lineage.iter().any(|d| same_class(d.name, owner));
    let declared = existing.get_key(&Key::from_str(prop)).is_some() || lineage.iter().any(|d| d.property_names.contains(&prop));
    Ok(if owner_matches && declared { prop.to_owned() } else { key })
}
