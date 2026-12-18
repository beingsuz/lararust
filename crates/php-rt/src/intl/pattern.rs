#[derive(Clone, Debug, PartialEq)]
pub struct Pattern {
    pub pos_prefix: String,
    pub pos_suffix: String,
    pub neg: Option<(String, String)>,
    pub min_int: usize,
    pub max_int: usize,
    pub min_frac: usize,
    pub max_frac: usize,
    pub grouping: bool,
    pub primary: usize,
    pub secondary: usize,
    pub always_decimal: bool,
    pub exponent: Option<usize>,
    pub has_fraction: bool,
}

pub const UNQUOTED_SPECIAL: i64 = 65555;
pub const UNEXPECTED_TOKEN: i64 = 65792;
pub const SYNTAX_ERROR: i64 = 65799;

pub fn quote_literal(text: &str) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        if ch == '\'' {
            out.push_str("''");
        } else if "\u{a4}%\u{2030}-+#0123456789,.;E@*".contains(ch) {
            out.push('\'');
            out.push(ch);
            out.push('\'');
        } else {
            out.push(ch);
        }
    }
    out
}

fn split_unquoted(pattern: &str, separator: char) -> Option<(String, String)> {
    let mut quoted = false;
    for (index, ch) in pattern.char_indices() {
        if ch == '\'' {
            quoted = !quoted;
        } else if ch == separator && !quoted {
            return Some((pattern[..index].to_owned(), pattern[index + ch.len_utf8()..].to_owned()));
        }
    }
    None
}

struct Parsed {
    prefix: String,
    suffix: String,
    min_int: usize,
    int_total: usize,
    min_frac: usize,
    max_frac: usize,
    commas: Vec<usize>,
    has_point: bool,
    exponent: Option<usize>,
}

fn parse_sub(sub: &str) -> Result<Parsed, i64> {
    let chars: Vec<char> = sub.chars().collect();
    let mut prefix = String::new();
    let mut quoted = false;
    let mut index = 0;
    while index < chars.len() {
        let ch = chars[index];
        if ch == '\'' {
            prefix.push(ch);
            if chars.get(index + 1) == Some(&'\'') {
                prefix.push('\'');
                index += 1;
            } else {
                quoted = !quoted;
            }
        } else if !quoted && matches!(ch, '#' | '0' | ',' | '.') {
            break;
        } else {
            prefix.push(ch);
        }
        index += 1;
    }
    if quoted {
        return Err(SYNTAX_ERROR);
    }
    let mut parsed = Parsed { prefix, suffix: String::new(), min_int: 0, int_total: 0, min_frac: 0, max_frac: 0, commas: Vec::new(), has_point: false, exponent: None };
    let mut in_fraction = false;
    let mut seen_zero = false;
    let mut fraction_hash = false;
    while index < chars.len() {
        match chars[index] {
            '#' if !in_fraction => {
                if seen_zero {
                    return Err(UNEXPECTED_TOKEN);
                }
                parsed.int_total += 1;
            }
            '0' if !in_fraction => {
                seen_zero = true;
                parsed.min_int += 1;
                parsed.int_total += 1;
            }
            ',' if !in_fraction => {
                if parsed.commas.last() == Some(&parsed.int_total) {
                    return Err(SYNTAX_ERROR);
                }
                parsed.commas.push(parsed.int_total);
            }
            '.' if !in_fraction => {
                in_fraction = true;
                parsed.has_point = true;
            }
            '0' => {
                if fraction_hash {
                    return Err(UNEXPECTED_TOKEN);
                }
                parsed.min_frac += 1;
                parsed.max_frac += 1;
            }
            '#' => {
                fraction_hash = true;
                parsed.max_frac += 1;
            }
            'E' => {
                let mut digits = 0;
                index += 1;
                while chars.get(index) == Some(&'0') {
                    digits += 1;
                    index += 1;
                }
                if digits == 0 {
                    return Err(UNQUOTED_SPECIAL);
                }
                parsed.exponent = Some(digits);
                break;
            }
            _ => break,
        }
        index += 1;
    }
    let mut suffix = String::new();
    quoted = false;
    while index < chars.len() {
        let ch = chars[index];
        if ch == '\'' {
            quoted = !quoted;
        } else if !quoted && matches!(ch, '#' | '0' | ',' | '.' | ';') {
            return Err(UNQUOTED_SPECIAL);
        }
        suffix.push(ch);
        index += 1;
    }
    if quoted {
        return Err(SYNTAX_ERROR);
    }
    parsed.suffix = suffix;
    Ok(parsed)
}

