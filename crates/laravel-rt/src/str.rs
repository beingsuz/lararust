use php_rt::{Array, Result, Value};

use crate::stringable::Stringable;
use crate::util::{arg, array_of, flag, has_arg, int_or, invalid_argument, list, opt_int, text};
use crate::{ascii, inflector, random, strcase, strfns};

pub fn call(method: &str, a: &[Value]) -> Option<Result<Value>> {
    if let Some(r) = generating(method, a) {
        return Some(r);
    }
    if let Some(r) = casing(method, a) {
        return Some(Ok(r));
    }
    if let Some(r) = testing(method, a) {
        return Some(Ok(r));
    }
    if let Some(r) = slicing(method, a) {
        return Some(Ok(r));
    }
    editing(method, a)
}

fn generating(method: &str, a: &[Value]) -> Option<Result<Value>> {
    match method {
        "random" => Some(Ok(Value::Str(random::random_string(int_or(a, 0, 16).max(0) as usize)))),
        "password" => Some(password(a)),
        "uuid" | "orderedUuid" => Some(Ok(Value::Str(random::uuid_v4()))),
        "ulid" => Some(Ok(Value::Str(random::ulid(crate::carbon::now_millis())))),
        "of" => Some(Ok(Stringable::value(text(a, 0)))),
        _ => None,
    }
}

const LETTERS: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
const NUMBERS: &str = "0123456789";
const SYMBOLS: &str = "~!#$%^&*()-_.,<>?/\\{}[]|:;";

fn password(a: &[Value]) -> Result<Value> {
    let length = int_or(a, 0, 32).max(0) as usize;
    let enabled = |i: usize| a.get(i + 1).map(|v| matches!(v, Value::Bool(true))).unwrap_or(i < 3);
    let mut pools: Vec<Vec<char>> = [(0, LETTERS), (1, NUMBERS), (2, SYMBOLS), (3, " ")]
        .iter()
        .filter(|(i, _)| enabled(*i))
        .map(|(_, chars)| chars.chars().collect())
        .collect();
    if pools.is_empty() {
        return Err(invalid_argument("At least one character pool must be enabled."));
    }
    let all: Vec<char> = pools.iter().flatten().copied().collect();
    random::shuffle(&mut pools);
    let mut picked: Vec<char> = pools.iter().take(length).map(|p| p[random::random_int(p.len() - 1)]).collect();
    let remaining = length.saturating_sub(picked.len());
    picked.extend((0..remaining).map(|_| all[random::random_int(all.len() - 1)]));
    random::shuffle(&mut picked);
    Ok(Value::Str(picked.into_iter().collect()))
}

fn casing(method: &str, a: &[Value]) -> Option<Value> {
    let s = text(a, 0);
    let out = match method {
        "lower" => strfns::lower(&s),
        "upper" => strfns::upper(&s),
        "title" => strcase::title(&s),
        "ucfirst" => strfns::ucfirst(&s),
        "lcfirst" => strfns::lcfirst(&s),
        "snake" => strcase::snake(&s, &delimiter(a, 1, "_")),
        "kebab" => strcase::kebab(&s),
        "camel" => strcase::camel(&s),
        "studly" | "pascal" => strcase::studly(&s),
        "headline" => strcase::headline(&s),
        "slug" => slug(a),
        "ascii" | "transliterate" => ascii::to_ascii(&s, &language(a, 1)),
        "plural" => plural(a),
        "singular" => inflector::singular(&s),
        "pluralStudly" | "pluralPascal" => plural_studly(&s, int_or(a, 1, 2)),
        _ => return None,
    };
    Some(Value::Str(out))
}

fn delimiter(a: &[Value], i: usize, default: &str) -> String {
    if has_arg(a, i) { text(a, i) } else { default.to_owned() }
}

fn language(a: &[Value], i: usize) -> String {
    if has_arg(a, i) { text(a, i) } else { "en".to_owned() }
}

fn plural(a: &[Value]) -> String {
    let count = match a.get(1) {
        Some(Value::Array(items)) => items.len() as i64,
        Some(other) => other.to_int(),
        None => 2,
    };
    let word = inflector::plural(&text(a, 0), count);
    if flag(a, 2) { format!("{} {word}", crate::number::format_integer(count)) } else { word }
}

