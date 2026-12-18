use super::decimal::Dec;
use super::format::{Input, normalize_currency};
use super::parse::{self, Parsed};
use super::pattern::{self, Pattern};
use super::spell;
use super::state::{self, State};
use crate::class::{ClassDef, Ctx, MethodFn, MethodInfo, MethodMeta, ParamMeta, RefMethodFn, Visibility, insert_class, put};
use crate::object::BoxFuture;
use crate::value::{Numeric, float_to_int, numeric_string};
use crate::{Error, Result, Value, arg};
use std::cell::RefCell;

const CONSTANTS: &[(&str, i64)] = &[
    ("PATTERN_DECIMAL", 0), ("DECIMAL", 1), ("CURRENCY", 2), ("PERCENT", 3), ("SCIENTIFIC", 4), ("SPELLOUT", 5),
    ("ORDINAL", 6), ("DURATION", 7), ("PATTERN_RULEBASED", 9), ("IGNORE", 0), ("CURRENCY_ACCOUNTING", 12),
    ("DEFAULT_STYLE", 1), ("ROUND_CEILING", 0), ("ROUND_FLOOR", 1), ("ROUND_DOWN", 2), ("ROUND_UP", 3),
    ("ROUND_TOWARD_ZERO", 2), ("ROUND_AWAY_FROM_ZERO", 3), ("ROUND_HALFEVEN", 4), ("ROUND_HALFODD", 8),
    ("ROUND_HALFDOWN", 5), ("ROUND_HALFUP", 6), ("PAD_BEFORE_PREFIX", 0), ("PAD_AFTER_PREFIX", 1),
    ("PAD_BEFORE_SUFFIX", 2), ("PAD_AFTER_SUFFIX", 3), ("PARSE_INT_ONLY", 0), ("GROUPING_USED", 1),
    ("DECIMAL_ALWAYS_SHOWN", 2), ("MAX_INTEGER_DIGITS", 3), ("MIN_INTEGER_DIGITS", 4), ("INTEGER_DIGITS", 5),
    ("MAX_FRACTION_DIGITS", 6), ("MIN_FRACTION_DIGITS", 7), ("FRACTION_DIGITS", 8), ("MULTIPLIER", 9),
    ("GROUPING_SIZE", 10), ("ROUNDING_MODE", 11), ("ROUNDING_INCREMENT", 12), ("FORMAT_WIDTH", 13),
    ("PADDING_POSITION", 14), ("SECONDARY_GROUPING_SIZE", 15), ("SIGNIFICANT_DIGITS_USED", 16),
    ("MIN_SIGNIFICANT_DIGITS", 17), ("MAX_SIGNIFICANT_DIGITS", 18), ("LENIENT_PARSE", 19), ("POSITIVE_PREFIX", 0),
    ("POSITIVE_SUFFIX", 1), ("NEGATIVE_PREFIX", 2), ("NEGATIVE_SUFFIX", 3), ("PADDING_CHARACTER", 4),
    ("CURRENCY_CODE", 5), ("DEFAULT_RULESET", 6), ("PUBLIC_RULESETS", 7), ("DECIMAL_SEPARATOR_SYMBOL", 0),
    ("GROUPING_SEPARATOR_SYMBOL", 1), ("PATTERN_SEPARATOR_SYMBOL", 2), ("PERCENT_SYMBOL", 3), ("ZERO_DIGIT_SYMBOL", 4),
    ("DIGIT_SYMBOL", 5), ("MINUS_SIGN_SYMBOL", 6), ("PLUS_SIGN_SYMBOL", 7), ("CURRENCY_SYMBOL", 8),
    ("INTL_CURRENCY_SYMBOL", 9), ("MONETARY_SEPARATOR_SYMBOL", 10), ("EXPONENTIAL_SYMBOL", 11), ("PERMILL_SYMBOL", 12),
    ("PAD_ESCAPE_SYMBOL", 13), ("INFINITY_SYMBOL", 14), ("NAN_SYMBOL", 15), ("SIGNIFICANT_DIGIT_SYMBOL", 16),
    ("MONETARY_GROUPING_SEPARATOR_SYMBOL", 17), ("TYPE_DEFAULT", 0), ("TYPE_INT32", 1), ("TYPE_INT64", 2),
    ("TYPE_DOUBLE", 3), ("TYPE_CURRENCY", 4),
];

