use super::format::{Config, normalize_currency};
use super::locale;
use super::locale_data::LocaleData;
use super::pattern::Pattern;
use crate::class::put;
use crate::{Array, Ctx, Value};
use std::collections::BTreeMap;

pub const DECIMAL: i64 = 1;
pub const CURRENCY: i64 = 2;
pub const PERCENT: i64 = 3;
pub const SCIENTIFIC: i64 = 4;
pub const SPELLOUT: i64 = 5;
pub const ORDINAL: i64 = 6;
pub const DURATION: i64 = 7;
pub const PATTERN_DECIMAL: i64 = 0;
pub const PATTERN_RULEBASED: i64 = 9;
pub const CURRENCY_ACCOUNTING: i64 = 12;

pub struct State {
    pub locale: String,
    pub data: &'static LocaleData,
    pub style: i64,
    pub pattern: Pattern,
    pub attrs: BTreeMap<i64, f64>,
    pub text: BTreeMap<i64, String>,
    pub symbols: BTreeMap<i64, String>,
    pub code: String,
}

pub fn is_rule_based(style: i64) -> bool {
    matches!(style, SPELLOUT | ORDINAL | DURATION | PATTERN_RULEBASED)
}

pub fn style_pattern(style: i64, data: &LocaleData) -> Option<String> {
    Some(
        match style {
            DECIMAL => data.decimal_pattern,
            CURRENCY => data.currency_pattern,
            PERCENT => data.percent_pattern,
            SCIENTIFIC => "#E0",
            CURRENCY_ACCOUNTING => data.accounting_pattern,
            PATTERN_DECIMAL => data.decimal_pattern,
            SPELLOUT | ORDINAL | DURATION | PATTERN_RULEBASED => data.decimal_pattern,
            _ => return None,
        }
        .to_owned(),
    )
}

impl State {
    pub fn new(locale_arg: &str, style: i64, custom: Option<&str>) -> Option<Result<State, ()>> {
        let (shown, data) = locale::resolve(locale_arg)?;
        let base = match style_pattern(style, data) {
            Some(base) => base,
            None => return Some(Err(())),
        };
        let text = if style == PATTERN_DECIMAL { custom.map_or(base, str::to_owned) } else { base };
        let Ok(pattern) = Pattern::parse(&text) else { return Some(Err(())) };
        Some(Ok(State {
            locale: shown,
            data,
            style,
            pattern,
            attrs: BTreeMap::new(),
            text: BTreeMap::new(),
            symbols: BTreeMap::new(),
            code: normalize_currency(data.currency),
        }))
    }

    pub fn config(&self) -> Config<'_> {
        Config {
            data: self.data,
            pattern: &self.pattern,
            attrs: &self.attrs,
            text: &self.text,
            symbols: &self.symbols,
            code: &self.code,
            currency_override: None,
        }
    }

    pub fn load(ctx: &Ctx) -> Option<State> {
        let locale_text = ctx.this.prop("__locale").to_php_string();
        let style = ctx.this.prop("__style").to_int();
        let (shown, data) = locale::resolve(&locale_text)?;
        let pattern = Pattern::parse(&ctx.this.prop("__pattern").to_php_string()).ok()?;
        let attrs = read_map(&ctx.this.prop("__attrs")).into_iter().map(|(k, v)| (k, v.to_float())).collect();
        let text = read_map(&ctx.this.prop("__text")).into_iter().map(|(k, v)| (k, v.to_php_string())).collect();
        let symbols = read_map(&ctx.this.prop("__syms")).into_iter().map(|(k, v)| (k, v.to_php_string())).collect();
        let code = ctx.this.prop("__code").to_php_string();
        Some(State { locale: shown, data, style, pattern, attrs, text, symbols, code })
    }

    pub fn save(&self, ctx: &Ctx) {
        put(&ctx.this, "__locale", Value::from(self.locale.as_str()));
        put(&ctx.this, "__style", Value::Int(self.style));
        put(&ctx.this, "__pattern", Value::from(self.pattern.render()));
        put(&ctx.this, "__attrs", write_map(self.attrs.iter().map(|(k, v)| (*k, Value::Float(*v)))));
        put(&ctx.this, "__text", write_map(self.text.iter().map(|(k, v)| (*k, Value::from(v.as_str())))));
        put(&ctx.this, "__syms", write_map(self.symbols.iter().map(|(k, v)| (*k, Value::from(v.as_str())))));
        put(&ctx.this, "__code", Value::from(self.code.as_str()));
    }
}

fn read_map(value: &Value) -> Vec<(i64, Value)> {
    match value.as_array() {
        Some(array) => array.iter().map(|(k, v)| (k.to_value().to_int(), v.clone())).collect(),
        None => Vec::new(),
    }
}

fn write_map(items: impl Iterator<Item = (i64, Value)>) -> Value {
    let mut array = Array::new();
    for (key, value) in items {
        array.insert(Value::Int(key), value);
    }
    Value::from(array)
}