fn plural_studly(value: &str, count: i64) -> String {
    let chars: Vec<char> = value.chars().collect();
    let split = (0..chars.len().saturating_sub(1)).rev().find(|i| chars[i + 1].is_ascii_uppercase());
    let cut = split.map_or(0, |i| i + 1);
    let head: String = chars[..cut].iter().collect();
    let tail: String = chars[cut..].iter().collect();
    format!("{head}{}", inflector::plural(&tail, count))
}

fn slug(a: &[Value]) -> String {
    let title = text(a, 0);
    let separator = delimiter(a, 1, "-");
    let language = a.get(2).cloned().unwrap_or_else(|| Value::from("en"));
    let title = if language.truthy() { ascii::to_ascii(&title, &language.to_php_string()) } else { title };
    let flip = if separator == "-" { "_" } else { "-" };
    let title = replace_runs(&title, |c| flip.contains(c), &separator);
    let title = apply_dictionary(&title, a.get(3), &separator);
    let sep_chars: Vec<char> = separator.chars().collect();
    let kept: String = strfns::lower(&title)
        .chars()
        .filter(|c| sep_chars.contains(c) || c.is_alphabetic() || c.is_numeric() || c.is_whitespace())
        .collect();
    let collapsed = replace_runs(&kept, |c| sep_chars.contains(&c) || c.is_whitespace(), &separator);
    strfns::trim_chars(&collapsed, &separator, true, true)
}

fn apply_dictionary(title: &str, dictionary: Option<&Value>, separator: &str) -> String {
    let entries: Vec<(String, String)> = match dictionary {
        Some(Value::Array(d)) => d.iter().map(|(k, v)| (k.to_string(), v.to_php_string())).collect(),
        Some(_) => Vec::new(),
        None => vec![("@".to_owned(), "at".to_owned())],
    };
    entries
        .iter()
        .fold(title.to_owned(), |acc, (from, to)| acc.replace(from.as_str(), &format!("{separator}{to}{separator}")))
}

fn replace_runs(s: &str, is_member: impl Fn(char) -> bool, replacement: &str) -> String {
    let mut out = String::new();
    let mut in_run = false;
    for c in s.chars() {
        if is_member(c) {
            if !in_run {
                out.push_str(replacement);
            }
            in_run = true;
        } else {
            out.push(c);
            in_run = false;
        }
    }
    out
}

fn needle_list(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::Array(items)) => items.values().map(Value::to_php_string).collect(),
        Some(other) => vec![other.to_php_string()],
        None => Vec::new(),
    }
}

fn contains_any(haystack: &str, needles: &[String], ignore_case: bool) -> bool {
    let haystack = if ignore_case { haystack.to_lowercase() } else { haystack.to_owned() };
    needles.iter().any(|n| {
        let n = if ignore_case { n.to_lowercase() } else { n.clone() };
        !n.is_empty() && haystack.contains(&n)
    })
}

fn testing(method: &str, a: &[Value]) -> Option<Value> {
    let s = text(a, 0);
    let null_subject = arg(a, 0).is_null();
    let needles = needle_list(a.get(1));
    let found = match method {
        "contains" => !null_subject && contains_any(&s, &needles, flag(a, 2)),
        "doesntContain" => null_subject || !contains_any(&s, &needles, flag(a, 2)),
        "containsAll" => {
            !needles.is_empty() && needles.iter().all(|n| contains_any(&s, std::slice::from_ref(n), flag(a, 2)))
        }
        "startsWith" => !null_subject && needles.iter().any(|n| !n.is_empty() && s.starts_with(n.as_str())),
        "doesntStartWith" => null_subject || !needles.iter().any(|n| !n.is_empty() && s.starts_with(n.as_str())),
        "endsWith" => !null_subject && needles.iter().any(|n| !n.is_empty() && s.ends_with(n.as_str())),
        "doesntEndWith" => null_subject || !needles.iter().any(|n| !n.is_empty() && s.ends_with(n.as_str())),
        "is" => is_pattern(a),
        "isUuid" => matches!(arg(a, 0), Value::Str(_)) && strfns::is_uuid(&s),
        "isUlid" => matches!(arg(a, 0), Value::Str(_)) && strfns::is_ulid(&s),
        "isJson" => matches!(arg(a, 0), Value::Str(_)) && strfns::is_json(&s),
        "isAscii" => s.is_ascii(),
        "isMatch" => is_match(a),
        _ => return None,
    };
    Some(Value::Bool(found))
}