const CONSTANT_NAMES: &[&str] = &[
    "PATTERN_DECIMAL", "DECIMAL", "CURRENCY", "PERCENT", "SCIENTIFIC", "SPELLOUT", "ORDINAL", "DURATION",
    "PATTERN_RULEBASED", "IGNORE", "CURRENCY_ACCOUNTING", "DEFAULT_STYLE", "ROUND_CEILING", "ROUND_FLOOR", "ROUND_DOWN",
    "ROUND_UP", "ROUND_TOWARD_ZERO", "ROUND_AWAY_FROM_ZERO", "ROUND_HALFEVEN", "ROUND_HALFODD", "ROUND_HALFDOWN",
    "ROUND_HALFUP", "PAD_BEFORE_PREFIX", "PAD_AFTER_PREFIX", "PAD_BEFORE_SUFFIX", "PAD_AFTER_SUFFIX", "PARSE_INT_ONLY",
    "GROUPING_USED", "DECIMAL_ALWAYS_SHOWN", "MAX_INTEGER_DIGITS", "MIN_INTEGER_DIGITS", "INTEGER_DIGITS",
    "MAX_FRACTION_DIGITS", "MIN_FRACTION_DIGITS", "FRACTION_DIGITS", "MULTIPLIER", "GROUPING_SIZE", "ROUNDING_MODE",
    "ROUNDING_INCREMENT", "FORMAT_WIDTH", "PADDING_POSITION", "SECONDARY_GROUPING_SIZE", "SIGNIFICANT_DIGITS_USED",
    "MIN_SIGNIFICANT_DIGITS", "MAX_SIGNIFICANT_DIGITS", "LENIENT_PARSE", "POSITIVE_PREFIX", "POSITIVE_SUFFIX",
    "NEGATIVE_PREFIX", "NEGATIVE_SUFFIX", "PADDING_CHARACTER", "CURRENCY_CODE", "DEFAULT_RULESET", "PUBLIC_RULESETS",
    "DECIMAL_SEPARATOR_SYMBOL", "GROUPING_SEPARATOR_SYMBOL", "PATTERN_SEPARATOR_SYMBOL", "PERCENT_SYMBOL",
    "ZERO_DIGIT_SYMBOL", "DIGIT_SYMBOL", "MINUS_SIGN_SYMBOL", "PLUS_SIGN_SYMBOL", "CURRENCY_SYMBOL",
    "INTL_CURRENCY_SYMBOL", "MONETARY_SEPARATOR_SYMBOL", "EXPONENTIAL_SYMBOL", "PERMILL_SYMBOL", "PAD_ESCAPE_SYMBOL",
    "INFINITY_SYMBOL", "NAN_SYMBOL", "SIGNIFICANT_DIGIT_SYMBOL", "MONETARY_GROUPING_SEPARATOR_SYMBOL", "TYPE_DEFAULT",
    "TYPE_INT32", "TYPE_INT64", "TYPE_DOUBLE", "TYPE_CURRENCY",
];

const U_INVALID_FORMAT: i64 = 3;
const U_PARSE_ERROR: i64 = 9;
const U_UNSUPPORTED: i64 = 16;

thread_local! {
    static LAST_ERROR: RefCell<(i64, String)> = RefCell::new((0, "U_ZERO_ERROR".to_owned()));
}

pub fn last_error() -> (i64, String) {
    LAST_ERROR.with(|e| e.borrow().clone())
}

pub fn error_name(code: i64) -> &'static str {
    match code {
        0 => "U_ZERO_ERROR",
        1 => "U_ILLEGAL_ARGUMENT_ERROR",
        3 => "U_INVALID_FORMAT_ERROR",
        9 => "U_PARSE_ERROR",
        _ => "U_UNSUPPORTED_ERROR",
    }
}

fn record(ctx: &Ctx, code: i64, prefix: &str) {
    let message = if code == 0 { "U_ZERO_ERROR".to_owned() } else { format!("{prefix}: {}", error_name(code)) };
    put(&ctx.this, "__ecode", Value::Int(code));
    put(&ctx.this, "__emsg", Value::from(message.as_str()));
}

