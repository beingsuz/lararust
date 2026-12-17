use crate::width_table::WIDE;

const INVISIBLE: &[u32] = &[
    0x0009, 0x0020, 0x00A0, 0x00AD, 0x034F, 0x061C, 0x115F, 0x1160, 0x17B4, 0x17B5, 0x180E, 0x2000, 0x2001, 0x2002,
    0x2003, 0x2004, 0x2005, 0x2006, 0x2007, 0x2008, 0x2009, 0x200A, 0x200B, 0x200C, 0x200D, 0x200E, 0x200F, 0x202F,
    0x205F, 0x2060, 0x2061, 0x2062, 0x2063, 0x2064, 0x2065, 0x206A, 0x206B, 0x206C, 0x206D, 0x206E, 0x206F, 0x3000,
    0x2800, 0x3164, 0xFEFF, 0xFFA0, 0x1D159, 0x1D173, 0x1D174, 0x1D175, 0x1D176, 0x1D177, 0x1D178, 0x1D179, 0x1D17A,
    0xE0020,
];

pub fn is_trimmable(c: char) -> bool {
    c.is_whitespace() || c == '\0' || c == '\u{b}' || INVISIBLE.contains(&(c as u32))
}

pub fn trim_default(s: &str) -> String {
    s.trim_matches(is_trimmable).to_owned()
}

pub fn ltrim_default(s: &str) -> String {
    s.trim_start_matches(is_trimmable).to_owned()
}

pub fn rtrim_default(s: &str) -> String {
    s.trim_end_matches(is_trimmable).to_owned()
}

