use super::decimal::{Dec, HALF_EVEN};
use super::locale_data::{CURRENCY_DIGITS, LocaleData};
use super::pattern::{Pattern, quote_literal};
use std::collections::BTreeMap;

pub const NBSP: char = '\u{a0}';

#[derive(Clone, Debug)]
pub struct Symbols {
    pub decimal: String,
    pub group: String,
    pub percent: String,
    pub permille: String,
    pub minus: String,
    pub plus: String,
    pub exponent: String,
    pub infinity: String,
    pub nan: String,
    pub currency: String,
    pub intl_currency: String,
    pub monetary_decimal: String,
    pub monetary_group: String,
}

#[derive(Clone, Debug)]
pub struct Spec {
    pub pos_prefix: String,
    pub pos_suffix: String,
    pub neg_prefix: String,
    pub neg_suffix: String,
    pub min_int: usize,
    pub max_int: usize,
    pub min_frac: usize,
    pub max_frac: usize,
    pub grouping: bool,
    pub primary: usize,
    pub secondary: usize,
    pub always_decimal: bool,
    pub exponent: Option<usize>,
    pub unlimited_fraction: bool,
    pub multiplier: u64,
    pub mode: i64,
    pub decimal: String,
    pub group: String,
    pub symbols: Symbols,
}

pub enum Input {
    Int(i64),
    Float(f64),
}

pub fn currency_digits(code: &str) -> usize {
    CURRENCY_DIGITS.iter().find(|(c, _)| *c == code).map_or(2, |(_, d)| *d)
}

pub fn normalize_currency(code: &str) -> String {
    let upper: String = code.chars().take(3).collect::<String>().to_uppercase();
    if upper.chars().count() < 3 { "XXX".to_owned() } else { upper }
}

pub fn currency_symbol(data: &LocaleData, code: &str) -> String {
    data.symbols.iter().find(|(c, _)| *c == code).map_or_else(|| code.to_owned(), |(_, s)| (*s).to_owned())
}

pub fn base_symbols(data: &LocaleData, code: &str, overrides: &BTreeMap<i64, String>, use_override: bool) -> Symbols {
    let pick = |index: i64, default: &str| -> String { overrides.get(&index).cloned().unwrap_or_else(|| default.to_owned()) };
    let decimal = pick(0, data.decimal);
    let group = pick(1, data.group);
    Symbols {
        percent: pick(3, data.percent),
        permille: pick(12, "\u{2030}"),
        minus: pick(6, data.minus),
        plus: pick(7, data.plus),
        exponent: pick(11, data.exponent),
        infinity: pick(14, data.infinity),
        nan: pick(15, data.nan),
        currency: if use_override { pick(8, &currency_symbol(data, code)) } else { currency_symbol(data, code) },
        intl_currency: if use_override { pick(9, code) } else { code.to_owned() },
        monetary_decimal: pick(10, data.monetary_decimal),
        monetary_group: pick(17, data.monetary_group),
        decimal,
        group,
    }
}

enum Token {
    Literal(String),
    Currency(String),
}

pub fn resolve_affix(raw: &str, symbols: &Symbols, number_side_prefix: bool) -> String {
    let chars: Vec<char> = raw.chars().collect();
    let mut tokens: Vec<Token> = Vec::new();
    let mut literal = String::new();
    let mut index = 0;
    let mut quoted = false;
    while index < chars.len() {
        let ch = chars[index];
        if ch == '\'' {
            if chars.get(index + 1) == Some(&'\'') {
                literal.push('\'');
                index += 1;
            } else {
                quoted = !quoted;
            }
        } else if quoted {
            literal.push(ch);
        } else {
            match ch {
                '\u{a4}' => {
                    let double = chars.get(index + 1) == Some(&'\u{a4}');
                    if double {
                        index += 1;
                    }
                    if !literal.is_empty() {
                        tokens.push(Token::Literal(std::mem::take(&mut literal)));
                    }
                    tokens.push(Token::Currency(if double { symbols.intl_currency.clone() } else { symbols.currency.clone() }));
                }
                '%' => literal.push_str(&symbols.percent),
                '\u{2030}' => literal.push_str(&symbols.permille),
                '-' => literal.push_str(&symbols.minus),
                '+' => literal.push_str(&symbols.plus),
                other => literal.push(other),
            }
        }
        index += 1;
    }
    if !literal.is_empty() {
        tokens.push(Token::Literal(literal));
    }
    let adjacent = if number_side_prefix { tokens.last() } else { tokens.first() };
    let needs_space = match adjacent {
        Some(Token::Currency(symbol)) => {
            let edge = if number_side_prefix { symbol.chars().last() } else { symbol.chars().next() };
            edge.is_some_and(char::is_alphabetic)
        }
        _ => false,
    };
    let mut out = String::new();
    if needs_space && !number_side_prefix {
        out.push(NBSP);
    }
    for token in &tokens {
        match token {
            Token::Literal(text) | Token::Currency(text) => out.push_str(text),
        }
    }
    if needs_space && number_side_prefix {
        out.push(NBSP);
    }
    out
}