fn is_pattern(a: &[Value]) -> bool {
    let value = text(a, 1);
    let ignore_case = flag(a, 2);
    needle_list(a.first()).iter().any(|pattern| {
        pattern == "*"
            || *pattern == value
            || ignore_case && pattern.to_lowercase() == value.to_lowercase()
            || strfns::glob_matches(pattern, &value, ignore_case)
    })
}

fn delimited_regex(pattern: &str) -> Option<fancy_regex::Regex> {
    let mut chars = pattern.chars();
    let open = chars.next()?;
    let close = match open {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        '<' => '>',
        other => other,
    };
    let end = pattern.rfind(close)?;
    let body = &pattern[open.len_utf8()..end];
    let flags: String = pattern[end + close.len_utf8()..]
        .chars()
        .filter(|c| matches!(c, 'i' | 'm' | 's' | 'x'))
        .collect();
    let prefix = if flags.is_empty() { String::new() } else { format!("(?{flags})") };
    fancy_regex::Regex::new(&format!("{prefix}{body}")).ok()
}

fn is_match(a: &[Value]) -> bool {
    let subject = text(a, 1);
    needle_list(a.first())
        .iter()
        .filter_map(|p| delimited_regex(p))
        .any(|re| re.is_match(&subject).unwrap_or(false))
}

fn match_first(a: &[Value]) -> String {
    let Some(re) = delimited_regex(&text(a, 0)) else { return String::new() };
    let subject = text(a, 1);
    match re.captures(&subject) {
        Ok(Some(caps)) => caps.get(1).or_else(|| caps.get(0)).map(|m| m.as_str().to_owned()).unwrap_or_default(),
        _ => String::new(),
    }
}

fn slicing(method: &str, a: &[Value]) -> Option<Value> {
    let s = text(a, 0);
    let out = match method {
        "after" => strfns::after(&s, &text(a, 1)),
        "afterLast" => strfns::after_last(&s, &text(a, 1)),
        "before" => strfns::before(&s, &text(a, 1)),
        "beforeLast" => strfns::before_last(&s, &text(a, 1)),
        "between" => strfns::between(&s, &text(a, 1), &text(a, 2)),
        "betweenFirst" => strfns::between_first(&s, &text(a, 1), &text(a, 2)),
        "substr" => strfns::substr(&s, int_or(a, 1, 0), opt_int(a, 2)),
        "take" => take(&s, int_or(a, 1, 0)),
        "limit" => strfns::limit(&s, int_or(a, 1, 100), &delimiter(a, 2, "..."), flag(a, 3)),
        "words" => strfns::words(&s, int_or(a, 1, 100), &delimiter(a, 2, "...")),
        "length" => return Some(Value::Int(strfns::length(&s))),
        "position" => return Some(position(a)),
        "substrCount" => return Some(Value::Int(strfns::substr_count(&s, &text(a, 1)))),
        "wordCount" => return Some(Value::Int(s.split_whitespace().count() as i64)),
        "charAt" => return Some(strfns::char_at(&s, int_or(a, 1, 0)).map_or(Value::Bool(false), Value::Str)),
        "ucsplit" => return Some(list(strfns::ucsplit(&s).into_iter().map(Value::Str).collect())),
        "match" => match_first(a),
        _ => return None,
    };
    Some(Value::Str(out))
}

fn take(s: &str, limit: i64) -> String {
    if limit < 0 { strfns::substr(s, limit, None) } else { strfns::substr(s, 0, Some(limit)) }
}

fn position(a: &[Value]) -> Value {
    let haystack = text(a, 0);
    let chars: Vec<char> = haystack.chars().collect();
    let offset = int_or(a, 2, 0).max(0) as usize;
    let tail: String = chars.iter().skip(offset).collect();
    match tail.find(&text(a, 1)) {
        Some(byte) => Value::Int((offset + tail[..byte].chars().count()) as i64),
        None => Value::Bool(false),
    }
}