fn fail(ctx: &Ctx, code: i64, prefix: &str) -> Value {
    record(ctx, code, prefix);
    Value::Bool(false)
}

fn load(ctx: &Ctx) -> Result<State> {
    State::load(ctx).ok_or_else(|| Error::of("Error", "NumberFormatter object is uninitialized"))
}

fn construct_into(this: &Value, name: &str, args: &[Value]) -> Result<()> {
    let locale = arg(args, 0).to_php_string();
    let style = arg(args, 1).to_int();
    let custom = match arg(args, 2) {
        Value::Null => None,
        other => Some(other.to_php_string()),
    };
    let state = match State::new(&locale, style, custom.as_deref()) {
        None => return Err(Error::of("ValueError", format!("{name}(): Argument #1 ($locale) \"{locale}\" is invalid"))),
        Some(Err(())) => {
            LAST_ERROR.with(|e| *e.borrow_mut() = (1, "numfmt_create: unable to create NumberFormatter from locale and style: U_ILLEGAL_ARGUMENT_ERROR".to_owned()));
            return Err(Error::of("IntlException", "Constructor failed"));
        }
        Some(Ok(state)) => state,
    };
    LAST_ERROR.with(|e| *e.borrow_mut() = (0, "U_ZERO_ERROR".to_owned()));
    state.save(&Ctx { this: this.clone(), class: "NumberFormatter", static_class: "NumberFormatter".into() });
    put(this, "__ecode", Value::Int(0));
    put(this, "__emsg", Value::from("U_ZERO_ERROR"));
    Ok(())
}

pub async fn create(class: &str, name: &str, args: &[Value]) -> Result<Value> {
    let def = crate::class::class(class).ok_or_else(|| Error::of("Error", format!("Class \"{class}\" not found")))?;
    let object = crate::class::bare(def).await?;
    construct_into(&object, name, args)?;
    Ok(object)
}

enum Num {
    Int(i64),
    Float(f64),
}

fn number_arg(args: &[Value], index: usize, function: &str, label: &str) -> Result<Num> {
    let value = arg(args, index);
    let mismatch = |given: &str| Error::type_error(format!("{function}(): Argument #{} (${label}) must be of type int|float, {given} given", index + 1));
    Ok(match &value {
        Value::Int(i) => Num::Int(*i),
        Value::Float(f) => Num::Float(*f),
        Value::Bool(b) => Num::Int(i64::from(*b)),
        Value::Null => Num::Int(0),
        Value::Str(s) => match numeric_string(s) {
            Some(Numeric::Int(i)) => Num::Int(i),
            Some(Numeric::Float(f)) => Num::Float(f),
            None => return Err(mismatch("string")),
        },
        other => return Err(mismatch(other.type_name())),
    })
}

fn to_input(num: &Num, kind: i64) -> Option<Input> {
    Some(match (kind, num) {
        (0, Num::Int(i)) => Input::Int(*i),
        (0, Num::Float(f)) => Input::Float(*f),
        (1, Num::Int(i)) => Input::Int(*i as i32 as i64),
        (1, Num::Float(f)) => Input::Int(float_to_int(*f) as i32 as i64),
        (2, Num::Int(i)) => Input::Int(*i),
        (2, Num::Float(f)) => Input::Int(if f.is_finite() && *f >= i64::MIN as f64 && *f < i64::MAX as f64 { *f as i64 } else { i64::MIN }),
        (3 | 4, Num::Int(i)) => Input::Float(*i as f64),
        (3 | 4, Num::Float(f)) => Input::Float(*f),
        _ => return None,
    })
}

