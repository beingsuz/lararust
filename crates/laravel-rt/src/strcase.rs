use crate::strfns::{lcfirst, lower, ucfirst, ucsplit};

fn is_case_ignorable(c: char) -> bool {
    matches!(
        c,
        '\'' | '\u{2019}' | '.' | ':' | '^' | '`' | '\u{a8}' | '\u{af}' | '\u{b4}' | '\u{b7}' | '\u{b8}' | '\u{ad}'
            | '\u{2018}' | '\u{2024}' | '\u{2027}'
    )
}

pub fn title(s: &str) -> String {
    let mut out = String::new();
    let mut in_word = false;
    for c in s.chars() {
        if c.is_alphabetic() {
            if in_word {
                out.extend(c.to_lowercase());
            } else {
                out.extend(c.to_uppercase());
            }
            in_word = true;
        } else {
            if !is_case_ignorable(c) {
                in_word = false;
            }
            out.push(c);
        }
    }
    out
}

fn ucwords_ascii(s: &str) -> String {
    let mut out = String::new();
    let mut start = true;
    for c in s.chars() {
        if start && c.is_ascii_lowercase() {
            out.push(c.to_ascii_uppercase());
        } else {
            out.push(c);
        }
        start = matches!(c, ' ' | '\t' | '\r' | '\n' | '\u{c}' | '\u{b}');
    }
    out
}

fn is_ctype_lower(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_lowercase())
}

pub fn snake(value: &str, delimiter: &str) -> String {
    if is_ctype_lower(value) {
        return value.to_owned();
    }
    let stripped: Vec<char> = ucwords_ascii(value).chars().filter(|c| !c.is_whitespace()).collect();
    let mut out = String::new();
    for (i, c) in stripped.iter().enumerate() {
        out.push(*c);
        if stripped.get(i + 1).is_some_and(char::is_ascii_uppercase) {
            out.push_str(delimiter);
        }
    }
    lower(&out)
}

pub fn kebab(value: &str) -> String {
    snake(value, "-")
}

pub fn studly(value: &str) -> String {
    let replaced = value.replace(['-', '_'], " ");
    replaced.split(char::is_whitespace).filter(|w| !w.is_empty()).map(ucfirst).collect()
}

pub fn camel(value: &str) -> String {
    lcfirst(&studly(value))
}

pub fn headline(value: &str) -> String {
    let parts: Vec<&str> = value.split(char::is_whitespace).filter(|w| !w.is_empty()).collect();
    let titled: Vec<String> = if parts.len() > 1 {
        parts.iter().map(|p| title(p)).collect()
    } else {
        ucsplit(&parts.join("_")).iter().map(|p| title(p)).collect()
    };
    let collapsed = titled.join("_").replace(['-', ' '], "_");
    collapsed.split('_').filter(|p| !p.is_empty() && *p != "0").collect::<Vec<_>>().join(" ")
}
