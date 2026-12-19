use rand::RngExt;
use rand::distr::Alphanumeric;

pub fn escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#039;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c => out.push(c),
        }
    }
    out
}

pub fn root_tag(html: &str) -> Option<(usize, &str)> {
    let starts = std::iter::once(0).chain(html.match_indices('\n').map(|(i, _)| i + 1));
    starts.into_iter().find_map(|line| {
        let start = line + html[line..].find(|c: char| !c.is_whitespace())?;
        let rest = html[start..].strip_prefix('<')?;
        let len = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-')).unwrap_or(rest.len());
        (len > 0).then(|| (start + 1 + len, &rest[..len]))
    })
}

pub fn insert_root_attributes(html: &str, attributes: &[(&str, &str)]) -> String {
    let Some((at, _)) = root_tag(html) else {
        return html.to_owned();
    };
    let rendered: Vec<String> = attributes.iter().map(|(name, value)| format!("{name}=\"{}\"", escape(value))).collect();
    format!("{} {}{}", &html[..at], rendered.join(" "), &html[at..])
}

pub fn random_id() -> String {
    rand::rng().sample_iter(&Alphanumeric).take(20).map(char::from).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inserts_after_the_root_tag_name() {
        assert_eq!(insert_root_attributes("\n  <div class=\"a\">x</div>", &[("wire:id", "1\"")]), "\n  <div wire:id=\"1&quot;\" class=\"a\">x</div>");
        assert_eq!(root_tag("<x-y>"), Some((4, "x-y")));
    }
}
