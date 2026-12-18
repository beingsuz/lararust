use crate::class::{ClassDef, block_on, insert_class, put};
use crate::{Array, Key, Result, Value};

const NAMED_CLASS: &str = "__LararustNamedArgs";

static NAMED: ClassDef = ClassDef { is_final: true, ..ClassDef::new(NAMED_CLASS) };

pub fn register() {
    insert_class(&NAMED);
}

pub fn sentinel(items: Array) -> Value {
    let Ok(object) = block_on(crate::class::bare(&NAMED)) else { return Value::Null };
    put(&object, "__items", Value::from(items));
    object
}

fn is_sentinel(value: &Value) -> bool {
    matches!(value, Value::Object(o) if o.class() == NAMED_CLASS)
}

pub fn has_named(args: &[Value]) -> bool {
    args.last().is_some_and(is_sentinel)
}

fn named_items(value: &Value) -> Array {
    match value.prop("__items") {
        Value::Array(items) => (*items).clone(),
        _ => Array::new(),
    }
}

pub fn merge(args: &[Value]) -> Array {
    let mut items = Array::new();
    let (named, positional) = match args.split_last() {
        Some((last, rest)) if is_sentinel(last) => (Some(last), rest),
        _ => (None, args),
    };
    for value in positional {
        items.push(value.clone());
    }
    if let Some(named) = named {
        for (key, value) in named_items(named).iter() {
            items.insert(Value::from(key.clone()), value.clone());
        }
    }
    items
}

pub fn variadic_args(args: &[Value], from: usize) -> Value {
    let named = args.last().filter(|v| is_sentinel(v));
    let end = if named.is_some() { args.len() - 1 } else { args.len() };
    let mut items = Array::new();
    for value in args.get(from..end).unwrap_or_default() {
        items.push(value.clone());
    }
    if let Some(named) = named {
        for (key, value) in named_items(named).iter() {
            items.insert(Value::from(key.clone()), value.clone());
        }
    }
    Value::from(items)
}

pub fn split_spread(items: &Array) -> (Vec<Value>, Option<Value>) {
    let mut positional = Vec::new();
    let mut named = Array::new();
    for (key, value) in items.iter() {
        match key {
            Key::Int(_) => positional.push(value.clone()),
            Key::Str(_) => {
                named.insert(Value::from(key.clone()), value.clone());
            }
        }
    }
    let sentinel = (!named.is_empty()).then(|| sentinel(named));
    (positional, sentinel)
}

pub async fn resolve_method(class_name: &str, method: &str, args: Vec<Value>) -> Result<Vec<Value>> {
    if !has_named(&args) {
        return Ok(args);
    }
    crate::reflection::order_named(class_name, method, Value::from(merge(&args))).await
}

pub fn from_array(args: Value) -> Vec<Value> {
    match args {
        Value::Array(items) if items.is_list() => items.values().cloned().collect(),
        Value::Array(items) => {
            let (mut positional, named) = split_spread(&items);
            positional.extend(named);
            positional
        }
        _ => Vec::new(),
    }
}

pub fn args_array(args: Vec<Value>) -> Value {
    if has_named(&args) { Value::from(merge(&args)) } else { Value::from(args) }
}
