use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use fancy_regex::{Captures, Regex};

use super::args::{Args, given_name, validate_callback};
use super::array::array_value;
use super::regex_translate::{split_delimiters, translate};
use crate::{Array, Error, Key, Result, Value, invoke};

const OFFSET_CAPTURE: i64 = 256;
const UNMATCHED_AS_NULL: i64 = 512;
const SET_ORDER: i64 = 2;
const SPLIT_NO_EMPTY: i64 = 1;
const SPLIT_DELIM_CAPTURE: i64 = 2;
const SPLIT_OFFSET_CAPTURE: i64 = 4;

pub struct Compiled {
    regex: Regex,
    names: Vec<Option<String>>,
    utf8: bool,
}

fn build(pattern: &str) -> Option<Arc<Compiled>> {
    let parsed = split_delimiters(pattern)?;
    let regex = Regex::new(&translate(&parsed)).ok()?;
    let names: Vec<Option<String>> = regex.capture_names().map(|n| n.map(str::to_owned)).collect();
    let named: Vec<&String> = names.iter().flatten().collect();
    let duplicated = named.iter().enumerate().any(|(i, n)| named[..i].contains(n));
    if duplicated && !parsed.flags.contains('J') {
        return None;
    }
    Some(Arc::new(Compiled { regex, names, utf8: parsed.flags.contains('u') }))
}

thread_local! {
    static LAST_ERROR: std::cell::Cell<i64> = const { std::cell::Cell::new(0) };
}

pub(super) fn last_error() -> i64 {
    LAST_ERROR.with(std::cell::Cell::get)
}

pub(super) fn compile(pattern: &str) -> Option<Arc<Compiled>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Option<Arc<Compiled>>>>> = OnceLock::new();
    let mut cache = CACHE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    let compiled = cache.entry(pattern.to_owned()).or_insert_with(|| build(pattern)).clone();
    LAST_ERROR.with(|e| e.set(i64::from(compiled.is_none())));
    compiled
}

pub(super) fn bad_utf8(compiled: &Compiled, subject: &str) -> bool {
    let bad = compiled.utf8 && !crate::bytes::is_utf8(subject) && std::str::from_utf8(&crate::bytes::to_bytes(subject)).is_err();
    if bad {
        LAST_ERROR.with(|e| e.set(4));
    }
    bad
}

pub(super) fn matches_pattern(compiled: &Compiled, subject: &str) -> bool {
    matches!(compiled.regex.is_match(subject), Ok(true))
}

#[derive(Clone, Copy)]
struct Shape {
    offset_capture: bool,
    unmatched_as_null: bool,
}

impl Shape {
    fn from_flags(flags: i64) -> Self {
        Shape { offset_capture: flags & OFFSET_CAPTURE != 0, unmatched_as_null: flags & UNMATCHED_AS_NULL != 0 }
    }

    fn group_value(&self, caps: &Captures<'_, str>, group: usize) -> Value {
        let (text, offset) = match caps.get(group) {
            Some(m) => (Value::Str(m.as_str().to_owned()), m.start() as i64),
            None if self.unmatched_as_null => (Value::Null, -1),
            None => (Value::Str(String::new()), -1),
        };
        if self.offset_capture { Value::from(vec![text, Value::Int(offset)]) } else { text }
    }
}

fn match_array(compiled: &Compiled, caps: &Captures<'_, str>, shape: Shape) -> Array {
    let last = if shape.unmatched_as_null {
        compiled.names.len() - 1
    } else {
        (0..compiled.names.len()).rev().find(|i| caps.get(*i).is_some()).unwrap_or(0)
    };
    let mut out = Array::new();
    for group in 0..=last {
        let value = shape.group_value(caps, group);
        if let Some(name) = &compiled.names[group] {
            out.insert_key(Key::from_str(name), value.clone());
        }
        out.insert_key(Key::Int(group as i64), value);
    }
    out
}

fn char_width_at(text: &str, at: usize) -> usize {
    text[at..].chars().next().map_or(1, char::len_utf8)
}

pub(super) fn find_all<'t>(compiled: &Compiled, text: &'t str, start: usize, limit: Option<usize>) -> Vec<Captures<'t, str>> {
    let mut found = Vec::new();
    let mut position = start;
    while position <= text.len() && limit.is_none_or(|l| found.len() < l) {
        let Ok(Some(caps)) = compiled.regex.captures_from_pos(text, position) else { break };
        let whole = caps.get(0).map(|m| (m.start(), m.end())).unwrap_or((position, position));
        position = if whole.1 == whole.0 {
            if whole.1 >= text.len() {
                text.len() + 1
            } else {
                whole.1 + char_width_at(text, whole.1)
            }
        } else {
            whole.1
        };
        found.push(caps);
    }
    found
}

