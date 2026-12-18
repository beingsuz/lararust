use std::collections::HashMap;

use super::support::{arity, bounded_difference, bytes, text, value_error};
use super::array::array_value;
use super::string::{character_mask, substr_range};
use super::util::find_bytes;
use crate::{Array, Error, Key, Result, Value};

fn octal_escape(byte: u8, out: &mut Vec<u8>) {
    out.extend_from_slice(format!("\\{byte:03o}").as_bytes());
}

pub fn addcslashes(args: &[Value]) -> Result<Value> {
    let a = arity("addcslashes", args, 2, 2)?;
    let input = bytes(&a, 0, "string")?;
    let mask = character_mask(&bytes(&a, 1, "characters")?);
    let mut out = Vec::with_capacity(input.len());
    for byte in input {
        if !mask[byte as usize] {
            out.push(byte);
            continue;
        }
        if !(32..=126).contains(&byte) {
            out.push(b'\\');
            match byte {
                7 => out.push(b'a'),
                8 => out.push(b'b'),
                9 => out.push(b't'),
                10 => out.push(b'n'),
                11 => out.push(b'v'),
                12 => out.push(b'f'),
                13 => out.push(b'r'),
                other => {
                    out.pop();
                    octal_escape(other, &mut out);
                }
            }
        } else {
            out.push(b'\\');
            out.push(byte);
        }
    }
    Ok(text(out))
}

pub fn count_chars(args: &[Value]) -> Result<Value> {
    let a = arity("count_chars", args, 1, 2)?;
    let input = bytes(&a, 0, "string")?;
    let mode = a.int_or(1, "mode", 0)?;
    if !(0..=4).contains(&mode) {
        return Err(value_error("count_chars(): Argument #2 ($mode) must be between 0 and 4 (inclusive)"));
    }
    let mut counts = [0i64; 256];
    for byte in &input {
        counts[*byte as usize] += 1;
    }
    if mode >= 3 {
        let wanted = |count: i64| if mode == 3 { count > 0 } else { count == 0 };
        let out: Vec<u8> = (0..=255u8).filter(|b| wanted(counts[*b as usize])).collect();
        return Ok(text(out));
    }
    let mut out = Array::new();
    for (byte, count) in counts.iter().enumerate() {
        let keep = match mode {
            0 => true,
            1 => *count > 0,
            _ => *count == 0,
        };
        if keep {
            out.insert_key(Key::Int(byte as i64), Value::Int(*count));
        }
    }
    Ok(array_value(out))
}

pub fn htmlentities(args: &[Value]) -> Result<Value> {
    let a = arity("htmlentities", args, 1, 4)?;
    let input = a.string(0, "string")?;
    let flags = a.int_or(1, "flags", super::html::DEFAULT_FLAGS)?;
    let double_encode = a.bool_or(3, "double_encode", true)?;
    let escaped = super::html::escape_html(&input, flags, double_encode);
    let mut out = String::with_capacity(escaped.len());
    for ch in escaped.chars() {
        let named = (ch as u32 >= 160)
            .then(|| super::html_table::ENTITIES.iter().find(|(_, code)| *code == ch as u32))
            .flatten();
        match named {
            Some((name, _)) => {
                out.push('&');
                out.push_str(name);
                out.push(';');
            }
            None => out.push(ch),
        }
    }
    Ok(Value::Str(out))
}

pub fn ip2long(args: &[Value]) -> Result<Value> {
    let a = arity("ip2long", args, 1, 1)?;
    Ok(match a.string(0, "ip")?.parse::<std::net::Ipv4Addr>() {
        Ok(ip) => Value::Int(i64::from(u32::from(ip))),
        Err(_) => Value::Bool(false),
    })
}

pub fn long2ip(args: &[Value]) -> Result<Value> {
    let a = arity("long2ip", args, 1, 1)?;
    Ok(Value::Str(std::net::Ipv4Addr::from(a.int(0, "ip")? as u32).to_string()))
}