pub struct Config<'a> {
    pub data: &'static LocaleData,
    pub pattern: &'a Pattern,
    pub attrs: &'a BTreeMap<i64, f64>,
    pub text: &'a BTreeMap<i64, String>,
    pub symbols: &'a BTreeMap<i64, String>,
    pub code: &'a str,
    pub currency_override: Option<&'a str>,
}

impl Config<'_> {
    pub fn overridden<'b>(&'b self, code: &'b str) -> Config<'b> {
        Config {
            data: self.data,
            pattern: self.pattern,
            attrs: self.attrs,
            text: self.text,
            symbols: self.symbols,
            code: self.code,
            currency_override: Some(code),
        }
    }

    pub fn attr(&self, index: i64) -> Option<f64> {
        self.attrs.get(&index).copied()
    }

    pub fn code(&self) -> String {
        self.currency_override.map_or_else(|| self.code.to_owned(), str::to_owned)
    }

    pub fn symbols(&self) -> Symbols {
        base_symbols(self.data, &self.code(), self.symbols, self.currency_override.is_none())
    }

    pub fn effective_pattern(&self) -> Pattern {
        let mut p = self.pattern.clone();
        let (neg_prefix, neg_suffix) = p.neg_affixes();
        let (mut min_frac, mut max_frac) = (p.min_frac, p.max_frac);
        if p.has_currency() {
            let digits = currency_digits(&self.code());
            min_frac = digits;
            max_frac = digits;
        }
        if let Some(v) = self.attr(8) {
            min_frac = v.max(0.0) as usize;
            max_frac = min_frac;
        }
        if let Some(v) = self.attr(7) {
            min_frac = v.max(0.0) as usize;
            max_frac = max_frac.max(min_frac);
        }
        if let Some(v) = self.attr(6) {
            max_frac = v.max(0.0) as usize;
            min_frac = min_frac.min(max_frac);
        }
        p.min_frac = min_frac;
        p.max_frac = max_frac;
        if let Some(v) = self.attr(5) {
            p.min_int = v.max(0.0) as usize;
            p.max_int = p.min_int;
        }
        if let Some(v) = self.attr(4) {
            p.min_int = v.max(0.0) as usize;
            p.max_int = p.max_int.max(p.min_int);
        }
        if let Some(v) = self.attr(3) {
            p.max_int = v.max(0.0) as usize;
            p.min_int = p.min_int.min(p.max_int);
        }
        if let Some(v) = self.attr(1) {
            p.grouping = v != 0.0;
        }
        if let Some(v) = self.attr(10) {
            p.primary = v.max(0.0) as usize;
            if p.secondary == 0 || self.attr(15).is_none() {
                p.secondary = p.primary;
            }
        }
        if let Some(v) = self.attr(15) {
            p.secondary = if v <= 0.0 { p.primary } else { v as usize };
        }
        if let Some(v) = self.attr(2) {
            p.always_decimal = v != 0.0;
        }
        let affix = |index: i64, default: String| self.text.get(&index).map_or(default, |v| quote_literal(v));
        p.pos_prefix = affix(0, p.pos_prefix.clone());
        p.pos_suffix = affix(1, p.pos_suffix.clone());
        let explicit_neg = self.text.contains_key(&2) || self.text.contains_key(&3) || p.neg.is_some();
        let neg = (affix(2, neg_prefix), affix(3, neg_suffix));
        p.neg = if explicit_neg { Some(neg) } else { None };
        p
    }

    pub fn spec(&self) -> Spec {
        let p = self.effective_pattern();
        let symbols = self.symbols();
        let (neg_prefix, neg_suffix) = p.neg_affixes();
        let monetary = p.has_currency();
        let multiplier = self.attr(9).map_or_else(|| self.pattern.multiplier(), |v| v.max(0.0) as u64);
        Spec {
            pos_prefix: resolve_affix(&p.pos_prefix, &symbols, true),
            pos_suffix: resolve_affix(&p.pos_suffix, &symbols, false),
            neg_prefix: resolve_affix(&neg_prefix, &symbols, true),
            neg_suffix: resolve_affix(&neg_suffix, &symbols, false),
            min_int: p.min_int,
            max_int: p.max_int,
            min_frac: p.min_frac,
            max_frac: p.max_frac,
            grouping: p.grouping && p.primary > 0,
            primary: p.primary,
            secondary: if p.secondary == 0 { p.primary } else { p.secondary },
            always_decimal: p.always_decimal,
            exponent: p.exponent,
            unlimited_fraction: p.exponent.is_some() && !p.has_fraction && self.attr(6).is_none() && self.attr(8).is_none(),
            multiplier,
            mode: self.attr(11).map_or(HALF_EVEN, |v| v as i64),
            decimal: if monetary { symbols.monetary_decimal.clone() } else { symbols.decimal.clone() },
            group: if monetary { symbols.monetary_group.clone() } else { symbols.group.clone() },
            symbols,
        }
    }
}

