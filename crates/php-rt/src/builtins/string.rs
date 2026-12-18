use super::args::Args;
use super::util::{false_or_int, find_bytes, str_value};
use crate::{Error, Result, Value};

pub fn strlen(args: &[Value]) -> Result<Value> {
    Ok(Value::Int(Args::checked("strlen", args)?.string(0, "string")?.len() as i64))
}

pub fn strtolower(args: &[Value]) -> Result<Value> {
    Ok(Value::Str(Args::checked("strtolower", args)?.string(0, "string")?.to_ascii_lowercase()))
}

pub fn strtoupper(args: &[Value]) -> Result<Value> {
    Ok(Value::Str(Args::checked("strtoupper", args)?.string(0, "string")?.to_ascii_uppercase()))
}

pub fn ucfirst(args: &[Value]) -> Result<Value> {
    let mut bytes = Args::checked("ucfirst", args)?.string(0, "string")?.into_bytes();
    if let Some(first) = bytes.first_mut() {
        first.make_ascii_uppercase();
    }
    Ok(str_value(bytes))
}

pub fn lcfirst(args: &[Value]) -> Result<Value> {
    let mut bytes = Args::checked("lcfirst", args)?.string(0, "string")?.into_bytes();
    if let Some(first) = bytes.first_mut() {
        first.make_ascii_lowercase();
    }
    Ok(str_value(bytes))
}

pub fn ucwords(args: &[Value]) -> Result<Value> {
    let a = Args::checked("ucwords", args)?;
    let mut bytes = a.string(0, "string")?.into_bytes();
    let delimiters = a.string_or(1, "separators", " \t\r\n\x0c\x0b")?.into_bytes();
    let mut at_word_start = true;
    for byte in bytes.iter_mut() {
        if at_word_start {
            byte.make_ascii_uppercase();
        }
        at_word_start = delimiters.contains(byte);
    }
    Ok(str_value(bytes))
}

pub(super) fn character_mask(list: &[u8]) -> [bool; 256] {
    let mut mask = [false; 256];
    let mut i = 0;
    while i < list.len() {
        let is_range = i + 3 < list.len() && list[i + 1] == b'.' && list[i + 2] == b'.' && list[i + 3] >= list[i];
        if is_range {
            for b in list[i]..=list[i + 3] {
                mask[b as usize] = true;
            }
            i += 4;
        } else {
            mask[list[i] as usize] = true;
            i += 1;
        }
    }
    mask
}

fn trim_with(name: &'static str, args: &[Value], left: bool, right: bool) -> Result<Value> {
    let a = Args::checked(name, args)?;
    let text = a.string(0, "string")?.into_bytes();
    let mask = character_mask(a.string_or(1, "characters", " \n\r\t\x0b\0")?.as_bytes());
    let mut start = 0;
    let mut end = text.len();
    while left && start < end && mask[text[start] as usize] {
        start += 1;
    }
    while right && end > start && mask[text[end - 1] as usize] {
        end -= 1;
    }
    Ok(str_value(text[start..end].to_vec()))
}

pub fn trim(args: &[Value]) -> Result<Value> {
    trim_with("trim", args, true, true)
}

pub fn ltrim(args: &[Value]) -> Result<Value> {
    trim_with("ltrim", args, true, false)
}

pub fn rtrim(args: &[Value]) -> Result<Value> {
    trim_with("rtrim", args, false, true)
}

pub fn chop(args: &[Value]) -> Result<Value> {
    trim_with("chop", args, false, true)
}

pub fn substr_range(len: usize, offset: i64, length: Option<i64>) -> (usize, usize) {
    let len = len as i64;
    let start = if offset < 0 { (len + offset).max(0) } else { offset.min(len) };
    let available = len - start;
    let take = match length {
        None => available,
        Some(l) if l < 0 => (available + l).max(0),
        Some(l) => l.min(available),
    };
    (start as usize, (start + take) as usize)
}

pub fn substr(args: &[Value]) -> Result<Value> {
    let a = Args::checked("substr", args)?;
    let text = a.string(0, "string")?.into_bytes();
    let (start, end) = substr_range(text.len(), a.int(1, "offset")?, a.opt_int(2, "length")?);
    Ok(str_value(text[start..end].to_vec()))
}

