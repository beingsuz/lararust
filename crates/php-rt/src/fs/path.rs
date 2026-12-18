use std::path::Path;

pub fn dirname(path: &str) -> String {
    let bytes = path.as_bytes();
    if bytes.is_empty() {
        return String::new();
    }
    let mut end = bytes.len();
    while end > 0 && bytes[end - 1] == b'/' {
        end -= 1;
    }
    if end == 0 {
        return "/".into();
    }
    while end > 0 && bytes[end - 1] != b'/' {
        end -= 1;
    }
    if end == 0 {
        return ".".into();
    }
    while end > 0 && bytes[end - 1] == b'/' {
        end -= 1;
    }
    if end == 0 {
        return "/".into();
    }
    path[..end].to_owned()
}

pub fn dirname_levels(path: &str, levels: i64) -> String {
    if levels == 1 {
        return dirname(path);
    }
    let mut current = path.to_owned();
    let mut remaining = levels;
    loop {
        let before = current.len();
        current = dirname(&current);
        if !(current.len() < before) {
            break;
        }
        remaining -= 1;
        if remaining == 0 {
            break;
        }
    }
    current
}

pub fn basename(path: &str, suffix: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    let base = trimmed.rsplit('/').next().unwrap_or("");
    if !suffix.is_empty() && base.len() > suffix.len() && base.ends_with(suffix) {
        return base[..base.len() - suffix.len()].to_owned();
    }
    base.to_owned()
}

pub struct PathInfo {
    pub dirname: Option<String>,
    pub basename: Option<String>,
    pub extension: Option<String>,
    pub filename: Option<String>,
}

pub fn pathinfo(path: &str, options: i64) -> PathInfo {
    let dir = (options & 1 != 0).then(|| dirname(path)).filter(|d| !d.is_empty());
    let need_base = options & (2 | 4 | 8) != 0;
    let base = need_base.then(|| basename(path, ""));
    let dot = base.as_deref().and_then(|b| b.rfind('.'));
    PathInfo {
        dirname: dir,
        basename: if options & 2 != 0 { base.clone() } else { None },
        extension: if options & 4 != 0 {
            match (&base, dot) {
                (Some(b), Some(i)) => Some(b[i + 1..].to_owned()),
                _ => None,
            }
        } else {
            None
        },
        filename: if options & 8 != 0 {
            base.as_ref().map(|b| dot.map_or(b.clone(), |i| b[..i].to_owned()))
        } else {
            None
        },
    }
}

pub fn realpath(path: &str) -> Option<String> {
    let target = if path.is_empty() { "." } else { path };
    std::fs::canonicalize(Path::new(target)).ok().map(|p| p.to_string_lossy().into_owned())
}

pub const FNM_PATHNAME: i64 = 1;
pub const FNM_NOESCAPE: i64 = 2;
pub const FNM_PERIOD: i64 = 4;
pub const FNM_CASEFOLD: i64 = 16;

fn fold(b: u8, flags: i64) -> u8 {
    if flags & FNM_CASEFOLD != 0 { b.to_ascii_lowercase() } else { b }
}

fn class_matches(name: &str, c: u8) -> bool {
    match name {
        "alpha" => c.is_ascii_alphabetic(),
        "digit" => c.is_ascii_digit(),
        "alnum" => c.is_ascii_alphanumeric(),
        "upper" => c.is_ascii_uppercase(),
        "lower" => c.is_ascii_lowercase(),
        "space" => c.is_ascii_whitespace() || c == 0x0b,
        "blank" => c == b' ' || c == b'\t',
        "punct" => c.is_ascii_punctuation(),
        "print" => (0x20..0x7f).contains(&c),
        "graph" => (0x21..0x7f).contains(&c),
        "cntrl" => c.is_ascii_control(),
        "xdigit" => c.is_ascii_hexdigit(),
        _ => false,
    }
}