impl Spec {
    pub fn group_digits(&self, integer: &str) -> String {
        if !self.grouping || integer.len() <= self.primary {
            return integer.to_owned();
        }
        let digits: Vec<char> = integer.chars().collect();
        let mut out = String::new();
        for (index, ch) in digits.iter().enumerate() {
            let remaining = digits.len() - index;
            if index > 0 {
                let boundary = remaining == self.primary || (remaining > self.primary && (remaining - self.primary) % self.secondary == 0);
                if boundary {
                    out.push_str(&self.group);
                }
            }
            out.push(*ch);
        }
        out
    }

    fn compose(&self, negative: bool, body: &str) -> String {
        if negative {
            format!("{}{}{}", self.neg_prefix, body, self.neg_suffix)
        } else {
            format!("{}{}{}", self.pos_prefix, body, self.pos_suffix)
        }
    }

    pub fn format(&self, input: Input) -> String {
        let mut dec = match input {
            Input::Int(i) => Dec::from_i64(i),
            Input::Float(f) => {
                if f.is_nan() {
                    return self.compose(false, &self.symbols.nan);
                }
                if f.is_infinite() {
                    return self.compose(f < 0.0, &self.symbols.infinity);
                }
                Dec::from_f64(f)
            }
        };
        dec.multiply(self.multiplier);
        let negative = dec.neg;
        let body = match self.exponent {
            Some(min_exponent) => self.scientific(&mut dec, min_exponent),
            None => {
                dec.round(self.max_frac as i32, self.mode);
                self.plain(&dec)
            }
        };
        self.compose(negative, &body)
    }

    fn plain(&self, dec: &Dec) -> String {
        let mut integer = dec.integer_digits();
        if integer.len() > self.max_int {
            integer = integer[integer.len() - self.max_int..].to_owned();
        }
        while integer.len() < self.min_int {
            integer.insert(0, '0');
        }
        let mut fraction = dec.fraction_digits();
        while fraction.len() < self.min_frac {
            fraction.push('0');
        }
        let mut out = self.group_digits(&integer);
        if !fraction.is_empty() || self.always_decimal {
            out.push_str(&self.decimal);
            out.push_str(&fraction);
        }
        out
    }

    fn scientific(&self, dec: &mut Dec, min_exponent: usize) -> String {
        let min_int = self.min_int.max(1) as i32;
        let multiples = self.max_int > self.min_int && self.max_int > 1;
        let allowed = if multiples { self.max_int as i32 } else { min_int };
        let mut exponent = 0;
        if !dec.is_zero() {
            let lead = dec.point - 1;
            exponent = if multiples { lead.div_euclid(allowed) * allowed } else { lead - (min_int - 1) };
            dec.shift(-exponent);
            if !self.unlimited_fraction {
                dec.round(self.max_frac as i32, self.mode);
                if dec.point > allowed {
                    let excess = dec.point - allowed;
                    exponent += excess;
                    dec.shift(-excess);
                }
            }
        }
        let mut integer = dec.integer_digits();
        while integer.len() < min_int as usize {
            integer.insert(0, '0');
        }
        let mut fraction = dec.fraction_digits();
        while fraction.len() < self.min_frac {
            fraction.push('0');
        }
        let mut out = integer;
        if !fraction.is_empty() || self.always_decimal {
            out.push_str(&self.decimal);
            out.push_str(&fraction);
        }
        out.push_str(&self.symbols.exponent);
        if exponent < 0 {
            out.push_str(&self.symbols.minus);
        }
        let mut digits = exponent.unsigned_abs().to_string();
        while digits.len() < min_exponent {
            digits.insert(0, '0');
        }
        out.push_str(&digits);
        out
    }
}
