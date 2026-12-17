mod access;
mod arr;
mod ascii;
mod ascii_table;
mod carbon;
mod carbon_diff;
mod carbon_ops;
mod carbon_query;
mod carbon_static;
mod collection;
mod collection_basic;
mod collection_callbacks;
mod collection_query;
mod collection_sort;
mod currency_table;
mod date_format;
mod date_parse;
mod datetime;
mod helpers;
mod html_entities;
mod inflector;
mod inflector_rules;
mod number;
mod random;
mod str;
mod strcase;
mod strfns;
mod stringable;
mod util;
mod width_table;

use php_rt::{Result, Value};

pub use carbon::set_test_now;

pub async fn static_call(class: &str, method: &str, args: Vec<Value>) -> Option<Result<Value>> {
    let class = class.trim_start_matches('\\');
    let outcome = match class {
        "Illuminate\\Support\\Str" => str::call(method, &args),
        "Illuminate\\Support\\Arr" => arr::call(method, args).await,
        "Illuminate\\Support\\Collection" => collection_static(method, &args).await,
        "Illuminate\\Support\\Number" => number::call(method, &args),
        "Carbon\\Carbon" | "Illuminate\\Support\\Carbon" => carbon_static::call(method, &args),
        _ => return None,
    };
    Some(outcome.unwrap_or_else(|| Err(undefined_method(class, method))))
}

fn undefined_method(class: &str, method: &str) -> php_rt::Error {
    php_rt::Error::of("BadMethodCallException", format!("Call to undefined method {class}::{method}()"))
}

pub async fn function(name: &str, args: Vec<Value>) -> Option<Result<Value>> {
    helpers::call(name.trim_start_matches('\\'), args).await
}

pub fn collection(items: Value) -> Value {
    helpers::collection(items)
}

pub fn carbon_from_timestamp(secs: i64) -> Value {
    carbon::carbon_from_timestamp(secs)
}

async fn collection_static(method: &str, args: &[Value]) -> Option<Result<Value>> {
    let first = util::arg(args, 0);
    match method {
        "make" => Some(Ok(helpers::collection(first))),
        "wrap" => Some(Ok(wrap(first))),
        "times" => Some(times(args).await),
        _ => None,
    }
}

fn wrap(value: Value) -> Value {
    match value {
        v if util::is_collection(&v) => helpers::collection(v),
        Value::Null => helpers::collection(Value::Null),
        Value::Array(_) => helpers::collection(value),
        other => helpers::collection(util::list(vec![other])),
    }
}

async fn times(args: &[Value]) -> Result<Value> {
    let count = util::int_or(args, 0, 0);
    let callback = util::arg(args, 1);
    let mut items = Vec::new();
    for i in 1..=count.max(0) {
        items.push(if callback.is_null() { Value::Int(i) } else { php_rt::invoke(&callback, vec![Value::Int(i)]).await? });
    }
    Ok(helpers::collection(util::list(items)))
}

pub use random::{random_bytes, set_deterministic};