pub fn str_repeat(args: &[Value]) -> Result<Value> {
    let a = Args::checked("str_repeat", args)?;
    let text = a.string(0, "string")?;
    let times = a.int(1, "times")?;
    if times < 0 {
        return Err(Error::of("ValueError", "str_repeat(): Argument #2 ($times) must be greater than or equal to 0"));
    }
    Ok(Value::Str(text.repeat(times as usize)))
}

pub fn str_contains(args: &[Value]) -> Result<Value> {
    let a = Args::checked("str_contains", args)?;
    let (h, n) = (a.string(0, "haystack")?, a.string(1, "needle")?);
    Ok(Value::Bool(h.contains(&n)))
}

pub fn str_starts_with(args: &[Value]) -> Result<Value> {
    let a = Args::checked("str_starts_with", args)?;
    let (h, n) = (a.string(0, "haystack")?, a.string(1, "needle")?);
    Ok(Value::Bool(h.starts_with(&n)))
}

pub fn str_ends_with(args: &[Value]) -> Result<Value> {
    let a = Args::checked("str_ends_with", args)?;
    let (h, n) = (a.string(0, "haystack")?, a.string(1, "needle")?);
    Ok(Value::Bool(h.ends_with(&n)))
}

fn offset_error(func: &str) -> Error {
    Error::of("ValueError", format!("{func}(): Argument #3 ($offset) must be contained in argument #1 ($haystack)"))
}

fn resolve_offset(func: &str, offset: i64, len: usize) -> Result<usize> {
    let resolved = if offset < 0 { len as i64 + offset } else { offset };
    if resolved < 0 || resolved > len as i64 {
        return Err(offset_error(func));
    }
    Ok(resolved as usize)
}

fn position_of(name: &'static str, args: &[Value], fold_case: bool) -> Result<Value> {
    let a = Args::checked(name, args)?;
    let (mut haystack, mut needle) = (a.string(0, "haystack")?.into_bytes(), a.string(1, "needle")?.into_bytes());
    let from = resolve_offset(name, a.int(2, "offset")?, haystack.len())?;
    if fold_case {
        haystack.make_ascii_lowercase();
        needle.make_ascii_lowercase();
    }
    Ok(false_or_int(find_bytes(&haystack, &needle, from)))
}

pub fn strpos(args: &[Value]) -> Result<Value> {
    position_of("strpos", args, false)
}

pub fn stripos(args: &[Value]) -> Result<Value> {
    position_of("stripos", args, true)
}

fn last_position(name: &'static str, args: &[Value], fold_case: bool) -> Result<Value> {
    let a = Args::checked(name, args)?;
    let (mut haystack, mut needle) = (a.string(0, "haystack")?.into_bytes(), a.string(1, "needle")?.into_bytes());
    let offset = a.int(2, "offset")?;
    let len = haystack.len();
    resolve_offset(name, offset, len)?;
    if fold_case {
        haystack.make_ascii_lowercase();
        needle.make_ascii_lowercase();
    }
    let (from, until) = if offset >= 0 {
        (offset as usize, len)
    } else if ((-offset) as usize) < needle.len() {
        (0, len)
    } else {
        (0, (len as i64 + offset) as usize + needle.len())
    };
    let window = &haystack[from..until.min(len).max(from)];
    let found = if needle.is_empty() {
        Some(window.len())
    } else {
        window.windows(needle.len()).rposition(|w| w == needle.as_slice())
    };
    Ok(false_or_int(found.map(|p| p + from)))
}

pub fn strrpos(args: &[Value]) -> Result<Value> {
    last_position("strrpos", args, false)
}

pub fn strripos(args: &[Value]) -> Result<Value> {
    last_position("strripos", args, true)
}