pub fn levenshtein(args: &[Value]) -> Result<Value> {
    let a = arity("levenshtein", args, 2, 5)?;
    let (s1, s2) = (bytes(&a, 0, "string1")?, bytes(&a, 1, "string2")?);
    let insert = a.int_or(2, "insertion_cost", 1)?;
    let replace = a.int_or(3, "replacement_cost", 1)?;
    let delete = a.int_or(4, "deletion_cost", 1)?;
    if s1.is_empty() {
        return Ok(Value::Int(s2.len() as i64 * insert));
    }
    if s2.is_empty() {
        return Ok(Value::Int(s1.len() as i64 * delete));
    }
    let mut previous: Vec<i64> = (0..=s2.len() as i64).map(|i| i * insert).collect();
    let mut current = vec![0i64; s2.len() + 1];
    for &c1 in &s1 {
        current[0] = previous[0] + delete;
        for (i2, &c2) in s2.iter().enumerate() {
            let mut best = previous[i2] + i64::from(c1 != c2) * replace;
            best = best.min(previous[i2 + 1] + delete);
            best = best.min(current[i2] + insert);
            current[i2 + 1] = best;
        }
        std::mem::swap(&mut previous, &mut current);
    }
    Ok(Value::Int(previous[s2.len()]))
}

fn known_encoding(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "utf-8" | "utf8" | "ascii" | "us-ascii" | "iso-8859-1" | "latin1" | "windows-1252" | "cp1252" | "8bit" | "binary" | "pass" | "auto"
    )
}

fn check_encoding(func: &str, position: usize, value: Option<&Value>) -> Result<()> {
    match value {
        None | Some(Value::Null) => Ok(()),
        Some(v) => {
            let name = v.to_php_string();
            if known_encoding(&name) {
                Ok(())
            } else {
                Err(value_error(format!("{func}(): Argument #{position} ($encoding) must be a valid encoding, \"{name}\" given")))
            }
        }
    }
}

fn is_continuation(byte: u8) -> bool {
    byte & 0xC0 == 0x80
}

pub fn mb_strcut(args: &[Value]) -> Result<Value> {
    let a = arity("mb_strcut", args, 2, 4)?;
    let input = bytes(&a, 0, "string")?;
    let mut from = a.int(1, "start")?;
    let mut length = a.opt_int(2, "length")?;
    check_encoding("mb_strcut", 4, a.get(3))?;
    let total = input.len() as i64;
    if from < 0 {
        from = (total + from).max(0);
    }
    if from > total {
        return Ok(Value::Str(String::new()));
    }
    let mut take = length.take().unwrap_or(total);
    if take < 0 {
        take = (total - from + take).max(0);
    }
    if take > total - from {
        take = total - from;
    }
    let mut start = from as usize;
    while start > 0 && start < input.len() && is_continuation(input[start]) {
        start -= 1;
    }
    let mut end = (start + take as usize).min(input.len());
    if end < input.len() {
        while end > start && is_continuation(input[end]) {
            end -= 1;
        }
    }
    Ok(text(input[start..end.max(start)].to_vec()))
}

fn char_width(c: char) -> i64 {
    match c as u32 {
        0x1100..=0x115F
        | 0x2329..=0x232A
        | 0x2E80..=0x303E
        | 0x3041..=0x33FF
        | 0x3400..=0x4DBF
        | 0x4E00..=0x9FFF
        | 0xA000..=0xA4CF
        | 0xA960..=0xA97F
        | 0xAC00..=0xD7A3
        | 0xF900..=0xFAFF
        | 0xFE10..=0xFE19
        | 0xFE30..=0xFE6F
        | 0xFF00..=0xFF60
        | 0xFFE0..=0xFFE6
        | 0x1F300..=0x1F64F
        | 0x1F900..=0x1F9FF
        | 0x20000..=0x2FFFD
        | 0x30000..=0x3FFFD => 2,
        _ => 1,
    }
}

