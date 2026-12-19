pub fn strftime(php: &str) -> Option<String> {
    let mut out = String::new();
    let mut chars = php.chars();
    while let Some(c) = chars.next() {
        let spec = match c {
            '\\' => {
                push_literal(&mut out, chars.next()?);
                continue;
            }
            'd' => "%d",
            'D' => "%a",
            'j' => "%-d",
            'l' => "%A",
            'N' => "%u",
            'w' => "%w",
            'F' => "%B",
            'm' => "%m",
            'M' => "%b",
            'n' => "%-m",
            'Y' => "%Y",
            'y' => "%y",
            'a' => "%P",
            'A' => "%p",
            'g' => "%-I",
            'G' => "%-H",
            'h' => "%I",
            'H' => "%H",
            'i' => "%M",
            's' => "%S",
            'T' => "%Z",
            'P' => "%:z",
            'O' => "%z",
            'U' => "%s",
            'c' => "%Y-%m-%dT%H:%M:%S%:z",
            c if c.is_ascii_alphabetic() => return None,
            c => {
                push_literal(&mut out, c);
                continue;
            }
        };
        out.push_str(spec);
    }
    Some(out)
}

fn push_literal(out: &mut String, c: char) {
    if c == '%' {
        out.push_str("%%");
    } else {
        out.push(c);
    }
}

#[cfg(test)]
mod tests {
    use super::strftime;

    #[test]
    fn converts_php_date_formats() {
        assert_eq!(strftime("F j, Y, g:i A").as_deref(), Some("%B %-d, %Y, %-I:%M %p"));
        assert_eq!(strftime("Y").as_deref(), Some("%Y"));
        assert_eq!(strftime("jS F"), None);
    }
}