fn editing(method: &str, a: &[Value]) -> Option<Result<Value>> {
    let s = text(a, 0);
    let out = match method {
        "replace" => return Some(replace(a)),
        "replaceFirst" => strfns::replace_first(&s, &text(a, 1), &text(a, 2)),
        "replaceLast" => strfns::replace_last(&s, &text(a, 1), &text(a, 2)),
        "replaceStart" => replace_start(&text(a, 2), &s, &text(a, 1)),
        "replaceEnd" => replace_end(&text(a, 2), &s, &text(a, 1)),
        "remove" => return Some(remove(a)),
        "swap" => swap(a),
        "padLeft" => strfns::pad(&s, int_or(a, 1, 0), &delimiter(a, 2, " "), true, false),
        "padRight" => strfns::pad(&s, int_or(a, 1, 0), &delimiter(a, 2, " "), false, true),
        "padBoth" => strfns::pad(&s, int_or(a, 1, 0), &delimiter(a, 2, " "), true, true),
        "mask" => strfns::mask(&s, &text(a, 1), int_or(a, 2, 0), opt_int(a, 3)),
        "squish" => strfns::squish(&s),
        "trim" => trim(a, true, true),
        "ltrim" => trim(a, true, false),
        "rtrim" => trim(a, false, true),
        "finish" => strfns::finish(&s, &text(a, 1)),
        "start" => strfns::start(&s, &text(a, 1)),
        "reverse" => strfns::reverse(&s),
        "repeat" => s.repeat(int_or(a, 1, 0).max(0) as usize),
        "wrap" => strfns::wrap_text(&s, &text(a, 1), a.get(2).map(Value::to_php_string).as_deref()),
        "unwrap" => unwrap(a),
        "numbers" => strfns::numbers(&s),
        "deduplicate" => deduplicate(&s, a.get(1)),
        "chopStart" => chop_start(&s, &needle_list(a.get(1))),
        "chopEnd" => chop_end(&s, &needle_list(a.get(1))),
        "toBase64" => base64_encode(&s),
        "fromBase64" => base64_decode(&s),
        _ => return None,
    };
    Some(Ok(Value::Str(out)))
}

fn deduplicate(subject: &str, characters: Option<&Value>) -> String {
    match characters {
        Some(Value::Array(list)) => list.values().fold(subject.to_owned(), |acc, c| strfns::deduplicate(&acc, &c.to_php_string())),
        Some(other) => strfns::deduplicate(subject, &other.to_php_string()),
        None => strfns::deduplicate(subject, " "),
    }
}

fn trim(a: &[Value], left: bool, right: bool) -> String {
    let s = text(a, 0);
    if !has_arg(a, 1) || arg(a, 1).is_null() {
        return match (left, right) {
            (true, true) => strfns::trim_default(&s),
            (true, false) => strfns::ltrim_default(&s),
            _ => strfns::rtrim_default(&s),
        };
    }
    strfns::trim_chars(&s, &text(a, 1), left, right)
}

fn replace_start(subject: &str, search: &str, replacement: &str) -> String {
    if !search.is_empty() && subject.starts_with(search) {
        return strfns::replace_first(search, replacement, subject);
    }
    subject.to_owned()
}

fn replace_end(subject: &str, search: &str, replacement: &str) -> String {
    if !search.is_empty() && subject.ends_with(search) {
        return strfns::replace_last(search, replacement, subject);
    }
    subject.to_owned()
}

fn chop_start(subject: &str, needles: &[String]) -> String {
    for n in needles {
        if !n.is_empty() && subject.starts_with(n.as_str()) {
            return subject[n.len()..].to_owned();
        }
    }
    subject.to_owned()
}

fn chop_end(subject: &str, needles: &[String]) -> String {
    for n in needles {
        if !n.is_empty() && subject.ends_with(n.as_str()) {
            return subject[..subject.len() - n.len()].to_owned();
        }
    }
    subject.to_owned()
}