fn resolve_start(text: &str, offset: i64) -> Option<usize> {
    let start = if offset < 0 { (text.len() as i64 + offset).max(0) } else { offset };
    (start as usize <= text.len() && text.is_char_boundary(start as usize)).then_some(start as usize)
}

fn invalid_pattern() -> Value {
    Value::Bool(false)
}

fn bad_offset(matches: Option<&mut Value>) -> Value {
    if let Some(target) = matches {
        *target = array_value(Array::new());
    }
    invalid_pattern()
}

pub fn preg_match(args: &[Value], matches: Option<&mut Value>) -> Result<Value> {
    let a = Args::checked("preg_match", args)?;
    let (pattern, subject) = (a.string(0, "pattern")?, a.string(1, "subject")?);
    let flags = a.int_or(2, "flags", 0)?;
    let Some(compiled) = compile(&pattern) else { return Ok(invalid_pattern()) };
    if bad_utf8(&compiled, &subject) {
        return Ok(bad_offset(matches));
    }
    let Some(start) = resolve_start(&subject, a.int_or(3, "offset", 0)?) else {
        return Ok(bad_offset(matches));
    };
    let found = find_all(&compiled, &subject, start, Some(1));
    if let Some(target) = matches {
        *target = array_value(found.first().map_or_else(Array::new, |c| match_array(&compiled, c, Shape::from_flags(flags))));
    }
    Ok(Value::Int(found.len() as i64))
}