fn bracket(pat: &[u8], c: u8, flags: i64) -> Option<(bool, usize)> {
    let mut i = 1;
    let negate = matches!(pat.get(i), Some(b'!' | b'^'));
    if negate {
        i += 1;
    }
    let start = i;
    let mut matched = false;
    loop {
        let &p = pat.get(i)?;
        if p == b']' && i > start {
            i += 1;
            break;
        }
        if p == b'[' && pat.get(i + 1) == Some(&b':') {
            if let Some(end) = pat[i + 2..].windows(2).position(|w| w == b":]") {
                let name = String::from_utf8_lossy(&pat[i + 2..i + 2 + end]).into_owned();
                if class_matches(&name, c) {
                    matched = true;
                }
                i += end + 4;
                continue;
            }
        }
        let mut lo = p;
        i += 1;
        if lo == b'\\' && flags & FNM_NOESCAPE == 0 {
            lo = *pat.get(i)?;
            i += 1;
        }
        if pat.get(i) == Some(&b'-') && pat.get(i + 1).is_some_and(|n| *n != b']') {
            let mut hi = pat[i + 1];
            i += 2;
            if hi == b'\\' && flags & FNM_NOESCAPE == 0 {
                hi = *pat.get(i)?;
                i += 1;
            }
            let (lo, hi, c) = (fold(lo, flags), fold(hi, flags), fold(c, flags));
            if lo <= c && c <= hi {
                matched = true;
            }
        } else if fold(lo, flags) == fold(c, flags) {
            matched = true;
        }
    }
    Some((matched != negate, i))
}

pub fn fnmatch(pattern: &[u8], text: &[u8], flags: i64) -> bool {
    fn go(p: &[u8], s: &[u8], flags: i64, at_start: bool) -> bool {
        let leading_period = |s: &[u8], start: bool| flags & FNM_PERIOD != 0 && start && s.first() == Some(&b'.');
        let Some(&pc) = p.first() else { return s.is_empty() };
        match pc {
            b'?' => {
                if s.is_empty() || leading_period(s, at_start) || (flags & FNM_PATHNAME != 0 && s[0] == b'/') {
                    return false;
                }
                go(&p[1..], &s[1..], flags, flags & FNM_PATHNAME != 0 && s[0] == b'/')
            }
            b'*' => {
                let mut rest = p;
                while rest.first() == Some(&b'*') {
                    rest = &rest[1..];
                }
                if leading_period(s, at_start) {
                    return false;
                }
                let mut i = 0;
                loop {
                    if go(rest, &s[i..], flags, false) {
                        return true;
                    }
                    if i >= s.len() || (flags & FNM_PATHNAME != 0 && s[i] == b'/') {
                        return false;
                    }
                    i += 1;
                }
            }
            b'[' => {
                let Some(&c) = s.first() else { return false };
                match bracket(p, c, flags) {
                    Some((matched, used)) => {
                        if !matched
                            || leading_period(s, at_start)
                            || (flags & FNM_PATHNAME != 0 && c == b'/')
                        {
                            return false;
                        }
                        go(&p[used..], &s[1..], flags, false)
                    }
                    None => c == b'[' && go(&p[1..], &s[1..], flags, false),
                }
            }
            b'\\' if flags & FNM_NOESCAPE == 0 && p.len() > 1 => {
                match s.first() {
                    Some(&c) if fold(c, flags) == fold(p[1], flags) => go(&p[2..], &s[1..], flags, false),
                    _ => false,
                }
            }
            _ => match s.first() {
                Some(&c) if fold(c, flags) == fold(pc, flags) => {
                    go(&p[1..], &s[1..], flags, flags & FNM_PATHNAME != 0 && c == b'/')
                }
                _ => false,
            },
        }
    }
    go(pattern, text, flags, true)
}

pub fn expand_braces(pattern: &str) -> Vec<String> {
    let bytes = pattern.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 1,
            b'{' => {
                let mut depth = 0;
                let mut j = i;
                let mut commas = Vec::new();
                let mut close = None;
                while j < bytes.len() {
                    match bytes[j] {
                        b'\\' => j += 1,
                        b'{' => depth += 1,
                        b'}' => {
                            depth -= 1;
                            if depth == 0 {
                                close = Some(j);
                                break;
                            }
                        }
                        b',' if depth == 1 => commas.push(j),
                        _ => {}
                    }
                    j += 1;
                }
                if let Some(close) = close {
                    if close == i + 1 {
                        i = close;
                        continue;
                    }
                    let prefix = &pattern[..i];
                    let suffix = &pattern[close + 1..];
                    let mut starts = vec![i + 1];
                    starts.extend(commas.iter().map(|c| c + 1));
                    let mut ends = commas.clone();
                    ends.push(close);
                    let mut out = Vec::new();
                    for (s, e) in starts.into_iter().zip(ends) {
                        let alternative = format!("{prefix}{}{suffix}", &pattern[s..e]);
                        out.extend(expand_braces(&alternative));
                    }
                    return out;
                }
            }
            _ => {}
        }
        i += 1;
    }
    vec![pattern.to_owned()]
}