fn unwrap(a: &[Value]) -> String {
    let mut value = text(a, 0);
    let before = text(a, 1);
    let after = a.get(2).map(Value::to_php_string).unwrap_or_else(|| before.clone());
    if !before.is_empty() && value.starts_with(&before) {
        value = strfns::substr(&value, strfns::length(&before), None);
    }
    if !after.is_empty() && value.ends_with(&after) {
        value = strfns::substr(&value, 0, Some(-strfns::length(&after)));
    }
    value
}

fn swap(a: &[Value]) -> String {
    let map = array_of(&arg(a, 0));
    let subject = text(a, 1);
    let mut pairs: Vec<(String, String)> = map.iter().map(|(k, v)| (k.to_string(), v.to_php_string())).collect();
    pairs.sort_by_key(|(k, _)| std::cmp::Reverse(k.len()));
    let mut out = String::new();
    let mut rest = subject.as_str();
    'outer: while !rest.is_empty() {
        for (from, to) in &pairs {
            if !from.is_empty() && rest.starts_with(from.as_str()) {
                out.push_str(to);
                rest = &rest[from.len()..];
                continue 'outer;
            }
        }
        let c = rest.chars().next().unwrap_or_default();
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

fn replace_one(search: &str, replacement: &str, subject: &str, case_sensitive: bool) -> String {
    if search.is_empty() {
        return subject.to_owned();
    }
    if case_sensitive {
        subject.replace(search, replacement)
    } else {
        strfns::replace_ignoring_case(search, replacement, subject)
    }
}

fn replace_in(search: &Value, replacement: &Value, subject: &str, case_sensitive: bool) -> Result<String> {
    let Value::Array(searches) = search else {
        if matches!(replacement, Value::Array(_)) {
            return Err(php_rt::Error::type_error(
                "str_replace(): Argument #2 ($replace) must be of type string when argument #1 ($search) is a string",
            ));
        }
        return Ok(replace_one(&search.to_php_string(), &replacement.to_php_string(), subject, case_sensitive));
    };
    let replacements: Option<Vec<String>> = match replacement {
        Value::Array(r) => Some(r.values().map(Value::to_php_string).collect()),
        _ => None,
    };
    let mut out = subject.to_owned();
    for (i, needle) in searches.values().enumerate() {
        let with = match &replacements {
            Some(list) => list.get(i).cloned().unwrap_or_default(),
            None => replacement.to_php_string(),
        };
        out = replace_one(&needle.to_php_string(), &with, &out, case_sensitive);
    }
    Ok(out)
}

fn replace(a: &[Value]) -> Result<Value> {
    let case_sensitive = a.get(3).map(Value::truthy).unwrap_or(true);
    replace_subjects(&arg(a, 0), &arg(a, 1), &arg(a, 2), case_sensitive)
}

fn replace_subjects(search: &Value, replacement: &Value, subject: &Value, case_sensitive: bool) -> Result<Value> {
    match subject {
        Value::Array(subjects) => {
            let mut out = Array::new();
            for (k, v) in subjects.iter() {
                let replaced = replace_in(search, replacement, &v.to_php_string(), case_sensitive)?;
                out.insert_key(k.clone(), Value::Str(replaced));
            }
            Ok(Value::from(out))
        }
        other => replace_in(search, replacement, &other.to_php_string(), case_sensitive).map(Value::Str),
    }
}

fn remove(a: &[Value]) -> Result<Value> {
    let case_sensitive = a.get(2).map(Value::truthy).unwrap_or(true);
    replace_subjects(&arg(a, 0), &Value::Str(String::new()), &arg(a, 1), case_sensitive)
}

fn base64_encode(s: &str) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(s.as_bytes())
}

fn base64_decode(s: &str) -> String {
    use base64::alphabet::STANDARD;
    use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
    use base64::Engine;
    let mut cleaned: String = s.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/')).collect();
    if cleaned.len() % 4 == 1 {
        cleaned.pop();
    }
    let config = GeneralPurposeConfig::new()
        .with_decode_padding_mode(DecodePaddingMode::Indifferent)
        .with_decode_allow_trailing_bits(true);
    let engine = GeneralPurpose::new(&STANDARD, config);
    let bytes = engine.decode(cleaned.as_bytes()).unwrap_or_default();
    String::from_utf8_lossy(&bytes).into_owned()
}