fn spell_out(state: &State, input: &Input) -> Option<String> {
    if !state.data.id.starts_with("en") {
        return None;
    }
    let spec = state.config().spec();
    let ordinal_style = state.style == state::ORDINAL;
    let ordinal_words = state.text.get(&6).is_some_and(|rules| rules.contains("ordinal"));
    let (dec, negative_zero) = match input {
        Input::Int(i) => (Dec::from_i64(*i), false),
        Input::Float(f) => {
            if f.is_nan() {
                return Some(if ordinal_style || ordinal_words { "NaN".to_owned() } else { "not a number".to_owned() });
            }
            if f.is_infinite() {
                let negative = *f < 0.0;
                return Some(match (ordinal_style, ordinal_words, negative) {
                    (true, _, false) => "\u{221e}".to_owned(),
                    (true, _, true) => "\u{2212}\u{221e}".to_owned(),
                    (false, true, false) => "infinitieth".to_owned(),
                    (false, true, true) => "minus infinitieth".to_owned(),
                    (false, false, false) => "infinity".to_owned(),
                    (false, false, true) => "minus infinity".to_owned(),
                });
            }
            (Dec::from_f64(*f), *f == 0.0 && f.is_sign_negative())
        }
    };
    if ordinal_style {
        return Some(digit_ordinal(&spec, &dec, negative_zero)?);
    }
    let mut integer = dec.clone();
    integer.round(0, 2);
    let whole = integer.to_i128()?.unsigned_abs();
    if whole >= spell::LIMIT as u128 {
        return Some(spec.format(match input {
            Input::Int(i) => Input::Int(*i),
            Input::Float(f) => Input::Float(*f),
        }));
    }
    let fraction = dec.fraction_digits();
    let sign = if dec.neg && !dec.is_zero() { "minus " } else { "" };
    if ordinal_words {
        if fraction.is_empty() {
            return Some(format!("{sign}{}", spell::ordinal(whole as u64)));
        }
        let mut rounded = dec.clone();
        rounded.round(1, 4);
        let mut body = spec.group_digits(&rounded.integer_digits().pad_zero());
        let tail = rounded.fraction_digits();
        if !tail.is_empty() {
            body.push('.');
            body.push_str(&tail);
        }
        return Some(format!("{sign}{body}"));
    }
    let mut text = format!("{sign}{}", spell::cardinal(whole as u64));
    if !fraction.is_empty() {
        text.push_str(" point ");
        text.push_str(&spell::digit_words(&fraction));
    }
    Some(text)
}

trait PadZero {
    fn pad_zero(self) -> String;
}

impl PadZero for String {
    fn pad_zero(self) -> String {
        if self.is_empty() { "0".to_owned() } else { self }
    }
}

fn digit_ordinal(spec: &super::format::Spec, dec: &Dec, negative_zero: bool) -> Option<String> {
    let mut rounded = dec.clone();
    rounded.round(0, 4);
    let shown = rounded.to_i128()?.unsigned_abs();
    let mut basis = dec.clone();
    basis.round(0, 2);
    let mut suffix_base = basis.to_i128()?.unsigned_abs();
    if suffix_base == 0 && !dec.is_zero() && dec.point == 0 && dec.digits.first().is_some_and(|d| *d >= 5) {
        suffix_base = 1;
    }
    let sign = if negative_zero { "-" } else if dec.neg && !dec.is_zero() { "\u{2212}" } else { "" };
    let body = spec.group_digits(&shown.to_string());
    Some(format!("{sign}{body}{}", spell::digit_suffix(suffix_base as u64)))
}

pub fn format_method(ctx: &Ctx, args: &[Value]) -> Result<Value> {
    let state = load(ctx)?;
    let num = number_arg(args, 0, "NumberFormatter::format", "num")?;
    let kind = if args.len() > 1 { arg(args, 1).to_int() } else { 0 };
    let Some(input) = to_input(&num, kind) else {
        return Ok(fail(ctx, U_UNSUPPORTED, "Unsupported format type"));
    };
    record(ctx, 0, "");
    if state::is_rule_based(state.style) {
        return Ok(match spell_out(&state, &input) {
            Some(text) => Value::Str(text),
            None => fail(ctx, U_UNSUPPORTED, "Number formatting failed"),
        });
    }
    Ok(Value::Str(state.config().spec().format(input)))
}

pub fn format_currency_method(ctx: &Ctx, args: &[Value]) -> Result<Value> {
    let state = load(ctx)?;
    let amount = match number_arg(args, 0, "NumberFormatter::formatCurrency", "amount")? {
        Num::Int(i) => i as f64,
        Num::Float(f) => f,
    };
    let code = normalize_currency(&arg(args, 1).to_php_string());
    record(ctx, 0, "");
    if state::is_rule_based(state.style) {
        return Ok(fail(ctx, U_UNSUPPORTED, "Number formatting failed"));
    }
    Ok(Value::Str(state.config().overridden(&code).spec().format(Input::Float(amount))))
}

