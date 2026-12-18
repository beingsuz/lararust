use super::array::array_value;
use super::support::{arity, text, value_error};
use crate::{Array, Key, Result, Value};

#[derive(Default, Debug)]
pub struct Url {
    pub scheme: Option<Vec<u8>>,
    pub host: Option<Vec<u8>>,
    pub user: Option<Vec<u8>>,
    pub pass: Option<Vec<u8>>,
    pub path: Option<Vec<u8>>,
    pub query: Option<Vec<u8>>,
    pub fragment: Option<Vec<u8>>,
    pub port: u16,
    pub has_port: bool,
}

#[derive(Clone, Copy)]
enum Step {
    Port(usize),
    Host,
    Path,
}

fn cleaned(slice: &[u8]) -> Vec<u8> {
    slice.iter().map(|b| if *b < 32 || *b == 127 { b'_' } else { *b }).collect()
}

fn find(haystack: &[u8], from: usize, to: usize, needle: u8) -> Option<usize> {
    haystack[from..to.min(haystack.len())].iter().position(|b| *b == needle).map(|p| p + from)
}

fn rfind(haystack: &[u8], from: usize, to: usize, needle: u8) -> Option<usize> {
    haystack[from..to].iter().rposition(|b| *b == needle).map(|p| p + from)
}

fn span_until(haystack: &[u8], from: usize, set: &[u8]) -> usize {
    haystack[from..].iter().position(|b| set.contains(b)).map_or(haystack.len(), |p| p + from)
}

fn string_to_port(digits: &[u8]) -> Option<u16> {
    let text = std::str::from_utf8(digits).ok()?;
    let trimmed = text.trim_start_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
    let (negative, body) = match trimmed.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, trimmed.strip_prefix('+').unwrap_or(trimmed)),
    };
    let count = body.bytes().take_while(u8::is_ascii_digit).count();
    if count == 0 {
        return None;
    }
    let number: i64 = body[..count].parse().ok()?;
    let number = if negative { -number } else { number };
    u16::try_from(number).ok()
}

