#[derive(Default, Clone, Copy)]
pub struct Modifiers {
    pub unicode: bool,
    pub multiline: bool,
    pub dollar_end_only: bool,
}

pub struct Parsed {
    pub body: String,
    pub flags: String,
    pub modifiers: Modifiers,
}

pub fn split_delimiters(pattern: &str) -> Option<Parsed> {
    let trimmed = pattern.trim_start();
    let delimiter = trimmed.chars().next()?;
    if delimiter.is_alphanumeric() || delimiter == '\\' {
        return None;
    }
    let closing = match delimiter {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        '<' => '>',
        other => other,
    };
    let rest = &trimmed[delimiter.len_utf8()..];
    let end = rest.rfind(closing)?;
    let flags = rest[end + closing.len_utf8()..].to_owned();
    if !flags.chars().all(|f| "imsxADSUXJunb \n\r".contains(f)) {
        return None;
    }
    let modifiers = Modifiers {
        unicode: flags.contains('u'),
        multiline: flags.contains('m'),
        dollar_end_only: flags.contains('D'),
    };
    Some(Parsed { body: rest[..end].to_owned(), flags, modifiers })
}

fn inline_flags(flags: &str) -> String {
    let wanted: String = ['i', 'm', 's', 'x'].into_iter().filter(|f| flags.contains(*f)).collect();
    if wanted.is_empty() { String::new() } else { format!("(?{wanted})") }
}

fn is_quantifier(rest: &[char]) -> bool {
    let close = rest.iter().position(|c| *c == '}');
    let Some(close) = close else { return false };
    let inner: String = rest[1..close].iter().collect();
    let mut parts = inner.splitn(2, ',');
    let first = parts.next().unwrap_or("");
    let second = parts.next();
    let digits = |text: &str| text.chars().all(|c| c.is_ascii_digit());
    match second {
        None => !first.is_empty() && digits(first),
        Some(upper) => digits(first) && digits(upper) && !(first.is_empty() && upper.is_empty()),
    }
}

fn escape_outside_class(c: char, modifiers: Modifiers) -> Option<&'static str> {
    if modifiers.unicode {
        return match c {
            'v' => Some("[\\n\\x0B\\f\\r\\x{85}\\x{2028}\\x{2029}]"),
            'V' => Some("[^\\n\\x0B\\f\\r\\x{85}\\x{2028}\\x{2029}]"),
            'H' => Some("[^ \\t]"),
            'h' => Some("[ \\t]"),
            'R' => Some("(?:\\r\\n|\\n|\\r|\\x0B|\\x0C)"),
            'e' => Some("\\x1B"),
            'Z' => Some("(?=\\n?\\z)"),
            'a' => Some("\\x07"),
            'G' => Some(""),
            _ => None,
        };
    }
    match c {
        'd' => Some("[0-9]"),
        'D' => Some("[^0-9]"),
        'w' => Some("[0-9A-Za-z_]"),
        'W' => Some("[^0-9A-Za-z_]"),
        's' => Some("[ \\t\\n\\x0B\\f\\r]"),
        'S' => Some("[^ \\t\\n\\x0B\\f\\r]"),
        'v' => Some("[\\n\\x0B\\f\\r\\x{85}\\x{2028}\\x{2029}]"),
        'V' => Some("[^\\n\\x0B\\f\\r\\x{85}\\x{2028}\\x{2029}]"),
        'H' => Some("[^ \\t]"),
        'h' => Some("[ \\t]"),
        'R' => Some("(?:\\r\\n|\\n|\\r|\\x0B|\\x0C)"),
        'e' => Some("\\x1B"),
        'Z' => Some("(?=\\n?\\z)"),
        'a' => Some("\\x07"),
        'G' => Some(""),
        _ => None,
    }
}

fn escape_inside_class(c: char, modifiers: Modifiers) -> Option<&'static str> {
    match c {
        'h' => Some(" \\t"),
        'v' => Some("\\n\\x0B\\f\\r\\x{85}\\x{2028}\\x{2029}"),
        'e' => Some("\\x1B"),
        'a' => Some("\\x07"),
        'd' if !modifiers.unicode => Some("0-9"),
        'w' if !modifiers.unicode => Some("0-9A-Za-z_"),
        's' if !modifiers.unicode => Some(" \\t\\n\\x0B\\f\\r"),
        _ => None,
    }
}

pub fn translate(parsed: &Parsed) -> String {
    let chars: Vec<char> = parsed.body.chars().collect();
    let modifiers = parsed.modifiers;
    let mut out = inline_flags(&parsed.flags);
    if parsed.flags.contains('A') {
        out.push_str("\\A");
    }
    let (mut i, mut class_start) = (0, None::<usize>);
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' && i + 2 < chars.len() && matches!(chars[i + 1], 'p' | 'P' | 'x' | 'N' | 'k' | 'g') && chars[i + 2] == '{' {
            let close = chars[i..].iter().position(|ch| *ch == '}').unwrap_or(chars.len() - i - 1);
            out.extend(&chars[i..=i + close]);
            i += close + 1;
            continue;
        }
        if c == '\\' && i + 1 < chars.len() {
            let next = chars[i + 1];
            let replacement = if class_start.is_some() { escape_inside_class(next, modifiers) } else { escape_outside_class(next, modifiers) };
            match replacement {
                Some(text) => out.push_str(text),
                None if next == '0' => out.push_str("\\x00"),
                None => {
                    out.push('\\');
                    out.push(next);
                }
            }
            i += 2;
            continue;
        }
        match (c, class_start) {
            ('[', None) => {
                class_start = Some(out.len());
                out.push('[');
                if chars.get(i + 1) == Some(&'^') {
                    out.push('^');
                    i += 1;
                }
                if chars.get(i + 1) == Some(&']') {
                    out.push_str("\\]");
                    i += 1;
                }
            }
            ('[', Some(_)) if chars.get(i + 1) == Some(&':') => {
                let close = chars[i..].iter().position(|ch| *ch == ']');
                match close {
                    Some(len) => {
                        out.extend(&chars[i..i + len + 1]);
                        i += len;
                    }
                    None => out.push_str("\\["),
                }
            }
            ('[', Some(_)) => out.push_str("\\["),
            (']', Some(_)) => {
                class_start = None;
                out.push(']');
            }
            ('&' | '~', Some(_)) => {
                out.push('\\');
                out.push(c);
            }
            ('$', None) if !modifiers.multiline && !modifiers.dollar_end_only => out.push_str("(?=\\n?\\z)"),
            ('{', None) if !is_quantifier(&chars[i..]) => out.push_str("\\{"),
            ('{', None) if chars.get(i + 1) == Some(&',') => out.push_str("{0"),
            _ => out.push(c),
        }
        i += 1;
    }
    out
}