fn set_order(compiled: &Compiled, found: &[Captures<'_, str>], shape: Shape) -> Array {
    Array::from_values(found.iter().map(|c| array_value(match_array(compiled, c, shape))))
}

fn pattern_order(compiled: &Compiled, found: &[Captures<'_, str>], shape: Shape) -> Array {
    let mut out = Array::new();
    for group in 0..compiled.names.len() {
        let column = Value::from(found.iter().map(|c| shape.group_value(c, group)).collect::<Vec<_>>());
        if let Some(name) = &compiled.names[group] {
            out.insert_key(Key::from_str(name), column.clone());
        }
        out.insert_key(Key::Int(group as i64), column);
    }
    out
}

pub fn preg_match_all(args: &[Value], matches: Option<&mut Value>) -> Result<Value> {
    let a = Args::checked("preg_match_all", args)?;
    let (pattern, subject) = (a.string(0, "pattern")?, a.string(1, "subject")?);
    let flags = a.int_or(2, "flags", 0)?;
    let Some(compiled) = compile(&pattern) else { return Ok(invalid_pattern()) };
    if bad_utf8(&compiled, &subject) {
        return Ok(bad_offset(matches));
    }
    let Some(start) = resolve_start(&subject, a.int_or(3, "offset", 0)?) else {
        return Ok(bad_offset(matches));
    };
    let found = find_all(&compiled, &subject, start, None);
    if let Some(target) = matches {
        let shape = Shape::from_flags(flags);
        *target = array_value(if flags & SET_ORDER != 0 {
            set_order(&compiled, &found, shape)
        } else {
            pattern_order(&compiled, &found, shape)
        });
    }
    Ok(Value::Int(found.len() as i64))
}

fn expand_replacement(template: &str, caps: &Captures<'_, str>, out: &mut String) {
    let bytes = template.as_bytes();
    let group_text = |n: usize| caps.get(n).map_or("", |m| m.as_str());
    let (mut i, mut previous_backslash) = (0, false);
    while i < bytes.len() {
        let c = bytes[i];
        if (c == b'\\' || c == b'$') && previous_backslash {
            out.pop();
            out.push(c as char);
            previous_backslash = false;
            i += 1;
            continue;
        }
        if let Some((n, used)) = backreference(&template[i..]) {
            out.push_str(group_text(n));
            i += used;
            previous_backslash = false;
            continue;
        }
        let width = char_width_at(template, i);
        out.push_str(&template[i..i + width]);
        previous_backslash = c == b'\\';
        i += width;
    }
}

fn backreference(rest: &str) -> Option<(usize, usize)> {
    let bytes = rest.as_bytes();
    let lead = *bytes.first()?;
    if lead != b'\\' && lead != b'$' {
        return None;
    }
    if lead == b'$' && bytes.get(1) == Some(&b'{') {
        return braced_group(&rest[2..]).map(|(n, used)| (n, 2 + used));
    }
    bytes.get(1).filter(|d| d.is_ascii_digit())?;
    let two = bytes.get(2).is_some_and(u8::is_ascii_digit);
    let width = if two { 2 } else { 1 };
    rest[1..1 + width].parse().ok().map(|n| (n, 1 + width))
}

fn braced_group(rest: &str) -> Option<(usize, usize)> {
    let close = rest.find('}')?;
    let digits = &rest[..close];
    let valid = !digits.is_empty() && digits.len() <= 2 && digits.bytes().all(|b| b.is_ascii_digit());
    valid.then(|| (digits.parse().unwrap_or(0), close + 1))
}

fn splice_matches(
    subject: &str,
    found: &[Captures<'_, str>],
    mut replacement_for: impl FnMut(&Captures<'_, str>) -> Result<String>,
) -> Result<String> {
    let mut out = String::with_capacity(subject.len());
    let mut last = 0;
    for caps in found {
        let Some(whole) = caps.get(0) else { continue };
        out.push_str(&subject[last..whole.start()]);
        out.push_str(&replacement_for(caps)?);
        last = whole.end();
    }
    out.push_str(&subject[last..]);
    Ok(out)
}

pub(super) fn replace_text(compiled: &Compiled, subject: &str, template: &str, limit: Option<usize>) -> Result<String> {
    let found = find_all(compiled, subject, 0, limit);
    splice_matches(subject, &found, |caps| {
        let mut piece = String::new();
        expand_replacement(template, caps, &mut piece);
        Ok(piece)
    })
}

pub(super) fn limit_of(a: &Args, i: usize) -> Result<Option<usize>> {
    Ok(usize::try_from(a.int_or(i, "limit", -1)?).ok())
}

fn strings_of(value: &Value) -> Vec<String> {
    value.to_array().values().map(Value::to_php_string).collect()
}

pub(super) fn pattern_templates(func: &str, a: &Args) -> Result<Vec<(String, Option<String>)>> {
    let patterns = a.value(0);
    let replacement = a.value(1);
    match (&patterns, &replacement) {
        (Value::Array(list), Value::Array(templates)) => {
            let templates: Vec<String> = templates.values().map(Value::to_php_string).collect();
            Ok(list
                .values()
                .enumerate()
                .map(|(i, p)| (p.to_php_string(), Some(templates.get(i).cloned().unwrap_or_default())))
                .collect())
        }
        (Value::Array(list), other) => {
            let text = other.to_php_string();
            Ok(list.values().map(|p| (p.to_php_string(), Some(text.clone()))).collect())
        }
        (single, Value::Array(_)) => Err(Error::type_error(format!(
            "{func}(): Argument #1 ($pattern) must be of type array when argument #2 ($replacement) is an array, {} given",
            given_name(single)
        ))),
        (single, other) => Ok(vec![(single.to_php_string(), Some(other.to_php_string()))]),
    }
}

fn replace_subject(rules: &[(String, Option<String>)], subject: &str, limit: Option<usize>) -> Result<Value> {
    let mut current = subject.to_owned();
    for (pattern, template) in rules {
        let Some(compiled) = compile(pattern) else { return Ok(Value::Null) };
        if bad_utf8(&compiled, &current) {
            return Ok(Value::Null);
        }
        current = replace_text(&compiled, &current, template.as_deref().unwrap_or(""), limit)?;
    }
    Ok(Value::Str(current))
}

pub fn preg_replace(args: &[Value]) -> Result<Value> {
    let a = Args::checked("preg_replace", args)?;
    let rules = pattern_templates("preg_replace", &a)?;
    let limit = limit_of(&a, 3)?;
    match a.value(2) {
        Value::Array(subjects) => {
            let mut out = Array::new();
            for (key, item) in subjects.iter() {
                out.insert_key(key.clone(), replace_subject(&rules, &item.to_php_string(), limit)?);
            }
            Ok(array_value(out))
        }
        other => replace_subject(&rules, &other.to_php_string(), limit),
    }
}

async fn callback_text(compiled: &Compiled, caps: &Captures<'_, str>, callable: &Value, shape: Shape) -> Result<String> {
    let groups = array_value(match_array(compiled, caps, shape));
    invoke(callable, vec![groups]).await?.try_to_string()
}

async fn callback_subject(patterns: &[String], callable: &Value, subject: &str, limit: Option<usize>, shape: Shape) -> Result<Value> {
    let mut current = subject.to_owned();
    for pattern in patterns {
        let Some(compiled) = compile(pattern) else { return Ok(Value::Null) };
        if bad_utf8(&compiled, &current) {
            return Ok(Value::Null);
        }
        let found = find_all(&compiled, &current, 0, limit);
        let mut replacements = Vec::with_capacity(found.len());
        for caps in &found {
            replacements.push(callback_text(&compiled, caps, callable, shape).await?);
        }
        let mut next = replacements.into_iter();
        current = splice_matches(&current, &found, |_| Ok(next.next().unwrap_or_default()))?;
    }
    Ok(Value::Str(current))
}

pub async fn preg_replace_callback(args: &[Value]) -> Result<Value> {
    let a = Args::checked("preg_replace_callback", args)?;
    let patterns = strings_of(&a.value(0));
    let callable = a.value(1);
    validate_callback("preg_replace_callback", 2, false, &callable)?;
    let limit = limit_of(&a, 3)?;
    let shape = Shape::from_flags(a.int_or(5, "flags", 0)?);
    match a.value(2) {
        Value::Array(subjects) => {
            let mut out = Array::new();
            for (key, item) in subjects.iter() {
                out.insert_key(key.clone(), callback_subject(&patterns, &callable, &item.to_php_string(), limit, shape).await?);
            }
            Ok(array_value(out))
        }
        other => callback_subject(&patterns, &callable, &other.to_php_string(), limit, shape).await,
    }
}

struct Splitter {
    no_empty: bool,
    delim_capture: bool,
    offset_capture: bool,
    pieces: Vec<Value>,
}

impl Splitter {
    fn push(&mut self, text: &str, offset: usize) {
        if self.no_empty && text.is_empty() {
            return;
        }
        let item = Value::Str(text.to_owned());
        self.pieces.push(if self.offset_capture { Value::from(vec![item, Value::Int(offset as i64)]) } else { item });
    }
}

pub fn preg_split(args: &[Value]) -> Result<Value> {
    let a = Args::checked("preg_split", args)?;
    let (pattern, subject) = (a.string(0, "pattern")?, a.string(1, "subject")?);
    let limit = a.opt_int(2, "limit")?.filter(|l| *l > 0).map(|l| l as usize);
    let flags = a.int_or(3, "flags", 0)?;
    let Some(compiled) = compile(&pattern) else { return Ok(Value::Bool(false)) };
    if bad_utf8(&compiled, &subject) {
        return Ok(Value::Bool(false));
    }
    let mut splitter = Splitter {
        no_empty: flags & SPLIT_NO_EMPTY != 0,
        delim_capture: flags & SPLIT_DELIM_CAPTURE != 0,
        offset_capture: flags & SPLIT_OFFSET_CAPTURE != 0,
        pieces: Vec::new(),
    };
    let mut last = 0;
    for caps in find_all(&compiled, &subject, 0, None) {
        if limit.is_some_and(|l| splitter.pieces.len() + 1 >= l) {
            break;
        }
        let Some(whole) = caps.get(0) else { continue };
        splitter.push(&subject[last..whole.start()], last);
        if splitter.delim_capture {
            let highest = (1..compiled.names.len()).rev().find(|g| caps.get(*g).is_some()).unwrap_or(0);
            for group in 1..=highest {
                let (text, offset) = caps.get(group).map_or(("", 0), |m| (m.as_str(), m.start()));
                splitter.push(text, offset);
            }
        }
        last = whole.end();
    }
    splitter.push(&subject[last..], last);
    Ok(Value::Array(Arc::new(Array::from_values(splitter.pieces))))
}

pub fn preg_quote(args: &[Value]) -> Result<Value> {
    let a = Args::checked("preg_quote", args)?;
    let text = a.string(0, "str")?;
    let delimiter = a.string(1, "delimiter")?;
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '.' | '\\' | '+' | '*' | '?' | '[' | '^' | ']' | '$' | '(' | ')' | '{' | '}' | '=' | '!' | '<' | '>' | '|' | ':' | '-' | '#' => {
                out.push('\\');
                out.push(c);
            }
            '\0' => out.push_str("\\000"),
            c if delimiter.starts_with(c) => {
                out.push('\\');
                out.push(c);
            }
            c => out.push(c),
        }
    }
    Ok(Value::Str(out))
}