fn str_width(s: &str) -> i64 {
    s.chars().map(char_width).sum()
}

pub fn mb_strimwidth(args: &[Value]) -> Result<Value> {
    let a = arity("mb_strimwidth", args, 3, 5)?;
    let input = a.string(0, "string")?;
    let mut from = a.int(1, "start")?;
    let mut width = a.int(2, "width")?;
    let marker = a.string_or(3, "trim_marker", "")?;
    check_encoding("mb_strimwidth", 5, a.get(4))?;
    let full_width = str_width(&input);
    if from < 0 {
        from += full_width;
    }
    if from < 0 || from as usize > input.len() {
        return Err(value_error("mb_strimwidth(): Argument #2 ($start) is out of range"));
    }
    if width < 0 {
        width = full_width + width - from;
    }
    if width < 0 {
        return Err(value_error("mb_strimwidth(): Argument #3 ($width) is out of range"));
    }
    let rest: Vec<char> = input.chars().skip(from as usize).collect();
    let rest_width: i64 = rest.iter().copied().map(char_width).sum();
    if rest_width <= width {
        return Ok(Value::Str(rest.into_iter().collect()));
    }
    let budget = width - str_width(&marker);
    let mut used = 0;
    let mut out = String::new();
    for c in rest {
        used += char_width(c);
        if used > budget {
            break;
        }
        out.push(c);
    }
    out.push_str(&marker);
    Ok(Value::Str(out))
}

pub fn str_word_count(args: &[Value]) -> Result<Value> {
    let a = arity("str_word_count", args, 1, 3)?;
    let input = bytes(&a, 0, "string")?;
    let format = a.int_or(1, "format", 0)?;
    if !(0..=2).contains(&format) {
        return Err(value_error("str_word_count(): Argument #2 ($format) must be a valid format value"));
    }
    let extra = if a.present(2) { character_mask(&bytes(&a, 2, "characters")?) } else { [false; 256] };
    let mut start = 0;
    let mut end = input.len();
    if start < end && ((input[start] == b'\'' && !extra[b'\'' as usize]) || (input[start] == b'-' && !extra[b'-' as usize])) {
        start += 1;
    }
    if end > start && input[end - 1] == b'-' && !extra[b'-' as usize] {
        end -= 1;
    }
    let mut words: Vec<(usize, Vec<u8>)> = Vec::new();
    let mut p = start;
    while p < end {
        let s = p;
        while p < end && (input[p].is_ascii_alphabetic() || extra[input[p] as usize] || input[p] == b'\'' || input[p] == b'-') {
            p += 1;
        }
        if p > s {
            words.push((s, input[s..p].to_vec()));
        } else {
            p += 1;
        }
    }
    Ok(match format {
        0 => Value::Int(words.len() as i64),
        1 => array_value(Array::from_values(words.into_iter().map(|(_, w)| text(w)))),
        _ => array_value(Array::from_pairs(words.into_iter().map(|(at, w)| (Key::Int(at as i64), text(w))))),
    })
}

pub fn strcoll(args: &[Value]) -> Result<Value> {
    let a = arity("strcoll", args, 2, 2)?;
    let (x, y) = (bytes(&a, 0, "string1")?, bytes(&a, 1, "string2")?);
    let at = |s: &[u8], i: usize| i64::from(s.get(i).copied().unwrap_or(0));
    let diff = (0..=x.len().max(y.len())).map(|i| at(&x, i) - at(&y, i)).find(|d| *d != 0).unwrap_or(0);
    Ok(Value::Int(diff))
}