pub fn str_pad(args: &[Value]) -> Result<Value> {
    let a = Args::checked("str_pad", args)?;
    let text = a.string(0, "string")?.into_bytes();
    let length = a.int(1, "length")?;
    let pad = a.string_or(2, "pad_string", " ")?.into_bytes();
    let kind = a.int_or(3, "pad_type", 1)?;
    if pad.is_empty() {
        return Err(Error::of("ValueError", "str_pad(): Argument #3 ($pad_string) must not be empty"));
    }
    if !(0..=2).contains(&kind) {
        return Err(Error::of(
            "ValueError",
            "str_pad(): Argument #4 ($pad_type) must be STR_PAD_LEFT, STR_PAD_RIGHT, or STR_PAD_BOTH",
        ));
    }
    if length < 0 || length as usize <= text.len() {
        return Ok(str_value(text));
    }
    let total = length as usize - text.len();
    let left = match kind {
        0 => total,
        2 => total / 2,
        _ => 0,
    };
    let fill = |n: usize| pad.iter().cycle().take(n).copied().collect::<Vec<u8>>();
    let mut out = fill(left);
    out.extend_from_slice(&text);
    out.extend(fill(total - left));
    Ok(str_value(out))
}

pub fn str_split(args: &[Value]) -> Result<Value> {
    let a = Args::checked("str_split", args)?;
    let text = a.string(0, "string")?.into_bytes();
    let size = a.int_or(1, "length", 1)?;
    if size < 1 {
        return Err(Error::of("ValueError", "str_split(): Argument #2 ($length) must be greater than 0"));
    }
    let chunks: Vec<Value> = text.chunks(size as usize).map(|c| str_value(c.to_vec())).collect();
    Ok(Value::from(chunks))
}

fn implode_parts(array: &crate::Array) -> Result<Vec<String>> {
    array.values().map(Value::try_to_string).collect()
}

pub fn implode(args: &[Value]) -> Result<Value> {
    let a = Args::checked("implode", args)?;
    let (separator, array) = match (args.first(), args.get(1)) {
        (Some(Value::Array(list)), None | Some(Value::Null)) => (String::new(), list.clone()),
        (Some(Value::Array(_)), Some(_)) => {
            return Err(Error::type_error("implode(): Argument #1 ($separator) must be of type string, array given"));
        }
        (Some(_), Some(Value::Array(list))) => (a.string(0, "separator")?, list.clone()),
        (Some(_), Some(other)) => {
            return Err(Error::type_error(format!(
                "implode(): Argument #2 ($array) must be of type ?array, {} given",
                super::args::given_name(other)
            )));
        }
        (Some(_), None) => {
            return Err(Error::type_error(
                "implode(): If argument #1 ($separator) is of type string, argument #2 ($array) must be of type array, null given",
            ));
        }
        (None, _) => return Err(Error::of("ArgumentCountError", "implode() expects at least 1 argument, 0 given")),
    };
    Ok(Value::Str(implode_parts(&array)?.join(&separator)))
}

pub fn join(args: &[Value]) -> Result<Value> {
    implode(args)
}

pub fn explode(args: &[Value]) -> Result<Value> {
    let a = Args::checked("explode", args)?;
    let separator = a.string(0, "separator")?;
    let text = a.string(1, "string")?;
    let limit = a.int_or(2, "limit", i64::MAX)?;
    if separator.is_empty() {
        return Err(Error::of("ValueError", "explode(): Argument #1 ($separator) must not be empty"));
    }
    let mut parts: Vec<String> = if limit > 1 {
        text.splitn(usize::try_from(limit).unwrap_or(usize::MAX), separator.as_str()).map(String::from).collect()
    } else if limit < 0 || limit == i64::MAX {
        text.split(separator.as_str()).map(String::from).collect()
    } else {
        vec![text.clone()]
    };
    if limit < 0 {
        let drop = limit.unsigned_abs() as usize;
        parts.truncate(parts.len().saturating_sub(drop));
    }
    Ok(Value::from(parts))
}

pub fn strrev(args: &[Value]) -> Result<Value> {
    let mut bytes = Args::checked("strrev", args)?.string(0, "string")?.into_bytes();
    bytes.reverse();
    Ok(str_value(bytes))
}