impl Pattern {
    pub fn parse(pattern: &str) -> Result<Pattern, i64> {
        let (positive, negative) = match split_unquoted(pattern, ';') {
            Some((p, n)) => (p, Some(n)),
            None => (pattern.to_owned(), None),
        };
        let parsed = parse_sub(&positive)?;
        let neg = match negative {
            Some(sub) if !sub.is_empty() => {
                let neg = parse_sub(&sub)?;
                Some((neg.prefix, neg.suffix))
            }
            _ => None,
        };
        let (primary, secondary) = match parsed.commas.as_slice() {
            [] => (3, 3),
            [only] => {
                let size = parsed.int_total - only;
                (size, size)
            }
            commas => {
                let last = commas[commas.len() - 1];
                let before = commas[commas.len() - 2];
                (parsed.int_total - last, last - before)
            }
        };
        let sci = parsed.exponent.is_some();
        Ok(Pattern {
            pos_prefix: parsed.prefix,
            pos_suffix: parsed.suffix,
            neg,
            min_int: if sci { parsed.min_int } else { parsed.min_int.max(1) },
            max_int: if sci { parsed.int_total } else { 2_000_000_000 },
            min_frac: parsed.min_frac,
            max_frac: parsed.max_frac,
            grouping: !parsed.commas.is_empty(),
            primary,
            secondary,
            always_decimal: parsed.has_point && parsed.max_frac == 0,
            exponent: parsed.exponent,
            has_fraction: parsed.has_point,
        })
    }

    pub fn neg_affixes(&self) -> (String, String) {
        match &self.neg {
            Some(pair) => pair.clone(),
            None => (format!("-{}", self.pos_prefix), self.pos_suffix.clone()),
        }
    }

    pub fn has_currency(&self) -> bool {
        let (np, ns) = self.neg_affixes();
        [&self.pos_prefix, &self.pos_suffix, &np, &ns].iter().any(|a| contains_unquoted(a, '\u{a4}'))
    }

    pub fn multiplier(&self) -> u64 {
        if contains_unquoted(&self.pos_prefix, '%') || contains_unquoted(&self.pos_suffix, '%') {
            100
        } else if contains_unquoted(&self.pos_prefix, '\u{2030}') || contains_unquoted(&self.pos_suffix, '\u{2030}') {
            1000
        } else {
            1
        }
    }

    pub fn number_part(&self) -> String {
        let mut out = String::new();
        if self.exponent.is_some() {
            let total = self.max_int.max(self.min_int).max(1);
            for i in (0..total).rev() {
                out.push(if i < self.min_int { '0' } else { '#' });
            }
        } else {
            let secondary = if self.secondary == self.primary { 0 } else { self.secondary };
            let count = if self.grouping { self.min_int.max(1 + self.primary + secondary) } else { self.min_int.max(1) };
            for i in (0..count).rev() {
                out.push(if i < self.min_int.max(1) { '0' } else { '#' });
                if self.grouping && i > 0 && self.primary > 0 {
                    let boundary = i == self.primary || (self.secondary > 0 && i > self.primary && (i - self.primary) % self.secondary == 0);
                    if boundary {
                        out.push(',');
                    }
                }
            }
        }
        if self.max_frac > 0 || self.always_decimal {
            out.push('.');
            for i in 0..self.max_frac {
                out.push(if i < self.min_frac { '0' } else { '#' });
            }
        }
        if let Some(digits) = self.exponent {
            out.push('E');
            out.push_str(&"0".repeat(digits));
        }
        out
    }

    pub fn render(&self) -> String {
        let number = self.number_part();
        let mut out = format!("{}{}{}", self.pos_prefix, number, self.pos_suffix);
        let (np, ns) = self.neg_affixes();
        if np != format!("-{}", self.pos_prefix) || ns != self.pos_suffix {
            out.push_str(&format!(";{np}{number}{ns}"));
        }
        out
    }
}

pub fn contains_unquoted(text: &str, needle: char) -> bool {
    let mut quoted = false;
    for ch in text.chars() {
        if ch == '\'' {
            quoted = !quoted;
        } else if ch == needle && !quoted {
            return true;
        }
    }
    false
}