fn span(name: &'static str, args: &[Value], inside: bool) -> Result<Value> {
    let a = arity(name, args, 2, 4)?;
    let input = bytes(&a, 0, "string")?;
    let mut mask = [false; 256];
    for b in bytes(&a, 1, "characters")? {
        mask[b as usize] = true;
    }
    let (start, end) = {
        let offset = a.int_or(2, "offset", 0)?;
        let length = a.opt_int(3, "length")?;
        if offset > input.len() as i64 {
            return Ok(Value::Int(0));
        }
        substr_range(input.len(), offset, length)
    };
    let count = input[start..end].iter().take_while(|b| mask[**b as usize] == inside).count();
    Ok(Value::Int(count as i64))
}

pub fn strspn(args: &[Value]) -> Result<Value> {
    span("strspn", args, true)
}

pub fn strcspn(args: &[Value]) -> Result<Value> {
    span("strcspn", args, false)
}

fn natural_cmp(a: &[u8], b: &[u8], fold: bool) -> i64 {
    if a.is_empty() || b.is_empty() {
        return match a.len().cmp(&b.len()) {
            std::cmp::Ordering::Equal => 0,
            std::cmp::Ordering::Greater => 1,
            std::cmp::Ordering::Less => -1,
        };
    }
    let at = |s: &[u8], i: usize| s.get(i).copied().unwrap_or(0);
    let digit = |s: &[u8], i: usize| s.get(i).is_some_and(u8::is_ascii_digit);
    let (mut i, mut j) = (0usize, 0usize);
    let mut leading = true;
    loop {
        let (mut ca, mut cb) = (at(a, i), at(b, j));
        while leading && ca == b'0' && i + 1 < a.len() && digit(a, i + 1) {
            i += 1;
            ca = at(a, i);
        }
        while leading && cb == b'0' && j + 1 < b.len() && digit(b, j + 1) {
            j += 1;
            cb = at(b, j);
        }
        leading = false;
        while is_c_space(ca) {
            i += 1;
            ca = at(a, i);
        }
        while is_c_space(cb) {
            j += 1;
            cb = at(b, j);
        }
        if ca.is_ascii_digit() && cb.is_ascii_digit() {
            let fractional = ca == b'0' || cb == b'0';
            let result = if fractional {
                compare_left(a, &mut i, b, &mut j)
            } else {
                compare_right(a, &mut i, b, &mut j)
            };
            if result != 0 {
                return result;
            }
            if i >= a.len() && j >= b.len() {
                return 0;
            } else if i >= a.len() {
                return -1;
            } else if j >= b.len() {
                return 1;
            }
            ca = at(a, i);
            cb = at(b, j);
        }
        if fold {
            ca = ca.to_ascii_uppercase();
            cb = cb.to_ascii_uppercase();
        }
        if ca < cb {
            return -1;
        }
        if ca > cb {
            return 1;
        }
        i += 1;
        j += 1;
        if i >= a.len() && j >= b.len() {
            return 0;
        } else if i >= a.len() {
            return -1;
        } else if j >= b.len() {
            return 1;
        }
    }
}

fn is_c_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}

fn compare_right(a: &[u8], i: &mut usize, b: &[u8], j: &mut usize) -> i64 {
    let mut bias = 0;
    loop {
        let da = a.get(*i).is_some_and(u8::is_ascii_digit);
        let db = b.get(*j).is_some_and(u8::is_ascii_digit);
        if !da && !db {
            return bias;
        } else if !da {
            return -1;
        } else if !db {
            return 1;
        } else if a[*i] < b[*j] {
            if bias == 0 {
                bias = -1;
            }
        } else if a[*i] > b[*j] && bias == 0 {
            bias = 1;
        }
        *i += 1;
        *j += 1;
    }
}

fn compare_left(a: &[u8], i: &mut usize, b: &[u8], j: &mut usize) -> i64 {
    loop {
        let da = a.get(*i).is_some_and(u8::is_ascii_digit);
        let db = b.get(*j).is_some_and(u8::is_ascii_digit);
        if !da && !db {
            return 0;
        } else if !da {
            return -1;
        } else if !db {
            return 1;
        } else if a[*i] < b[*j] {
            return -1;
        } else if a[*i] > b[*j] {
            return 1;
        }
        *i += 1;
        *j += 1;
    }
}

