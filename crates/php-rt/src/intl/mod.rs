mod decimal;
mod format;
mod locale;
mod locale_data;
mod numfmt;
mod parse;
mod pattern;
mod spell;
mod state;

use crate::{Ctx, Error, Result, Value, arg};

pub fn register() {
    locale::register();
    numfmt::register();
}

fn formatter(args: &[Value], function: &str) -> Result<Ctx> {
    let this = arg(args, 0);
    if this.object().is_some_and(|o| o.instance_of("NumberFormatter")) {
        return Ok(Ctx { this, class: "NumberFormatter", static_class: "NumberFormatter".into() });
    }
    Err(Error::type_error(format!("{function}(): Argument #1 ($formatter) must be of type NumberFormatter, {} given", this.type_name())))
}

macro_rules! formatter_functions {
    ($($name:ident => $target:path),* $(,)?) => {
        $(
            pub fn $name(args: &[Value]) -> Result<Value> {
                let ctx = formatter(args, stringify!($name))?;
                $target(&ctx, &args[1..])
            }
        )*
    };
}

formatter_functions! {
    numfmt_format => numfmt::format_method,
    numfmt_format_currency => numfmt::format_currency_method,
    numfmt_set_attribute => numfmt::set_attribute,
    numfmt_get_attribute => numfmt::get_attribute,
    numfmt_set_text_attribute => numfmt::set_text_attribute,
    numfmt_get_text_attribute => numfmt::get_text_attribute,
    numfmt_set_symbol => numfmt::set_symbol,
    numfmt_get_symbol => numfmt::get_symbol,
    numfmt_set_pattern => numfmt::set_pattern,
    numfmt_get_pattern => numfmt::get_pattern,
    numfmt_get_locale => numfmt::get_locale,
}

pub async fn numfmt_create(args: &[Value]) -> Result<Value> {
    numfmt::create("NumberFormatter", "numfmt_create", args).await
}

pub fn numfmt_get_error_code(args: &[Value]) -> Result<Value> {
    Ok(Value::Int(formatter(args, "numfmt_get_error_code")?.this.prop("__ecode").to_int()))
}

pub fn numfmt_get_error_message(args: &[Value]) -> Result<Value> {
    Ok(formatter(args, "numfmt_get_error_message")?.this.prop("__emsg"))
}

pub fn numfmt_parse(args: &[Value], outs: &mut [Value]) -> Result<Value> {
    let ctx = formatter(args, "numfmt_parse")?;
    let mut inner: Vec<Value> = args[1..].to_vec();
    inner.resize(3, Value::Null);
    if inner[1].is_null() {
        inner[1] = Value::Int(3);
    }
    inner[2] = std::mem::take(&mut outs[0]);
    let result = numfmt::parse_sync(&ctx, &mut inner);
    if args.len() > 3 {
        outs[0] = std::mem::take(&mut inner[2]);
    }
    result
}

pub fn numfmt_parse_currency(args: &[Value], outs: &mut [Value]) -> Result<Value> {
    let ctx = formatter(args, "numfmt_parse_currency")?;
    let mut inner: Vec<Value> = vec![arg(args, 1), std::mem::take(&mut outs[0]), std::mem::take(&mut outs[1])];
    let result = numfmt::parse_currency_sync(&ctx, &mut inner);
    outs[0] = std::mem::take(&mut inner[1]);
    if args.len() > 3 {
        outs[1] = std::mem::take(&mut inner[2]);
    }
    result
}

macro_rules! locale_functions {
    ($($name:ident => $key:literal),* $(,)?) => {
        $(
            pub fn $name(args: &[Value]) -> Result<Value> {
                Ok(locale::call($key, args).unwrap_or_default())
            }
        )*
    };
}

locale_functions! {
    locale_get_default => "getdefault",
    locale_set_default => "setdefault",
    locale_canonicalize => "canonicalize",
    locale_get_primary_language => "getprimarylanguage",
    locale_get_region => "getregion",
    locale_get_script => "getscript",
    locale_parse => "parselocale",
    locale_compose => "composelocale",
    locale_accept_from_http => "acceptfromhttp",
    locale_lookup => "lookup",
}

pub fn intl_get_error_code(_: &[Value]) -> Result<Value> {
    Ok(Value::Int(numfmt::last_error().0))
}

pub fn intl_get_error_message(_: &[Value]) -> Result<Value> {
    Ok(Value::Str(numfmt::last_error().1))
}

pub fn intl_is_failure(args: &[Value]) -> Result<Value> {
    Ok(Value::Bool(arg(args, 0).to_int() > 0))
}

pub fn intl_error_name(args: &[Value]) -> Result<Value> {
    Ok(Value::from(numfmt::error_name(arg(args, 0).to_int())))
}
