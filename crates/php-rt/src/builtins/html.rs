use super::args::Args;
use super::util::str_value;
use crate::{Result, Value};

const QUOTE_DOUBLE: i64 = 2;
const QUOTE_SINGLE: i64 = 1;
const ENT_IGNORE: i64 = 4;
const ENT_SUBSTITUTE: i64 = 8;
const DOCTYPE_MASK: i64 = 48;
pub(super) const DEFAULT_FLAGS: i64 = 11;

const HTML401_ENTITIES: &str = "quot amp lt gt nbsp iexcl cent pound curren yen brvbar sect uml copy ordf laquo not shy reg macr deg plusmn sup2 sup3 acute micro para middot cedil sup1 ordm raquo frac14 frac12 frac34 iquest Agrave Aacute Acirc Atilde Auml Aring AElig Ccedil Egrave Eacute Ecirc Euml Igrave Iacute Icirc Iuml ETH Ntilde Ograve Oacute Ocirc Otilde Ouml times Oslash Ugrave Uacute Ucirc Uuml Yacute THORN szlig agrave aacute acirc atilde auml aring aelig ccedil egrave eacute ecirc euml igrave iacute icirc iuml eth ntilde ograve oacute ocirc otilde ouml divide oslash ugrave uacute ucirc uuml yacute thorn yuml OElig oelig Scaron scaron Yuml circ tilde ensp emsp thinsp zwnj zwj lrm rlm ndash mdash lsquo rsquo sbquo ldquo rdquo bdquo dagger Dagger permil lsaquo rsaquo euro fnof Alpha Beta Gamma Delta Epsilon Zeta Eta Theta Iota Kappa Lambda Mu Nu Xi Omicron Pi Rho Sigma Tau Upsilon Phi Chi Psi Omega alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi omicron pi rho sigmaf sigma tau upsilon phi chi psi omega thetasym upsih piv bull hellip prime Prime oline frasl weierp image real trade alefsym larr uarr rarr darr harr crarr lArr uArr rArr dArr hArr forall part exist empty nabla isin notin ni prod sum minus lowast radic prop infin ang and or cap cup int there4 sim cong asymp ne equiv le ge sub sup nsub sube supe oplus otimes perp sdot lceil rceil lfloor rfloor lang rang loz spades clubs hearts diams";

fn known_entity(name: &[u8], flags: i64) -> bool {
    let doctype = flags & DOCTYPE_MASK;
    if doctype == 48 {
        return true;
    }
    let name = String::from_utf8_lossy(name);
    if name == "apos" {
        return doctype != 0;
    }
    if doctype == 16 {
        return matches!(name.as_ref(), "amp" | "lt" | "gt" | "quot");
    }
    HTML401_ENTITIES.split(' ').any(|known| known == name)
}

fn entity_length(rest: &[u8], flags: i64) -> Option<usize> {
    let body = rest.strip_prefix(b"&")?;
    let end = body.iter().position(|b| *b == b';')?;
    let name = &body[..end];
    let valid = match name {
        [b'#', b'x' | b'X', digits @ ..] => !digits.is_empty() && digits.iter().all(u8::is_ascii_hexdigit),
        [b'#', digits @ ..] => !digits.is_empty() && digits.iter().all(u8::is_ascii_digit),
        [first, others @ ..] => {
            first.is_ascii_alphabetic() && others.iter().all(u8::is_ascii_alphanumeric) && known_entity(name, flags)
        }
        [] => false,
    };
    valid.then_some(end + 2)
}

fn single_quote_entity(flags: i64) -> &'static str {
    if flags & DOCTYPE_MASK == 0 { "&#039;" } else { "&apos;" }
}

pub(super) fn escape_html(text: &str, flags: i64, double_encode: bool) -> String {
    if !crate::bytes::is_utf8(text) {
        let Some(clean) = valid_utf8(text, flags) else { return String::new() };
        return crate::bytes::from_bytes(escape_valid(&clean, flags, double_encode).as_bytes());
    }
    escape_valid(text, flags, double_encode)
}

fn escape_valid(text: &str, flags: i64, double_encode: bool) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        let c = bytes[i];
        match c {
            b'&' => match (double_encode, entity_length(&bytes[i..], flags)) {
                (false, Some(len)) => {
                    out.push_str(&text[i..i + len]);
                    i += len;
                    continue;
                }
                _ => out.push_str("&amp;"),
            },
            b'<' => out.push_str("&lt;"),
            b'>' => out.push_str("&gt;"),
            b'"' if flags & QUOTE_DOUBLE != 0 => out.push_str("&quot;"),
            b'\'' if flags & QUOTE_SINGLE != 0 => out.push_str(single_quote_entity(flags)),
            _ => {
                let ch = text[i..].chars().next().unwrap_or('\u{fffd}');
                out.push(ch);
                i += ch.len_utf8();
                continue;
            }
        }
        i += 1;
    }
    out
}

fn valid_utf8(text: &str, flags: i64) -> Option<String> {
    let raw = crate::bytes::to_bytes(text);
    let mut out = String::with_capacity(raw.len());
    for chunk in raw.utf8_chunks() {
        out.push_str(chunk.valid());
        if chunk.invalid().is_empty() || flags & ENT_IGNORE != 0 {
            continue;
        }
        if flags & ENT_SUBSTITUTE == 0 {
            return None;
        }
        out.push('\u{fffd}');
    }
    Some(out)
}

pub fn htmlspecialchars(args: &[Value]) -> Result<Value> {
    let a = Args::checked("htmlspecialchars", args)?;
    let text = a.string(0, "string")?;
    let flags = a.int_or(1, "flags", DEFAULT_FLAGS)?;
    let double_encode = a.bool_or(3, "double_encode", true)?;
    Ok(Value::Str(escape_html(&text, flags, double_encode)))
}