fn has_magic(component: &str, noescape: bool) -> bool {
    let bytes = component.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'*' | b'?' => return true,
            b'[' if bytes[i + 1..].contains(&b']') => return true,
            b'\\' if !noescape => i += 1,
            _ => {}
        }
        i += 1;
    }
    false
}

fn unescape(component: &str, noescape: bool) -> String {
    if noescape {
        return component.to_owned();
    }
    let mut out = String::new();
    let mut chars = component.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(n) = chars.next() {
                out.push(n);
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn list_dir(dir: &str) -> Vec<String> {
    let mut names = vec![".".to_owned(), "..".to_owned()];
    if let Ok(read) = std::fs::read_dir(if dir.is_empty() { "." } else { dir }) {
        names.extend(read.flatten().map(|e| e.file_name().to_string_lossy().into_owned()));
    } else {
        return Vec::new();
    }
    names
}

fn glob_one(pattern: &str, noescape: bool, sort: bool) -> Vec<String> {
    let absolute = pattern.starts_with('/');
    let components: Vec<&str> = pattern.trim_start_matches('/').split('/').collect();
    let mut current: Vec<String> = vec![if absolute { "/".to_owned() } else { String::new() }];
    let last = components.len() - 1;
    for (index, component) in components.iter().enumerate() {
        let mut next = Vec::new();
        if component.is_empty() {
            if index == last {
                for base in &current {
                    if !base.is_empty() && std::fs::metadata(base).is_ok_and(|m| m.is_dir()) {
                        let trimmed = base.trim_end_matches('/');
                        next.push(format!("{trimmed}/"));
                    }
                }
                current = next;
            }
            continue;
        }
        let join = |base: &str, name: &str| {
            if base.is_empty() {
                name.to_owned()
            } else if base.ends_with('/') {
                format!("{base}{name}")
            } else {
                format!("{base}/{name}")
            }
        };
        if has_magic(component, noescape) {
            let flags = if noescape { FNM_NOESCAPE | FNM_PERIOD } else { FNM_PERIOD };
            for base in &current {
                let mut matched: Vec<String> = list_dir(base)
                    .into_iter()
                    .filter(|n| fnmatch(component.as_bytes(), n.as_bytes(), flags))
                    .collect();
                if sort {
                    matched.sort();
                }
                for name in matched {
                    let candidate = join(base, &name);
                    if index == last || std::fs::metadata(&candidate).is_ok_and(|m| m.is_dir()) {
                        next.push(candidate);
                    }
                }
            }
        } else {
            let name = unescape(component, noescape);
            for base in &current {
                next.push(join(base, &name));
            }
        }
        current = next;
    }
    let mut out: Vec<String> = current
        .into_iter()
        .filter(|p| std::fs::symlink_metadata(p).is_ok())
        .collect();
    if sort {
        out.sort();
    }
    out
}

pub fn glob(pattern: &str, flags: i64) -> Vec<String> {
    let noescape = flags & 64 != 0;
    let sort = flags & 4 == 0;
    let patterns = if flags & 1024 != 0 { expand_braces(pattern) } else { vec![pattern.to_owned()] };
    let mut out: Vec<String> = Vec::new();
    for p in patterns {
        out.extend(glob_one(&p, noescape, sort));
    }
    if out.is_empty() && flags & 16 != 0 {
        return vec![pattern.to_owned()];
    }
    if flags & 2 != 0 {
        for p in &mut out {
            if !p.ends_with('/') && std::fs::metadata(&*p).is_ok_and(|m| m.is_dir()) {
                p.push('/');
            }
        }
    }
    if flags & 8192 != 0 {
        out.retain(|p| std::fs::metadata(p).is_ok_and(|m| m.is_dir()));
    }
    out
}