pub fn parse(input: &[u8]) -> Option<Url> {
    let ue = input.len();
    let mut url = Url::default();
    let mut s = 0usize;
    let slashes = |at: usize| at + 1 < ue && input[at] == b'/' && input[at + 1] == b'/';
    let colon = find(input, 0, ue, b':');
    let mut step = Step::Path;
    match colon {
        Some(e) if e != s => {
            let invalid = input[s..e].iter().any(|c| !(c.is_ascii_alphanumeric() || matches!(c, b'+' | b'.' | b'-')));
            if invalid {
                if e + 1 < ue && e < span_until(input, s, b"?#") {
                    step = Step::Port(e);
                } else if slashes(s) {
                    s += 2;
                    step = Step::Host;
                } else {
                    step = Step::Path;
                }
            } else if e + 1 == ue {
                url.scheme = Some(cleaned(&input[s..e]));
                return Some(url);
            } else if input[e + 1] != b'/' {
                let mut p = e + 1;
                while p < ue && input[p].is_ascii_digit() {
                    p += 1;
                }
                if (p == ue || input[p] == b'/') && (p - e) < 7 {
                    step = Step::Port(e);
                } else {
                    url.scheme = Some(cleaned(&input[s..e]));
                    s = e + 1;
                    step = Step::Path;
                }
            } else {
                url.scheme = Some(cleaned(&input[s..e]));
                if e + 2 < ue && input[e + 2] == b'/' {
                    s = e + 3;
                    step = Step::Host;
                    if url.scheme.as_deref().is_some_and(|sc| sc.eq_ignore_ascii_case(b"file")) && e + 3 < ue && input[e + 3] == b'/' {
                        if e + 5 < ue && input[e + 5] == b':' {
                            s = e + 4;
                        }
                        step = Step::Path;
                    }
                } else {
                    s = e + 1;
                    step = Step::Path;
                }
            }
        }
        Some(e) => step = Step::Port(e),
        None if slashes(s) => {
            s += 2;
            step = Step::Host;
        }
        None => {}
    }
    if let Step::Port(e) = step {
        let p = e + 1;
        let mut pp = p;
        while pp < ue && pp - p < 6 && input[pp].is_ascii_digit() {
            pp += 1;
        }
        if pp - p > 0 && pp - p < 6 && (pp == ue || input[pp] == b'/') {
            url.port = string_to_port(&input[p..pp])?;
            url.has_port = true;
            if slashes(s) {
                s += 2;
            }
            step = Step::Host;
        } else if p == pp && pp == ue {
            return None;
        } else if slashes(s) {
            s += 2;
            step = Step::Host;
        } else {
            step = Step::Path;
        }
    }
    if let Step::Host = step {
        let e = span_until(input, s, b"/?#");
        if let Some(p) = rfind(input, s, e, b'@') {
            match find(input, s, p, b':') {
                Some(pp) => {
                    url.user = Some(cleaned(&input[s..pp]));
                    url.pass = Some(cleaned(&input[pp + 1..p]));
                }
                None => url.user = Some(cleaned(&input[s..p])),
            }
            s = p + 1;
        }
        let colon = if s < ue && input[s] == b'[' && e > 0 && input[e - 1] == b']' { None } else { rfind(input, s.min(e), e, b':') };
        let mut p = match colon {
            Some(mut p) => {
                if url.port == 0 {
                    p += 1;
                    if e - p > 5 {
                        return None;
                    } else if e > p {
                        url.port = string_to_port(&input[p..e])?;
                        url.has_port = true;
                    }
                    p -= 1;
                }
                p
            }
            None => e,
        };
        if p < s {
            p = s;
        }
        if p - s < 1 {
            return None;
        }
        url.host = Some(cleaned(&input[s..p]));
        if e == ue {
            return Some(url);
        }
        s = e;
    }
    let mut e = ue;
    if let Some(p) = find(input, s, e, b'#') {
        let p = p + 1;
        url.fragment = Some(if p < e { cleaned(&input[p..e]) } else { Vec::new() });
        e = p - 1;
    }
    if let Some(p) = find(input, s, e, b'?') {
        let p = p + 1;
        url.query = Some(if p < e { cleaned(&input[p..e]) } else { Vec::new() });
        e = p - 1;
    }
    if s < e || s == ue {
        url.path = Some(cleaned(&input[s..e]));
    }
    Some(url)
}

const COMPONENTS: [&str; 8] = ["scheme", "host", "port", "user", "pass", "path", "query", "fragment"];

pub fn parse_url(args: &[Value]) -> Result<Value> {
    let a = arity("parse_url", args, 1, 2)?;
    let input = a.string(0, "url")?.into_bytes();
    let component = a.int_or(1, "component", -1)?;
    let Some(url) = parse(&input) else { return Ok(Value::Bool(false)) };
    let fields: [Option<Value>; 8] = [
        url.scheme.clone().map(text),
        url.host.clone().map(text),
        url.has_port.then(|| Value::Int(i64::from(url.port))),
        url.user.clone().map(text),
        url.pass.clone().map(text),
        url.path.clone().map(text),
        url.query.clone().map(text),
        url.fragment.clone().map(text),
    ];
    if component < 0 {
        let mut out = Array::new();
        for (name, field) in COMPONENTS.iter().zip(fields) {
            if let Some(value) = field {
                out.insert_key(Key::Str((*name).to_owned()), value);
            }
        }
        return Ok(array_value(out));
    }
    match usize::try_from(component).ok().filter(|c| *c < COMPONENTS.len()) {
        Some(index) => Ok(fields.into_iter().nth(index).flatten().unwrap_or(Value::Null)),
        None => Err(value_error(format!(
            "parse_url(): Argument #2 ($component) must be a valid URL component identifier, {component} given"
        ))),
    }
}
