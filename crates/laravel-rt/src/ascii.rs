use crate::ascii_table::{ENGLISH, GERMAN};

fn lookup(table: &[(u32, &'static str)], c: char) -> Option<&'static str> {
    table.binary_search_by_key(&(c as u32), |(k, _)| *k).ok().map(|i| table[i].1)
}

pub fn to_ascii(value: &str, language: &str) -> String {
    let mut out = String::new();
    for c in value.chars() {
        if c.is_ascii() {
            out.push(c);
            continue;
        }
        let german = if language == "de" { lookup(GERMAN, c) } else { None };
        out.push_str(german.or_else(|| lookup(ENGLISH, c)).unwrap_or("?"));
    }
    out
}