pub fn expand_char_list(list: &str) -> Vec<char> {
    let chars: Vec<char> = list.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if i + 3 < chars.len() && chars[i + 1] == '.' && chars[i + 2] == '.' && chars[i + 3] >= chars[i] {
            let mut c = chars[i] as u32;
            while c <= chars[i + 3] as u32 {
                out.extend(char::from_u32(c));
                c += 1;
            }
            i += 4;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

pub fn trim_chars(s: &str, list: &str, left: bool, right: bool) -> String {
    let set = expand_char_list(list);
    let mut out = s;
    if left {
        out = out.trim_start_matches(|c| set.contains(&c));
    }
    if right {
        out = out.trim_end_matches(|c| set.contains(&c));
    }
    out.to_owned()
}

pub fn length(s: &str) -> i64 {
    s.chars().count() as i64
}

pub fn substr(s: &str, start: i64, length: Option<i64>) -> String {
    let chars: Vec<char> = s.chars().collect();
    let total = chars.len() as i64;
    let begin = if start < 0 { (total + start).max(0) } else { start.min(total) };
    let end = match length {
        None => total,
        Some(l) if l < 0 => (total + l).max(begin),
        Some(l) => (begin + l).min(total),
    };
    chars[begin as usize..end as usize].iter().collect()
}

pub fn lower(s: &str) -> String {
    s.to_lowercase()
}

pub fn upper(s: &str) -> String {
    s.to_uppercase()
}

pub fn ucfirst(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

pub fn lcfirst(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => first.to_lowercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

pub fn after(subject: &str, search: &str) -> String {
    if search.is_empty() {
        return subject.to_owned();
    }
    match subject.split_once(search) {
        Some((_, rest)) => rest.to_owned(),
        None => subject.to_owned(),
    }
}

pub fn after_last(subject: &str, search: &str) -> String {
    if search.is_empty() {
        return subject.to_owned();
    }
    match subject.rfind(search) {
        Some(pos) => subject[pos + search.len()..].to_owned(),
        None => subject.to_owned(),
    }
}

pub fn before(subject: &str, search: &str) -> String {
    if search.is_empty() {
        return subject.to_owned();
    }
    match subject.split_once(search) {
        Some((head, _)) => head.to_owned(),
        None => subject.to_owned(),
    }
}

pub fn before_last(subject: &str, search: &str) -> String {
    if search.is_empty() {
        return subject.to_owned();
    }
    match subject.rfind(search) {
        Some(pos) => subject[..pos].to_owned(),
        None => subject.to_owned(),
    }
}

pub fn between(subject: &str, from: &str, to: &str) -> String {
    if from.is_empty() || to.is_empty() {
        return subject.to_owned();
    }
    before_last(&after(subject, from), to)
}

pub fn between_first(subject: &str, from: &str, to: &str) -> String {
    if from.is_empty() || to.is_empty() {
        return subject.to_owned();
    }
    before(&after(subject, from), to)
}

pub fn finish(value: &str, cap: &str) -> String {
    if cap.is_empty() {
        return value.to_owned();
    }
    if !value.ends_with(cap) {
        return format!("{value}{cap}");
    }
    let doubled = format!("{cap}{cap}");
    if !value.ends_with(&doubled) {
        return value.to_owned();
    }
    let mut trimmed = value;
    while let Some(rest) = trimmed.strip_suffix(cap) {
        trimmed = rest;
    }
    format!("{trimmed}{cap}")
}

pub fn start(value: &str, prefix: &str) -> String {
    if prefix.is_empty() {
        return value.to_owned();
    }
    if !value.starts_with(prefix) {
        return format!("{prefix}{value}");
    }
    let doubled = format!("{prefix}{prefix}");
    if !value.starts_with(&doubled) {
        return value.to_owned();
    }
    let mut trimmed = value;
    while let Some(rest) = trimmed.strip_prefix(prefix) {
        trimmed = rest;
    }
    format!("{prefix}{trimmed}")
}

pub fn squish(value: &str) -> String {
    let trimmed = trim_default(value);
    let mut out = String::new();
    let mut in_gap = false;
    for c in trimmed.chars() {
        if c.is_whitespace() || c == '\u{3164}' || c == '\u{1160}' {
            if !in_gap {
                out.push(' ');
            }
            in_gap = true;
        } else {
            out.push(c);
            in_gap = false;
        }
    }
    out
}

pub fn char_width(c: char) -> usize {
    let u = c as u32;
    let wide = WIDE.binary_search_by(|(low, high)| {
        if u < *low {
            std::cmp::Ordering::Greater
        } else if u > *high {
            std::cmp::Ordering::Less
        } else {
            std::cmp::Ordering::Equal
        }
    });
    if wide.is_ok() { 2 } else { 1 }
}

pub fn str_width(s: &str) -> usize {
    s.chars().map(char_width).sum()
}

pub fn trim_to_width(s: &str, width: usize) -> String {
    let mut used = 0;
    let mut out = String::new();
    for c in s.chars() {
        let w = char_width(c);
        if used + w > width {
            break;
        }
        used += w;
        out.push(c);
    }
    out
}

pub fn strip_tags(s: &str) -> String {
    let mut out = String::new();
    let mut depth = 0;
    for c in s.chars() {
        match c {
            '<' => depth += 1,
            '>' if depth > 0 => depth -= 1,
            c if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

fn effective_width(value: &str, limit: i64) -> usize {
    if limit >= 0 { limit as usize } else { (str_width(value) as i64 + limit).max(0) as usize }
}

pub fn limit(value: &str, limit: i64, end: &str, preserve_words: bool) -> String {
    if (str_width(value) as i64) <= limit {
        return value.to_owned();
    }
    let limit = effective_width(value, limit) as i64;
    let limit = limit.max(0) as usize;
    if !preserve_words {
        return format!("{}{end}", trim_to_width(value, limit).trim_end_matches(php_trim_chars));
    }
    let flattened = strip_tags(value).replace(['\n', '\r'], " ");
    let value = flattened.trim_matches(php_trim_chars);
    let trimmed = trim_to_width(value, limit).trim_end_matches(php_trim_chars).to_owned();
    if substr(value, limit as i64, Some(1)) == " " {
        return format!("{trimmed}{end}");
    }
    let cut = match trimmed.rfind(|c: char| c.is_whitespace()) {
        Some(pos) => trimmed[..pos].to_owned(),
        None => trimmed,
    };
    format!("{cut}{end}")
}

fn php_trim_chars(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\0' | '\u{b}')
}

pub fn words(value: &str, count: i64, end: &str) -> String {
    let chars: Vec<char> = value.chars().collect();
    let mut i = 0;
    while i < chars.len() && chars[i].is_whitespace() {
        i += 1;
    }
    let mut taken = 0;
    while taken < count && i < chars.len() {
        while i < chars.len() && !chars[i].is_whitespace() {
            i += 1;
        }
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        taken += 1;
    }
    if taken == 0 || i >= chars.len() {
        return value.to_owned();
    }
    let matched: String = chars[..i].iter().collect();
    format!("{}{end}", matched.trim_end_matches(char::is_whitespace))
}

pub fn mask(string: &str, character: &str, index: i64, length: Option<i64>) -> String {
    if character.is_empty() {
        return string.to_owned();
    }
    let segment = substr(string, index, length);
    if segment.is_empty() {
        return string.to_owned();
    }
    let total = length_of(string);
    let start_index = if index < 0 { if index < -total { 0 } else { total + index } } else { index };
    let start = substr(string, 0, Some(start_index));
    let segment_len = length_of(&segment);
    let end = substr(string, start_index + segment_len, None);
    let fill: String = character.chars().take(1).collect::<String>().repeat(segment_len as usize);
    format!("{start}{fill}{end}")
}

fn length_of(s: &str) -> i64 {
    length(s)
}

pub fn pad(value: &str, target: i64, padding: &str, left: bool, right: bool) -> String {
    let current = length(value);
    if target <= current || padding.is_empty() {
        return value.to_owned();
    }
    let missing = (target - current) as usize;
    let (left_len, right_len) = match (left, right) {
        (true, true) => (missing / 2, missing - missing / 2),
        (true, false) => (missing, 0),
        _ => (0, missing),
    };
    let fill = |n: usize| -> String { padding.chars().cycle().take(n).collect() };
    format!("{}{value}{}", fill(left_len), fill(right_len))
}

pub fn replace_first(search: &str, replacement: &str, subject: &str) -> String {
    if search.is_empty() {
        return subject.to_owned();
    }
    match subject.find(search) {
        Some(pos) => format!("{}{replacement}{}", &subject[..pos], &subject[pos + search.len()..]),
        None => subject.to_owned(),
    }
}

pub fn replace_last(search: &str, replacement: &str, subject: &str) -> String {
    if search.is_empty() {
        return subject.to_owned();
    }
    match subject.rfind(search) {
        Some(pos) => format!("{}{replacement}{}", &subject[..pos], &subject[pos + search.len()..]),
        None => subject.to_owned(),
    }
}

pub fn replace_ignoring_case(search: &str, replacement: &str, subject: &str) -> String {
    if search.is_empty() {
        return subject.to_owned();
    }
    let lowered = subject.to_lowercase();
    let needle = search.to_lowercase();
    if lowered.len() != subject.len() {
        return subject.to_owned();
    }
    let mut out = String::new();
    let mut from = 0;
    while let Some(pos) = lowered[from..].find(&needle) {
        out.push_str(&subject[from..from + pos]);
        out.push_str(replacement);
        from += pos + needle.len();
    }
    out.push_str(&subject[from..]);
    out
}

pub fn glob_matches(pattern: &str, value: &str, ignore_case: bool) -> bool {
    let (pattern, value) = if ignore_case { (pattern.to_lowercase(), value.to_lowercase()) } else { (pattern.to_owned(), value.to_owned()) };
    let p: Vec<char> = pattern.chars().collect();
    let v: Vec<char> = value.chars().collect();
    glob_from(&p, &v)
}

fn glob_from(p: &[char], v: &[char]) -> bool {
    match p.split_first() {
        None => v.is_empty(),
        Some(('*', rest)) => (0..=v.len()).any(|i| glob_from(rest, &v[i..])),
        Some((c, rest)) => v.first() == Some(c) && glob_from(rest, &v[1..]),
    }
}

pub fn is_uuid(value: &str) -> bool {
    let parts: Vec<&str> = value.split('-').collect();
    let sizes = [8, 4, 4, 4, 12];
    parts.len() == 5
        && parts.iter().zip(sizes).all(|(p, n)| p.len() == n && p.chars().all(|c| c.is_ascii_hexdigit()))
}

pub fn is_ulid(value: &str) -> bool {
    const ALPHABET: &str = "0123456789ABCDEFGHJKMNPQRSTVWXYZabcdefghjkmnpqrstvwxyz";
    value.len() == 26 && value.chars().all(|c| ALPHABET.contains(c)) && value.as_bytes()[0] <= b'7'
}

pub fn is_json(value: &str) -> bool {
    !value.is_empty() && serde_json::from_str::<serde_json::Value>(value).is_ok()
}

pub fn ucsplit(s: &str) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    for c in s.chars() {
        if c.is_uppercase() || parts.is_empty() {
            parts.push(String::new());
        }
        if let Some(last) = parts.last_mut() {
            last.push(c);
        }
    }
    parts
}

pub fn reverse(s: &str) -> String {
    s.chars().rev().collect()
}

pub fn substr_count(haystack: &str, needle: &str) -> i64 {
    if needle.is_empty() { 0 } else { haystack.matches(needle).count() as i64 }
}

pub fn deduplicate(s: &str, character: &str) -> String {
    if character.is_empty() {
        return s.to_owned();
    }
    let doubled = format!("{character}{character}");
    let mut out = s.to_owned();
    while out.contains(&doubled) {
        out = out.replace(&doubled, character);
    }
    out
}

pub fn numbers(s: &str) -> String {
    s.chars().filter(char::is_ascii_digit).collect()
}

pub fn wrap_text(value: &str, before: &str, after: Option<&str>) -> String {
    format!("{before}{value}{}", after.unwrap_or(before))
}

pub fn char_at(subject: &str, index: i64) -> Option<String> {
    let total = length(subject);
    let out_of_range = if index < 0 { index < -total } else { index > total - 1 };
    (!out_of_range).then(|| substr(subject, index, Some(1)))
}
