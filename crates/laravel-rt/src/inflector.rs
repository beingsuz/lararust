use std::sync::OnceLock;

use fancy_regex::Regex;

use crate::inflector_rules::{
    IRREGULAR, PLURAL_RULES, PLURAL_UNINFLECTED, SINGULAR_RULES, SINGULAR_UNINFLECTED,
};
use crate::strfns::ucfirst;

struct RuleSet {
    uninflected: Regex,
    irregular: Vec<(String, String)>,
    regular: Vec<(Regex, String)>,
}

fn compile(pattern: &str) -> Regex {
    Regex::new(&format!("(?i){pattern}")).expect("inflector pattern")
}

fn build(
    uninflected: &[&str],
    irregular: Vec<(String, String)>,
    regular: &[(&str, &str)],
) -> RuleSet {
    RuleSet {
        uninflected: compile(&format!("^(?:{})$", uninflected.join("|"))),
        irregular,
        regular: regular.iter().map(|(p, r)| (compile(p), (*r).to_owned())).collect(),
    }
}

fn plural_rules() -> &'static RuleSet {
    static RULES: OnceLock<RuleSet> = OnceLock::new();
    RULES.get_or_init(|| {
        let irregular = IRREGULAR.iter().map(|(a, b)| ((*a).to_owned(), (*b).to_owned())).collect();
        build(PLURAL_UNINFLECTED, irregular, PLURAL_RULES)
    })
}

fn singular_rules() -> &'static RuleSet {
    static RULES: OnceLock<RuleSet> = OnceLock::new();
    RULES.get_or_init(|| {
        let irregular = IRREGULAR.iter().map(|(a, b)| ((*b).to_owned(), (*a).to_owned())).collect();
        build(SINGULAR_UNINFLECTED, irregular, SINGULAR_RULES)
    })
}

fn expand(template: &str, caps: &fancy_regex::Captures<str>) -> String {
    let mut out = String::new();
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, chars.peek().and_then(|d| d.to_digit(10))) {
            ('\\', Some(n)) => {
                chars.next();
                out.push_str(caps.get(n as usize).map_or("", |m| m.as_str()));
            }
            _ => out.push(c),
        }
    }
    out
}

fn irregular_form(rules: &RuleSet, word: &str) -> Option<String> {
    let lowered = word.to_lowercase();
    let (_, to) = rules.irregular.iter().rev().find(|(from, _)| *from == lowered)?;
    let capitalised = lowered.chars().next() != word.chars().next();
    Some(if capitalised { ucfirst(to) } else { to.clone() })
}

fn regular_form(rules: &RuleSet, word: &str) -> Option<String> {
    for (pattern, replacement) in &rules.regular {
        if let Ok(Some(caps)) = pattern.captures(word) {
            let whole = caps.get(0)?;
            let expanded = expand(replacement, &caps);
            return Some(format!("{}{expanded}{}", &word[..whole.start()], &word[whole.end()..]));
        }
    }
    None
}

fn inflect(rules: &RuleSet, word: &str) -> String {
    if rules.uninflected.is_match(word).unwrap_or(false) {
        return word.to_owned();
    }
    if let Some(found) = irregular_form(rules, word).filter(|f| f != word) {
        return found;
    }
    regular_form(rules, word).filter(|f| f != word).unwrap_or_else(|| word.to_owned())
}

fn match_case(value: &str, comparison: &str) -> String {
    if comparison.to_lowercase() == comparison {
        return value.to_lowercase();
    }
    if comparison.to_uppercase() == comparison {
        return value.to_uppercase();
    }
    if ucfirst(comparison) == comparison {
        return ucfirst(value);
    }
    if ucwords(comparison) == comparison {
        return ucwords(value);
    }
    value.to_owned()
}

fn ucwords(s: &str) -> String {
    let mut out = String::new();
    let mut start = true;
    for c in s.chars() {
        if start { out.extend(c.to_uppercase()) } else { out.push(c) }
        start = matches!(c, ' ' | '\t' | '\r' | '\n' | '\u{c}' | '\u{b}');
    }
    out
}

fn ends_with_wordish(value: &str) -> bool {
    value.chars().last().is_some_and(|c| c.is_ascii_alphanumeric() || (c as u32) >= 0x80)
}

pub fn plural(value: &str, count: i64) -> String {
    let uncountable = matches!(value.to_lowercase().as_str(), "recommended" | "related");
    if count.abs() == 1 || uncountable || !ends_with_wordish(value) {
        return value.to_owned();
    }
    match_case(&inflect(plural_rules(), value), value)
}

pub fn singular(value: &str) -> String {
    match_case(&inflect(singular_rules(), value), value)
}