fn byte_difference(x: &[u8], y: &[u8]) -> i64 {
    match x.iter().zip(y).find(|(p, q)| p != q) {
        Some((p, q)) => i64::from(*p) - i64::from(*q),
        None => (x.len() as i64 - y.len() as i64).signum(),
    }
}

pub fn strcmp(args: &[Value]) -> Result<Value> {
    let a = Args::checked("strcmp", args)?;
    let (x, y) = (a.string(0, "string1")?, a.string(1, "string2")?);
    Ok(Value::Int(byte_difference(x.as_bytes(), y.as_bytes())))
}

pub fn strcasecmp(args: &[Value]) -> Result<Value> {
    let a = Args::checked("strcasecmp", args)?;
    let (x, y) = (a.string(0, "string1")?, a.string(1, "string2")?);
    Ok(Value::Int(byte_difference(x.to_ascii_lowercase().as_bytes(), y.to_ascii_lowercase().as_bytes())))
}

pub fn addslashes(args: &[Value]) -> Result<Value> {
    let text = Args::checked("addslashes", args)?.string(0, "string")?;
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\'' | '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            '\0' => out.push_str("\\0"),
            other => out.push(other),
        }
    }
    Ok(Value::Str(out))
}

pub fn nl2br(args: &[Value]) -> Result<Value> {
    let a = Args::checked("nl2br", args)?;
    let text = a.string(0, "string")?.into_bytes();
    let tag: &[u8] = if a.bool_or(1, "use_xhtml", true)? { b"<br />" } else { b"<br>" };
    let mut out = Vec::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        let c = text[i];
        if c == b'\r' || c == b'\n' {
            out.extend_from_slice(tag);
            out.push(c);
            let paired = i + 1 < text.len() && (text[i + 1] == b'\r' || text[i + 1] == b'\n') && text[i + 1] != c;
            if paired {
                out.push(text[i + 1]);
                i += 1;
            }
        } else {
            out.push(c);
        }
        i += 1;
    }
    Ok(str_value(out))
}

pub fn wordwrap(args: &[Value]) -> Result<Value> {
    let a = Args::checked("wordwrap", args)?;
    let text = a.string(0, "string")?.into_bytes();
    let width = a.int_or(1, "width", 75)?;
    let separator = a.string_or(2, "break", "\n")?.into_bytes();
    let cut = a.bool_or(3, "cut_long_words", false)?;
    if separator.is_empty() {
        return Err(Error::of("ValueError", "wordwrap(): Argument #3 ($break) must not be empty"));
    }
    if width == 0 && cut {
        return Err(Error::of(
            "ValueError",
            "wordwrap(): Argument #4 ($cut_long_words) cannot be true when argument #2 ($width) is 0",
        ));
    }
    Ok(str_value(wrap_bytes(&text, width, &separator, cut)))
}

fn wrap_bytes(text: &[u8], width: i64, separator: &[u8], cut: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() + 16);
    let (mut line_start, mut last_space) = (0usize, 0usize);
    let mut current = 0usize;
    let width = width.max(0) as usize;
    let long_enough = |current: usize, start: usize| current - start >= width;
    while current < text.len() {
        let at_break = text[current] == separator[0]
            && current + separator.len() < text.len()
            && &text[current..current + separator.len()] == separator;
        if at_break {
            out.extend_from_slice(&text[line_start..current + separator.len()]);
            current += separator.len() - 1;
            line_start = current + 1;
            last_space = line_start;
        } else if text[current] == b' ' {
            if long_enough(current, line_start) {
                out.extend_from_slice(&text[line_start..current]);
                out.extend_from_slice(separator);
                line_start = current + 1;
            }
            last_space = current;
        } else if long_enough(current, line_start) && cut && line_start >= last_space {
            out.extend_from_slice(&text[line_start..current]);
            out.extend_from_slice(separator);
            line_start = current;
            last_space = current;
        } else if long_enough(current, line_start) && line_start < last_space {
            out.extend_from_slice(&text[line_start..last_space]);
            out.extend_from_slice(separator);
            last_space += 1;
            line_start = last_space;
        }
        current += 1;
    }
    if line_start != current {
        out.extend_from_slice(&text[line_start..current]);
    }
    out
}