pub fn strnatcmp(args: &[Value]) -> Result<Value> {
    let a = arity("strnatcmp", args, 2, 2)?;
    Ok(Value::Int(natural_cmp(&bytes(&a, 0, "string1")?, &bytes(&a, 1, "string2")?, false)))
}

pub fn strnatcasecmp(args: &[Value]) -> Result<Value> {
    let a = arity("strnatcasecmp", args, 2, 2)?;
    Ok(Value::Int(natural_cmp(&bytes(&a, 0, "string1")?, &bytes(&a, 1, "string2")?, true)))
}

fn bounded(name: &'static str, args: &[Value], fold: bool) -> Result<Value> {
    let a = arity(name, args, 3, 3)?;
    let (x, y) = (bytes(&a, 0, "string1")?, bytes(&a, 1, "string2")?);
    let length = a.int(2, "length")?;
    if length < 0 {
        return Err(value_error(format!("{name}(): Argument #3 ($length) must be greater than or equal to 0")));
    }
    Ok(Value::Int(bounded_difference(&x, &y, length as usize, fold)))
}

pub fn strncmp(args: &[Value]) -> Result<Value> {
    bounded("strncmp", args, false)
}

pub fn strncasecmp(args: &[Value]) -> Result<Value> {
    bounded("strncasecmp", args, true)
}

pub fn strpbrk(args: &[Value]) -> Result<Value> {
    let a = arity("strpbrk", args, 2, 2)?;
    let input = bytes(&a, 0, "string")?;
    let set = bytes(&a, 1, "characters")?;
    if set.is_empty() {
        return Err(value_error("strpbrk(): Argument #2 ($characters) must be a non-empty string"));
    }
    Ok(match input.iter().position(|b| set.contains(b)) {
        Some(at) => text(input[at..].to_vec()),
        None => Value::Bool(false),
    })
}

pub fn strrchr(args: &[Value]) -> Result<Value> {
    let a = arity("strrchr", args, 2, 2)?;
    let haystack = bytes(&a, 0, "haystack")?;
    let needle = bytes(&a, 1, "needle")?;
    let target = needle.first().copied().unwrap_or(0);
    Ok(match haystack.iter().rposition(|b| *b == target) {
        Some(at) => text(haystack[at..].to_vec()),
        None => Value::Bool(false),
    })
}

fn strstr_with(name: &'static str, args: &[Value], fold: bool) -> Result<Value> {
    let a = arity(name, args, 2, 3)?;
    let haystack = bytes(&a, 0, "haystack")?;
    let needle = bytes(&a, 1, "needle")?;
    let before = a.bool_or(2, "before_needle", false)?;
    let found = if fold {
        find_bytes(&haystack.to_ascii_lowercase(), &needle.to_ascii_lowercase(), 0)
    } else {
        find_bytes(&haystack, &needle, 0)
    };
    Ok(match found {
        Some(at) if before => text(haystack[..at].to_vec()),
        Some(at) => text(haystack[at..].to_vec()),
        None => Value::Bool(false),
    })
}

pub fn strstr(args: &[Value]) -> Result<Value> {
    strstr_with("strstr", args, false)
}

thread_local! {
    static TOKENIZER: std::cell::RefCell<(Vec<u8>, usize)> = const { std::cell::RefCell::new((Vec::new(), 0)) };
}

pub fn strtok(args: &[Value]) -> Result<Value> {
    let a = arity("strtok", args, 1, 2)?;
    let delimiters = if args.len() == 2 {
        TOKENIZER.with(|state| *state.borrow_mut() = (a.string(0, "string").map(String::into_bytes).unwrap_or_default(), 0));
        bytes(&a, 1, "token")?
    } else {
        bytes(&a, 0, "string")?
    };
    TOKENIZER.with(|state| {
        let mut state = state.borrow_mut();
        let (input, position) = &mut *state;
        while *position < input.len() && delimiters.contains(&input[*position]) {
            *position += 1;
        }
        if *position >= input.len() {
            return Ok(Value::Bool(false));
        }
        let start = *position;
        while *position < input.len() && !delimiters.contains(&input[*position]) {
            *position += 1;
        }
        let token = input[start..*position].to_vec();
        if *position < input.len() {
            *position += 1;
        }
        Ok(text(token))
    })
}

