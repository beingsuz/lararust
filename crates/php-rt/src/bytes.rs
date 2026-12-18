use std::borrow::Cow;
use std::cmp::Ordering;

const BASE: u32 = 0xF780;

fn escape(byte: u8) -> char {
    if byte < 0x80 {
        return byte as char;
    }
    char::from_u32(BASE + u32::from(byte - 0x80)).unwrap_or(char::REPLACEMENT_CHARACTER)
}

pub fn escaped_byte(c: char) -> Option<u8> {
    let code = c as u32;
    (BASE..BASE + 0x80).contains(&code).then(|| (code - BASE + 0x80) as u8)
}

fn is_escape_at(bytes: &[u8], i: usize) -> bool {
    bytes[i] == 0xEF && matches!(bytes.get(i + 1), Some(0x9E | 0x9F))
}

pub fn has_escapes(s: &str) -> bool {
    let bytes = s.as_bytes();
    let mut from = 0;
    while let Some(p) = bytes[from..].iter().position(|b| *b == 0xEF) {
        let i = from + p;
        if is_escape_at(bytes, i) {
            return true;
        }
        from = i + 1;
    }
    false
}

fn escape_count(s: &str) -> usize {
    if !has_escapes(s) {
        return 0;
    }
    s.chars().filter(|c| escaped_byte(*c).is_some()).count()
}

pub fn from_bytes(bytes: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(bytes)
        && !has_escapes(s)
    {
        return s.to_owned();
    }
    encode(bytes)
}

pub fn from_vec(bytes: Vec<u8>) -> String {
    match String::from_utf8(bytes) {
        Ok(s) if !has_escapes(&s) => s,
        Ok(s) => encode(s.as_bytes()),
        Err(e) => encode(e.as_bytes()),
    }
}

fn encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() + bytes.len() / 2);
    for chunk in bytes.utf8_chunks() {
        for c in chunk.valid().chars() {
            if escaped_byte(c).is_some() {
                let mut buf = [0; 4];
                out.extend(c.encode_utf8(&mut buf).bytes().map(escape));
            } else {
                out.push(c);
            }
        }
        out.extend(chunk.invalid().iter().map(|b| escape(*b)));
    }
    out
}

pub fn to_bytes(s: &str) -> Cow<'_, [u8]> {
    if !has_escapes(s) {
        return Cow::Borrowed(s.as_bytes());
    }
    let mut out = Vec::with_capacity(s.len());
    for c in s.chars() {
        match escaped_byte(c) {
            Some(b) => out.push(b),
            None => {
                let mut buf = [0; 4];
                out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            }
        }
    }
    Cow::Owned(out)
}

pub fn into_bytes(s: String) -> Vec<u8> {
    match to_bytes(&s) {
        Cow::Borrowed(_) => s.into_bytes(),
        Cow::Owned(v) => v,
    }
}

pub fn byte_len(s: &str) -> usize {
    s.len() - 2 * escape_count(s)
}

pub fn is_utf8(s: &str) -> bool {
    !has_escapes(s)
}

pub fn slice(s: &str, start: usize, end: usize) -> String {
    if !has_escapes(s) {
        if let Some(part) = s.get(start..end) {
            return part.to_owned();
        }
        return from_bytes(&s.as_bytes()[start.min(s.len())..end.min(s.len())]);
    }
    let bytes = to_bytes(s);
    from_bytes(&bytes[start.min(bytes.len())..end.min(bytes.len())])
}

pub fn eq(a: &str, b: &str) -> bool {
    a == b || (has_escapes(a) || has_escapes(b)) && to_bytes(a) == to_bytes(b)
}

pub fn compare(a: &str, b: &str) -> Ordering {
    to_bytes(a).cmp(&to_bytes(b))
}

pub fn normalize(s: String) -> String {
    if has_escapes(&s) { from_bytes(&to_bytes(&s)) } else { s }
}

pub fn push(dst: &mut String, src: &str) {
    let tail = trailing_escapes(dst);
    let head = leading_escapes(src);
    if tail == dst.len() || head == 0 {
        dst.push_str(src);
        return;
    }
    let mut joined = to_bytes(&dst[tail..]).into_owned();
    joined.extend_from_slice(&to_bytes(&src[..head]));
    dst.truncate(tail);
    dst.push_str(&from_bytes(&joined));
    dst.push_str(&src[head..]);
}

pub fn concat(a: &str, b: &str) -> String {
    let mut out = String::with_capacity(a.len() + b.len());
    out.push_str(a);
    push(&mut out, b);
    out
}

fn trailing_escapes(s: &str) -> usize {
    let mut start = s.len();
    for (i, c) in s.char_indices().rev().take(3) {
        if escaped_byte(c).is_none() {
            break;
        }
        start = i;
    }
    start
}

fn leading_escapes(s: &str) -> usize {
    let mut end = 0;
    for (i, c) in s.char_indices().take(3) {
        if escaped_byte(c).is_none() {
            break;
        }
        end = i + c.len_utf8();
    }
    end
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_every_byte_pair() {
        for a in 0..=255u8 {
            for b in 0..=255u8 {
                let raw = [a, b, 0x80, b'x'];
                let s = from_bytes(&raw);
                assert_eq!(&*to_bytes(&s), &raw);
                assert_eq!(byte_len(&s), 4);
            }
        }
    }

    #[test]
    fn escapes_private_use_sequences() {
        let raw = "\u{F7A9}ok".as_bytes();
        let s = from_bytes(raw);
        assert_eq!(&*to_bytes(&s), raw);
        assert_eq!(byte_len(&s), raw.len());
    }

    #[test]
    fn concat_rejoins_split_sequences() {
        let euro = "€".as_bytes();
        let left = from_bytes(&euro[..1]);
        let right = from_bytes(&euro[1..]);
        assert_eq!(concat(&left, &right), "€");
        let mut s = from_bytes(&euro[..2]);
        push(&mut s, &from_bytes(&euro[2..]));
        assert_eq!(s, "€");
        assert_eq!(concat("a", "b"), "ab");
        assert!(eq(&from_bytes(&[0xC3]), &from_bytes(&[0xC3])));
    }
}
