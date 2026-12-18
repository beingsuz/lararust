use crate::conn::{Bound, ParamKey};
use crate::error::DbError;

#[derive(Debug, Clone)]
pub struct Placeholder {
    pub start: usize,
    pub end: usize,
    pub name: Option<String>,
}

fn quoted(bytes: &[u8], at: usize, quote: u8, backslash: bool) -> Option<usize> {
    let mut i = at + 1;
    while i < bytes.len() {
        let b = bytes[i];
        if b == 0 {
            return None;
        }
        if backslash && b == b'\\' {
            if i + 1 >= bytes.len() || bytes[i + 1] == 0 {
                return None;
            }
            i += 2;
            continue;
        }
        if b == quote {
            if bytes.get(i + 1) == Some(&quote) {
                i += 2;
                continue;
            }
            return Some(i + 1);
        }
        i += 1;
    }
    None
}

fn block_comment(bytes: &[u8], at: usize) -> Option<usize> {
    let mut i = at + 2;
    while i + 1 < bytes.len() {
        if bytes[i] == b'*' && bytes[i + 1] == b'/' {
            return Some(i + 2);
        }
        i += 1;
    }
    None
}

fn line_end(bytes: &[u8], at: usize) -> usize {
    bytes[at..].iter().position(|b| *b == b'\n').map_or(bytes.len(), |p| at + p)
}

pub fn scan_mysql(sql: &str) -> Vec<Placeholder> {
    let bytes = sql.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        match b {
            b'"' | b'\'' => i = quoted(bytes, i, b, true).unwrap_or(i + 1),
            b'`' => i = quoted(bytes, i, b'`', false).unwrap_or(i + 1),
            b':' => {
                let run = bytes[i..].iter().take_while(|c| **c == b':').count();
                if run >= 2 {
                    i += run;
                    continue;
                }
                let name_len = bytes[i + 1..].iter().take_while(|c| c.is_ascii_alphanumeric() || **c == b'_').count();
                if name_len == 0 {
                    i += 1;
                    continue;
                }
                let end = i + 1 + name_len;
                if i == 0 || !bytes[i - 1].is_ascii_alphanumeric() {
                    out.push(Placeholder { start: i, end, name: Some(sql[i..end].to_owned()) });
                }
                i = end;
            }
            b'?' => {
                let run = bytes[i..].iter().take_while(|c| **c == b'?').count();
                if run >= 2 {
                    i += run;
                    continue;
                }
                out.push(Placeholder { start: i, end: i + 1, name: None });
                i += 1;
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => i = block_comment(bytes, i).unwrap_or(i + 1),
            b'-' if bytes.get(i + 1) == Some(&b'-') && matches!(bytes.get(i + 2), Some(b' ' | b'\t' | b'\x0b' | b'\x0c' | b'\r')) => {
                i = line_end(bytes, i)
            }
            b'#' => i = line_end(bytes, i),
            _ => i += 1,
        }
    }
    out
}

pub enum Kind {
    None,
    Named,
    Positional,
}

pub fn kind(placeholders: &[Placeholder]) -> Result<Kind, DbError> {
    let named = placeholders.iter().any(|p| p.name.is_some());
    let positional = placeholders.iter().any(|p| p.name.is_none());
    match (named, positional) {
        (true, true) => Err(DbError::implementation("HY093", "mixed named and positional parameters")),
        (true, false) => Ok(Kind::Named),
        (false, true) => Ok(Kind::Positional),
        (false, false) => Ok(Kind::None),
    }
}

pub fn rewrite_named(sql: &str, placeholders: &[Placeholder]) -> (String, Vec<String>) {
    let mut out = String::with_capacity(sql.len());
    let mut names = Vec::new();
    let mut last = 0;
    for p in placeholders {
        out.push_str(&sql[last..p.start]);
        out.push('?');
        names.push(p.name.clone().unwrap_or_default());
        last = p.end;
    }
    out.push_str(&sql[last..]);
    (out, names)
}

pub fn emulate(sql: &str, bound: &[Bound], quote: &dyn Fn(&Bound) -> Result<String, DbError>) -> Result<String, DbError> {
    let placeholders = scan_mysql(sql);
    let kind = kind(&placeholders)?;
    let has_params = !bound.is_empty();
    if has_params && placeholders.len() != bound.len() {
        let rescued = !matches!(kind, Kind::Positional)
            && placeholders.len() > bound.len()
            && placeholders.iter().all(|p| find(bound, p, 0, &kind).is_some());
        if !rescued {
            return Err(DbError::implementation("HY093", "number of bound variables does not match number of tokens"));
        }
    }
    if placeholders.is_empty() || !has_params || matches!(kind, Kind::None) {
        return Ok(sql.to_owned());
    }
    let mut out = String::with_capacity(sql.len() + 16 * placeholders.len());
    let mut last = 0;
    for (bindno, p) in placeholders.iter().enumerate() {
        let param = find(bound, p, bindno, &kind)
            .ok_or_else(|| DbError::implementation("HY093", "parameter was not defined"))?;
        out.push_str(&sql[last..p.start]);
        out.push_str(&quote(param)?);
        last = p.end;
    }
    out.push_str(&sql[last..]);
    Ok(out)
}

fn find<'a>(bound: &'a [Bound], p: &Placeholder, bindno: usize, kind: &Kind) -> Option<&'a Bound> {
    match kind {
        Kind::Positional => bound.iter().find(|b| b.key == ParamKey::Pos(bindno)),
        _ => bound.iter().find(|b| matches!(&b.key, ParamKey::Name(n) if Some(n) == p.name.as_ref())),
    }
}