pub fn strtr(args: &[Value]) -> Result<Value> {
    let a = arity("strtr", args, 2, 3)?;
    let input = bytes(&a, 0, "string")?;
    if args.len() == 2 {
        let Some(Value::Array(pairs)) = a.get(1) else {
            return Err(a.mismatch(1, "from", "array"));
        };
        let mut table: HashMap<Vec<u8>, Vec<u8>> = HashMap::new();
        let (mut shortest, mut longest) = (usize::MAX, 0);
        for (key, value) in pairs.iter() {
            let key = key.to_value().to_php_string().into_bytes();
            if key.is_empty() {
                continue;
            }
            shortest = shortest.min(key.len());
            longest = longest.max(key.len());
            table.insert(key, crate::bytes::into_bytes(value.try_to_string()?));
        }
        if table.is_empty() {
            return Ok(text(input));
        }
        let mut out = Vec::with_capacity(input.len());
        let mut i = 0;
        while i < input.len() {
            let widest = longest.min(input.len() - i);
            let hit = (shortest..=widest).rev().find_map(|len| table.get(&input[i..i + len]).map(|to| (len, to)));
            match hit {
                Some((len, to)) => {
                    out.extend_from_slice(to);
                    i += len;
                }
                None => {
                    out.push(input[i]);
                    i += 1;
                }
            }
        }
        return Ok(text(out));
    }
    let (from, to) = (bytes(&a, 1, "from")?, bytes(&a, 2, "to")?);
    let size = from.len().min(to.len());
    let mut map: [u8; 256] = std::array::from_fn(|i| i as u8);
    for i in 0..size {
        map[from[i] as usize] = to[i];
    }
    Ok(text(input.into_iter().map(|b| map[b as usize]).collect()))
}

pub fn substr_compare(args: &[Value]) -> Result<Value> {
    let a = arity("substr_compare", args, 3, 5)?;
    let (haystack, needle) = (bytes(&a, 0, "haystack")?, bytes(&a, 1, "needle")?);
    let mut offset = a.int(2, "offset")?;
    let length = a.opt_int(3, "length")?;
    let fold = a.bool_or(4, "case_insensitive", false)?;
    if let Some(length) = length {
        if length < 0 {
            return Err(value_error("substr_compare(): Argument #4 ($length) must be greater than or equal to 0"));
        }
        if length == 0 {
            return Ok(Value::Int(0));
        }
    }
    if offset < 0 {
        offset = (haystack.len() as i64 + offset).max(0);
    }
    if offset as usize > haystack.len() {
        return Err(value_error("substr_compare(): Argument #3 ($offset) must be contained in argument #1 ($haystack)"));
    }
    let rest = &haystack[offset as usize..];
    let compared = length.map_or_else(|| needle.len().max(rest.len()), |l| l as usize);
    Ok(Value::Int(bounded_difference(rest, &needle, compared, fold)))
}

pub fn substr_count(args: &[Value]) -> Result<Value> {
    let a = arity("substr_count", args, 2, 4)?;
    let haystack = bytes(&a, 0, "haystack")?;
    let needle = bytes(&a, 1, "needle")?;
    if needle.is_empty() {
        return Err(value_error("substr_count(): Argument #2 ($needle) must not be empty"));
    }
    let total = haystack.len() as i64;
    let mut offset = a.int_or(2, "offset", 0)?;
    if offset < 0 {
        offset += total;
    }
    if offset < 0 || offset > total {
        return Err(value_error("substr_count(): Argument #3 ($offset) must be contained in argument #1 ($haystack)"));
    }
    let mut end = total;
    if let Some(mut length) = a.opt_int(3, "length")? {
        if length < 0 {
            length += total - offset;
        }
        if length < 0 || length > total - offset {
            return Err(value_error("substr_count(): Argument #4 ($length) must be contained in argument #1 ($haystack)"));
        }
        end = offset + length;
    }
    let window = &haystack[offset as usize..end as usize];
    let mut count = 0;
    let mut at = 0;
    while let Some(found) = find_bytes(window, &needle, at) {
        count += 1;
        at = found + needle.len();
    }
    Ok(Value::Int(count))
}