fn parsed_value(parsed: Parsed, kind: i64) -> std::result::Result<Value, ()> {
    match parsed {
        Parsed::NotANumber => if kind == 3 { Ok(Value::Float(f64::NAN)) } else { Err(()) },
        Parsed::Infinite(negative) => {
            if kind == 3 { Ok(Value::Float(if negative { f64::NEG_INFINITY } else { f64::INFINITY })) } else { Err(()) }
        }
        Parsed::Number(dec) => match kind {
            3 => Ok(Value::Float(dec.to_f64())),
            _ => {
                let mut truncated = dec.clone();
                truncated.round(0, 2);
                let value = truncated.to_i128().ok_or(())?;
                let (low, high) = if kind == 1 { (i32::MIN as i128, i32::MAX as i128) } else { (i64::MIN as i128, i64::MAX as i128) };
                if value < low || value > high { Err(()) } else { Ok(Value::Int(value as i64)) }
            }
        },
    }
}

fn byte_len(text: &[char]) -> usize {
    text.iter().map(|c| c.len_utf8()).sum()
}

fn char_index(text: &[char], byte_offset: usize) -> usize {
    let mut consumed = 0;
    for (index, c) in text.iter().enumerate() {
        if consumed >= byte_offset {
            return index;
        }
        consumed += c.len_utf8();
    }
    text.len()
}

pub fn parse_sync(ctx: &Ctx, args: &mut [Value]) -> Result<Value> {
    let state = load(ctx)?;
    let kind = if args.len() > 1 { arg(args, 1).to_int() } else { 3 };
    if !matches!(kind, 1..=3) {
        return Err(Error::of("ValueError", "NumberFormatter::parse(): Argument #2 ($type) must be a NumberFormatter::TYPE_* constant"));
    }
    let text: Vec<char> = arg(args, 0).to_php_string().chars().collect();
    let start_offset = if args.len() > 2 { arg(args, 2).to_int().max(0) as usize } else { 0 };
    let start = char_index(&text, start_offset);
    let prefix = "Number parsing failed";
    if state::is_rule_based(state.style) {
        return Ok(fail(ctx, U_UNSUPPORTED, prefix));
    }
    let spec = state.config().spec();
    let outcome = parse::parse(&spec, &text, start);
    Ok(match outcome {
        None => {
            if args.len() > 2 {
                args[2] = Value::Int(start_offset as i64);
            }
            fail(ctx, U_PARSE_ERROR, prefix)
        }
        Some((parsed, end)) => match parsed_value(parsed, kind) {
            Ok(value) => {
                if args.len() > 2 {
                    args[2] = Value::Int(byte_len(&text[..end]) as i64);
                }
                record(ctx, 0, "");
                value
            }
            Err(()) => fail(ctx, U_INVALID_FORMAT, prefix),
        },
    })
}

pub fn parse_currency_sync(ctx: &Ctx, args: &mut [Value]) -> Result<Value> {
    let state = load(ctx)?;
    let text: Vec<char> = arg(args, 0).to_php_string().chars().collect();
    let start_offset = if args.len() > 2 { arg(args, 2).to_int().max(0) as usize } else { 0 };
    let start = char_index(&text, start_offset);
    let prefix = "Number parsing failed";
    let config = state.config();
    let Some((parsed, end, code)) = parse::parse_currency(&config, &text, start) else {
        return Ok(fail(ctx, U_PARSE_ERROR, prefix));
    };
    match parsed_value(parsed, 3) {
        Ok(value) => {
            if args.len() > 1 {
                args[1] = Value::from(code.as_str());
            }
            if args.len() > 2 {
                args[2] = Value::Int(byte_len(&text[..end]) as i64);
            }
            record(ctx, 0, "");
            Ok(value)
        }
        Err(()) => Ok(fail(ctx, U_INVALID_FORMAT, prefix)),
    }
}