fn allowed_tag_names(value: &Value) -> Vec<String> {
    match value {
        Value::Array(list) => list.values().map(|v| v.to_php_string().to_ascii_lowercase()).collect(),
        Value::Null => Vec::new(),
        other => other
            .to_php_string()
            .to_ascii_lowercase()
            .split('<')
            .filter_map(|part| part.split_once('>').map(|(name, _)| name.to_owned()))
            .collect(),
    }
}

fn tag_name(tag: &[u8]) -> String {
    let body = tag.strip_prefix(b"<").unwrap_or(tag);
    let body = body.strip_prefix(b"/").unwrap_or(body);
    let end = body.iter().position(|b| b.is_ascii_whitespace() || *b == b'/' || *b == b'>').unwrap_or(body.len());
    String::from_utf8_lossy(&body[..end]).to_ascii_lowercase()
}

fn skip_until(bytes: &[u8], from: usize, terminator: &[u8]) -> usize {
    match super::util::find_bytes(bytes, terminator, from) {
        Some(at) => at + terminator.len(),
        None => bytes.len(),
    }
}

fn tag_end(bytes: &[u8], start: usize) -> usize {
    let (mut depth, mut quote, mut i) = (0, 0u8, start + 1);
    while i < bytes.len() {
        let c = bytes[i];
        match c {
            b'"' | b'\'' if quote == 0 => quote = c,
            _ if c == quote => quote = 0,
            b'<' if quote == 0 => depth += 1,
            b'>' if quote == 0 && depth > 0 => depth -= 1,
            b'>' if quote == 0 => return i + 1,
            _ => {}
        }
        i += 1;
    }
    bytes.len()
}

pub fn strip_tags(args: &[Value]) -> Result<Value> {
    let a = Args::checked("strip_tags", args)?;
    let bytes = a.bytes(0, "string")?;
    let allowed = allowed_tag_names(&a.value(1));
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            out.push(bytes[i]);
            i += 1;
            continue;
        }
        let next = bytes.get(i + 1).copied();
        if bytes[i..].starts_with(b"<!--") {
            i = skip_until(&bytes, i + 4, b"-->");
        } else if next == Some(b'?') {
            i = skip_until(&bytes, i + 2, b"?>");
        } else if next.is_some_and(|c| c.is_ascii_whitespace()) {
            out.push(b'<');
            i += 1;
        } else {
            let end = tag_end(&bytes, i);
            if allowed.contains(&tag_name(&bytes[i..end])) {
                out.extend_from_slice(&bytes[i..end]);
            }
            i = end;
        }
    }
    Ok(str_value(out))
}

fn decode_entities(text: &str, flags: i64, named: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let Some(end) = rest.find(';').filter(|e| *e <= 33) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let name = &rest[1..end];
        let decoded = decode_entity(name, flags, named);
        match decoded {
            Some(ch) => {
                out.push(ch);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn decode_entity(name: &str, flags: i64, named: bool) -> Option<char> {
    let ch = if let Some(number) = name.strip_prefix('#') {
        if !named && !matches!(number, "039" | "39" | "x27" | "X27" | "034" | "34" | "x22" | "X22") {
            return None;
        }
        let code = match number.strip_prefix(['x', 'X']) {
            Some(hex) if !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit()) => u32::from_str_radix(hex, 16).ok()?,
            None if !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) => number.parse().ok()?,
            _ => return None,
        };
        let allowed = matches!(code, 0x09 | 0x0a | 0x0d | 0x20..=0x7e | 0xa0..=0xd7ff | 0xe000..=0x10ffff)
            && !matches!(code, 0xfffe | 0xffff);
        if !allowed {
            return None;
        }
        char::from_u32(code)?
    } else if name == "amp" {
        '&'
    } else if name == "lt" || name == "gt" {
        if name == "lt" { '<' } else { '>' }
    } else if name == "quot" {
        '"'
    } else if name == "apos" {
        if flags & DOCTYPE_MASK == 0 {
            return None;
        }
        '\''
    } else if named {
        super::html_table::ENTITIES.iter().find(|(n, _)| *n == name).and_then(|(_, c)| char::from_u32(*c))?
    } else {
        return None;
    };
    match ch {
        '"' if flags & QUOTE_DOUBLE == 0 => None,
        '\'' if flags & QUOTE_SINGLE == 0 => None,
        _ => Some(ch),
    }
}

pub fn html_entity_decode(args: &[Value]) -> Result<Value> {
    let a = Args::checked("html_entity_decode", args)?;
    let text = a.string(0, "string")?;
    let flags = a.int_or(1, "flags", DEFAULT_FLAGS)?;
    Ok(Value::Str(decode_entities(&text, flags, true)))
}

pub fn htmlspecialchars_decode(args: &[Value]) -> Result<Value> {
    let a = Args::checked("htmlspecialchars_decode", args)?;
    let text = a.string(0, "string")?;
    let flags = a.int_or(1, "flags", DEFAULT_FLAGS)?;
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let special = ["&amp;", "&lt;", "&gt;", "&quot;", "&#039;", "&#39;", "&#x27;", "&apos;"].iter().find(|s| rest.starts_with(**s));
        match special {
            Some(entity) => match decode_entity(&entity[1..entity.len() - 1], flags, false) {
                Some(ch) => {
                    out.push(ch);
                    rest = &rest[entity.len()..];
                }
                None => {
                    out.push('&');
                    rest = &rest[1..];
                }
            },
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    Ok(Value::Str(out))
}