fn replace_span(len: usize, from: i64, length: i64) -> (usize, usize) {
    let len = len as i64;
    let from = if from < 0 { (len + from).max(0) } else { from.min(len) };
    let mut length = length;
    if length < 0 {
        length = (len - from + length).max(0);
    }
    let length = length.min(len).min(len - from);
    (from as usize, (from + length) as usize)
}

fn spliced(input: &[u8], replacement: &[u8], from: i64, length: i64) -> Vec<u8> {
    let (start, end) = replace_span(input.len(), from, length);
    let mut out = input[..start].to_vec();
    out.extend_from_slice(replacement);
    out.extend_from_slice(&input[end..]);
    out
}

pub fn substr_replace(args: &[Value]) -> Result<Value> {
    let a = arity("substr_replace", args, 3, 4)?;
    let length_arg = a.get(3).filter(|v| !v.is_null());
    match a.get(0) {
        Some(Value::Array(items)) => {
            let replacements = match a.get(1) {
                Some(Value::Array(r)) => Some(r.values().map(Value::to_php_string).collect::<Vec<_>>()),
                _ => None,
            };
            let plain_replacement = bytes(&a, 1, "replace").unwrap_or_default();
            let offsets: Option<Vec<i64>> = match a.get(2) {
                Some(Value::Array(o)) => Some(o.values().map(Value::to_int).collect()),
                _ => None,
            };
            let lengths: Option<Vec<i64>> = match length_arg {
                Some(Value::Array(l)) => Some(l.values().map(Value::to_int).collect()),
                _ => None,
            };
            let mut out = Array::new();
            for (n, (key, value)) in items.iter().enumerate() {
                let input = value.to_php_string().into_bytes();
                let from = match &offsets {
                    Some(list) => list.get(n).copied().unwrap_or(0),
                    None => a.int(2, "offset")?,
                };
                let length = match (&lengths, length_arg) {
                    (Some(list), _) => list.get(n).copied().unwrap_or(input.len() as i64),
                    (None, Some(_)) => a.int(3, "length")?,
                    (None, None) => input.len() as i64,
                };
                let replacement = match &replacements {
                    Some(list) => list.get(n).cloned().unwrap_or_default().into_bytes(),
                    None => plain_replacement.clone(),
                };
                out.insert_key(key.clone(), text(spliced(&input, &replacement, from, length)));
            }
            Ok(array_value(out))
        }
        _ => {
            let input = bytes(&a, 0, "string")?;
            if matches!(a.get(2), Some(Value::Array(_))) {
                return Err(Error::type_error("substr_replace(): Argument #3 ($offset) cannot be an array when working on a single string"));
            }
            if matches!(length_arg, Some(Value::Array(_))) {
                return Err(Error::type_error("substr_replace(): Argument #4 ($length) cannot be an array when working on a single string"));
            }
            let replacement = match a.get(1) {
                Some(Value::Array(r)) => r.values().next().map(|v| v.to_php_string().into_bytes()).unwrap_or_default(),
                _ => bytes(&a, 1, "replace")?,
            };
            let from = a.int(2, "offset")?;
            let length = match length_arg {
                Some(_) => a.int(3, "length")?,
                None => input.len() as i64,
            };
            Ok(text(spliced(&input, &replacement, from, length)))
        }
    }
}