pub fn set_attribute(ctx: &Ctx, args: &[Value]) -> Result<Value> {
    let mut state = load(ctx)?;
    let attribute = arg(args, 0).to_int();
    let value = arg(args, 1);
    let prefix = "Error setting attribute value";
    if !(0..=19).contains(&attribute) {
        return Ok(fail(ctx, U_UNSUPPORTED, prefix));
    }
    let number = value.to_float();
    let effective = state.config().effective_pattern();
    match attribute {
        6 => {
            state.attrs.insert(6, number);
            if effective.min_frac as f64 > number {
                state.attrs.insert(7, number);
            }
        }
        7 => {
            state.attrs.insert(7, number);
            if (effective.max_frac as f64) < number {
                state.attrs.insert(6, number);
            }
        }
        3 => {
            state.attrs.insert(3, number);
            if effective.min_int as f64 > number {
                state.attrs.insert(4, number);
            }
        }
        4 => {
            state.attrs.insert(4, number);
            if (effective.max_int as f64) < number {
                state.attrs.insert(3, number);
            }
        }
        8 => {
            state.attrs.insert(6, number);
            state.attrs.insert(7, number);
        }
        5 => {
            state.attrs.insert(3, number);
            state.attrs.insert(4, number);
        }
        other => {
            state.attrs.insert(other, number);
        }
    }
    state.save(ctx);
    record(ctx, 0, "");
    Ok(Value::Bool(true))
}

pub fn get_attribute(ctx: &Ctx, args: &[Value]) -> Result<Value> {
    let state = load(ctx)?;
    let attribute = arg(args, 0).to_int();
    let prefix = "Error getting attribute value";
    if !(0..=19).contains(&attribute) {
        return Ok(fail(ctx, U_UNSUPPORTED, prefix));
    }
    let config = state.config();
    let pattern = config.effective_pattern();
    let stored = |index: i64, default: i64| Value::Int(state.attrs.get(&index).map_or(default, |v| *v as i64));
    record(ctx, 0, "");
    Ok(match attribute {
        1 => Value::Int(i64::from(pattern.grouping)),
        2 => Value::Int(i64::from(pattern.always_decimal)),
        3 => Value::Int(pattern.max_int as i64),
        4 | 5 => Value::Int(pattern.min_int as i64),
        6 => Value::Int(pattern.max_frac as i64),
        7 | 8 => Value::Int(pattern.min_frac as i64),
        9 => Value::Int(config.spec().multiplier as i64),
        10 => Value::Int(pattern.primary as i64),
        11 => stored(11, 4),
        12 => Value::Float(state.attrs.get(&12).copied().unwrap_or(0.0)),
        15 => Value::Int(if pattern.secondary == pattern.primary { 0 } else { pattern.secondary as i64 }),
        13 | 17 | 18 if !state.attrs.contains_key(&attribute) => fail(ctx, U_UNSUPPORTED, prefix),
        other => stored(other, 0),
    })
}

pub fn set_text_attribute(ctx: &Ctx, args: &[Value]) -> Result<Value> {
    let mut state = load(ctx)?;
    let attribute = arg(args, 0).to_int();
    let value = arg(args, 1).to_php_string();
    match attribute {
        0..=3 | 4 | 6 => {
            state.text.insert(attribute, value);
        }
        5 => state.code = normalize_currency(&value),
        _ => return Ok(fail(ctx, U_UNSUPPORTED, "Error setting text attribute")),
    }
    state.save(ctx);
    record(ctx, 0, "");
    Ok(Value::Bool(true))
}

pub fn get_text_attribute(ctx: &Ctx, args: &[Value]) -> Result<Value> {
    let state = load(ctx)?;
    let attribute = arg(args, 0).to_int();
    let config = state.config();
    let spec = config.spec();
    record(ctx, 0, "");
    Ok(match attribute {
        0 => Value::from(spec.pos_prefix.as_str()),
        1 => Value::from(spec.pos_suffix.as_str()),
        2 => Value::from(spec.neg_prefix.as_str()),
        3 => Value::from(spec.neg_suffix.as_str()),
        4 => Value::from(state.text.get(&4).map_or(" ", String::as_str)),
        5 => Value::from(state.code.as_str()),
        6 | 7 => {
            if state::is_rule_based(state.style) {
                match (attribute, state.style) {
                    (6, _) if state.text.contains_key(&6) => Value::from(state.text[&6].as_str()),
                    (6, state::ORDINAL) => Value::from("%digits-ordinal"),
                    (6, _) => Value::from("%spellout-numbering"),
                    _ => Value::Bool(false),
                }
            } else {
                Value::Bool(false)
            }
        }
        _ => fail(ctx, U_UNSUPPORTED, "Error getting text attribute"),
    })
}

pub fn set_symbol(ctx: &Ctx, args: &[Value]) -> Result<Value> {
    let mut state = load(ctx)?;
    let symbol = arg(args, 0).to_int();
    if !(0..=17).contains(&symbol) {
        return Ok(fail(ctx, U_UNSUPPORTED, "Error setting symbol value"));
    }
    state.symbols.insert(symbol, arg(args, 1).to_php_string());
    state.save(ctx);
    record(ctx, 0, "");
    Ok(Value::Bool(true))
}

pub fn get_symbol(ctx: &Ctx, args: &[Value]) -> Result<Value> {
    let state = load(ctx)?;
    let symbol = arg(args, 0).to_int();
    let symbols = state.config().symbols();
    record(ctx, 0, "");
    let text = match symbol {
        0 => symbols.decimal,
        1 => symbols.group,
        2 => ";".to_owned(),
        3 => symbols.percent,
        4 => "0".to_owned(),
        5 => "#".to_owned(),
        6 => symbols.minus,
        7 => symbols.plus,
        8 => symbols.currency,
        9 => symbols.intl_currency,
        10 => symbols.monetary_decimal,
        11 => symbols.exponent,
        12 => symbols.permille,
        13 => "*".to_owned(),
        14 => symbols.infinity,
        15 => symbols.nan,
        16 => "@".to_owned(),
        17 => symbols.monetary_group,
        _ => return Ok(fail(ctx, U_UNSUPPORTED, "Error getting symbol value")),
    };
    Ok(Value::Str(text))
}

pub fn set_pattern(ctx: &Ctx, args: &[Value]) -> Result<Value> {
    let mut state = load(ctx)?;
    let prefix = "Error setting pattern value";
    if state::is_rule_based(state.style) {
        return Ok(fail(ctx, U_UNSUPPORTED, prefix));
    }
    let pattern = match Pattern::parse(&arg(args, 0).to_php_string()) {
        Ok(pattern) => pattern,
        Err(code) => {
            let name = match code {
                pattern::UNQUOTED_SPECIAL => "U_UNQUOTED_SPECIAL",
                pattern::UNEXPECTED_TOKEN => "U_UNEXPECTED_TOKEN",
                _ => "U_PATTERN_SYNTAX_ERROR",
            };
            let message = format!("{prefix} at line 0, offset 0: {name}");
            put(&ctx.this, "__ecode", Value::Int(code));
            put(&ctx.this, "__emsg", Value::from(message.as_str()));
            return Ok(Value::Bool(false));
        }
    };
    state.pattern = pattern;
    for key in [1, 2, 3, 4, 5, 6, 7, 8, 10, 15] {
        state.attrs.remove(&key);
    }
    for key in [0, 1, 2, 3] {
        state.text.remove(&key);
    }
    state.save(ctx);
    record(ctx, 0, "");
    Ok(Value::Bool(true))
}

pub fn get_pattern(ctx: &Ctx, _: &[Value]) -> Result<Value> {
    let state = load(ctx)?;
    if state::is_rule_based(state.style) {
        return Ok(fail(ctx, U_UNSUPPORTED, "Error getting pattern value"));
    }
    record(ctx, 0, "");
    Ok(Value::Str(state.config().effective_pattern().render()))
}

pub fn get_locale(ctx: &Ctx, _: &[Value]) -> Result<Value> {
    let state = load(ctx)?;
    record(ctx, 0, "");
    Ok(Value::Str(state.locale))
}

pub fn constant(name: &str) -> Option<Value> {
    CONSTANTS.iter().find(|(n, _)| *n == name).map(|(_, v)| Value::Int(*v))
}

macro_rules! sync_method {
    ($body:path) => {
        |ctx, args| -> BoxFuture<'static, Result<Value>> { Box::pin(async move { $body(&ctx, &args) }) }
    };
}

fn methods(name: &str) -> Option<MethodInfo> {
    let func: MethodFn = match name {
        "__construct" => |ctx, args| Box::pin(async move {
            construct_into(&ctx.this, "NumberFormatter::__construct", &args)?;
            Ok(Value::Null)
        }),
        "create" => |_, args| Box::pin(async move { create("NumberFormatter", "NumberFormatter::create", &args).await }),
        "format" => sync_method!(format_method),
        "formatcurrency" => sync_method!(format_currency_method),
        "parse" => |ctx, mut args| Box::pin(async move { parse_sync(&ctx, &mut args) }),
        "parsecurrency" => |ctx, mut args| Box::pin(async move { parse_currency_sync(&ctx, &mut args) }),
        "setattribute" => sync_method!(set_attribute),
        "getattribute" => sync_method!(get_attribute),
        "settextattribute" => sync_method!(set_text_attribute),
        "gettextattribute" => sync_method!(get_text_attribute),
        "setsymbol" => sync_method!(set_symbol),
        "getsymbol" => sync_method!(get_symbol),
        "setpattern" => sync_method!(set_pattern),
        "getpattern" => sync_method!(get_pattern),
        "getlocale" => sync_method!(get_locale),
        "geterrorcode" => |ctx, _| Box::pin(async move { Ok(Value::Int(ctx.this.prop("__ecode").to_int())) }),
        "geterrormessage" => |ctx, _| Box::pin(async move { Ok(ctx.this.prop("__emsg")) }),
        _ => return None,
    };
    Some(MethodInfo { func, is_static: name == "create", visibility: Visibility::Public, class: "NumberFormatter" })
}

const fn param(name: &'static str, by_ref: bool, has_default: bool) -> ParamMeta {
    ParamMeta { name, type_name: None, by_ref, variadic: false, has_default, promoted: false }
}

static PARSE_PARAMS: [ParamMeta; 3] = [param("string", false, false), param("type", false, true), param("offset", true, true)];
static PARSE_CURRENCY_PARAMS: [ParamMeta; 3] = [param("string", false, false), param("currency", true, false), param("offset", true, true)];

fn method_meta(name: &str) -> Option<MethodMeta> {
    let (params, public_name): (&'static [ParamMeta], &'static str) = match name {
        "parse" => (&PARSE_PARAMS, "parse"),
        "parsecurrency" => (&PARSE_CURRENCY_PARAMS, "parseCurrency"),
        _ => return None,
    };
    Some(MethodMeta { name: public_name, params, return_type: None, defaults: Some(null_defaults), is_abstract: false, flags: crate::class::flags::PUBLIC })
}

fn null_defaults(_: usize) -> BoxFuture<'static, Result<Value>> {
    Box::pin(async { Ok(Value::Null) })
}

fn ref_methods(name: &str) -> Option<RefMethodFn> {
    match name {
        "parse" => Some(|ctx, mut args| Box::pin(async move { parse_sync(&ctx, &mut args).map(|value| (value, args)) })),
        "parsecurrency" => Some(|ctx, mut args| Box::pin(async move { parse_currency_sync(&ctx, &mut args).map(|value| (value, args)) })),
        _ => None,
    }
}

fn constants(name: String) -> BoxFuture<'static, Result<Option<Value>>> {
    Box::pin(async move { Ok(constant(&name)) })
}

static NUMBER_FORMATTER: ClassDef = ClassDef {
    methods,
    method_meta,
    ref_methods: Some(ref_methods),
    constants,
    constant_names: CONSTANT_NAMES,
    method_names: &[
        "__construct", "create", "format", "formatCurrency", "parse", "parseCurrency", "setAttribute", "getAttribute",
        "setTextAttribute", "getTextAttribute", "setSymbol", "getSymbol", "setPattern", "getPattern", "getLocale",
        "getErrorCode", "getErrorMessage",
    ],
    ..ClassDef::new("NumberFormatter")
};

pub fn register() {
    insert_class(&NUMBER_FORMATTER);
}
