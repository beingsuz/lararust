use php_rt::{Array, Key, Result, Value};

use crate::access::data_get_or_null;
use crate::collection::Collection;
use crate::util::{
    arg, array_of, array_search, call2, in_array, into_array_key, is_closure, resolve,
};

type Outcome = Option<Result<Value>>;

pub async fn call(c: &Collection, method: &str, a: &[Value]) -> Outcome {
    let items = c.items();
    match method {
        "first" => Some(first(&items, &arg(a, 0), arg(a, 1)).await),
        "random" => Some(random(c, &items, a)),
        "last" => Some(last(&items, &arg(a, 0), arg(a, 1)).await),
        "firstWhere" => Some(first_where(&items, a).await),
        "where" => Some(filter_where(c, &items, a).await),
        "whereStrict" => Some(filter_where(c, &items, &[arg(a, 0), Value::from("==="), arg(a, 1)]).await),
        "whereNull" => Some(filter_where(c, &items, &[arg(a, 0), Value::from("==="), Value::Null]).await),
        "whereNotNull" => Some(filter_where(c, &items, &[arg(a, 0), Value::from("!=="), Value::Null]).await),
        "whereIn" => Some(where_in(c, &items, a, true, false).await),
        "whereInStrict" => Some(where_in(c, &items, a, true, true).await),
        "whereNotIn" => Some(where_in(c, &items, a, false, false).await),
        "whereNotInStrict" => Some(where_in(c, &items, a, false, true).await),
        "whereBetween" => Some(where_between(c, &items, a, true).await),
        "whereNotBetween" => Some(where_between(c, &items, a, false).await),
        "contains" | "some" => Some(contains(&items, a).await),
        "containsStrict" => Some(Ok(Value::Bool(in_array(&arg(a, 0), &items, true)))),
        "doesntContain" => Some(contains(&items, a).await.map(|v| Value::Bool(!v.truthy()))),
        "search" => Some(search(&items, a).await),
        "pluck" => Some(pluck(c, &items, a).await),
        "keyBy" => Some(key_by(c, &items, &arg(a, 0)).await),
        "groupBy" => Some(group_by(c, &items, &arg(a, 0), arg(a, 1).truthy()).await),
        _ => None,
    }
}

pub async fn retrieve(spec: &Value, item: &Value, key: &Value) -> Result<Value> {
    if is_closure(spec) {
        return call2(spec, item.clone(), key.clone()).await;
    }
    Ok(data_get_or_null(item, spec))
}

async fn first(items: &Array, callback: &Value, default: Value) -> Result<Value> {
    if callback.is_null() {
        return match items.first() {
            Some((_, v)) => Ok(v.clone()),
            None => resolve(default).await,
        };
    }
    for (key, value) in items.iter() {
        if call2(callback, value.clone(), key.to_value()).await?.truthy() {
            return Ok(value.clone());
        }
    }
    resolve(default).await
}

async fn last(items: &Array, callback: &Value, default: Value) -> Result<Value> {
    if callback.is_null() {
        return match items.last() {
            Some((_, v)) => Ok(v.clone()),
            None => resolve(default).await,
        };
    }
    for (key, value) in items.iter().rev() {
        if call2(callback, value.clone(), key.to_value()).await?.truthy() {
            return Ok(value.clone());
        }
    }
    resolve(default).await
}

fn is_stringish(v: &Value) -> bool {
    match v {
        Value::Str(_) => true,
        Value::Object(o) => o.to_string().is_some(),
        _ => false,
    }
}

pub fn compare_with_operator(retrieved: &Value, operator: &str, value: &Value) -> bool {
    let strings = [retrieved, value].iter().filter(|v| is_stringish(v)).count();
    let objects = [retrieved, value].iter().filter(|v| matches!(v, Value::Object(_))).count();
    if strings < 2 && objects == 1 {
        return matches!(operator, "!=" | "<>" | "!==");
    }
    match operator {
        "!=" | "<>" => !retrieved.loose_eq(value),
        "<" => retrieved.lt(value),
        ">" => retrieved.gt(value),
        "<=" => retrieved.le(value),
        ">=" => retrieved.ge(value),
        "===" => retrieved.strict_eq(value),
        "!==" => !retrieved.strict_eq(value),
        "<=>" => retrieved.spaceship(value) != 0,
        _ => retrieved.loose_eq(value),
    }
}

pub struct WhereSpec {
    key: Value,
    operator: String,
    value: Value,
}

impl WhereSpec {
    pub fn parse(a: &[Value]) -> WhereSpec {
        let (operator, value) = match a.len() {
            0 | 1 => ("=".to_owned(), Value::Bool(true)),
            2 => ("=".to_owned(), arg(a, 1)),
            _ => (arg(a, 1).to_php_string(), arg(a, 2)),
        };
        WhereSpec { key: arg(a, 0), operator, value }
    }

    pub fn matches(&self, item: &Value) -> bool {
        let retrieved = data_get_or_null(item, &self.key);
        compare_with_operator(&retrieved, &self.operator, &self.value)
    }
}

async fn matcher(a: &[Value], item: &Value, key: &Value) -> Result<bool> {
    let first = arg(a, 0);
    if is_closure(&first) {
        return Ok(call2(&first, item.clone(), key.clone()).await?.truthy());
    }
    Ok(WhereSpec::parse(a).matches(item))
}

async fn filter_where(c: &Collection, items: &Array, a: &[Value]) -> Result<Value> {
    let mut out = Array::new();
    for (key, value) in items.iter() {
        if matcher(a, value, &key.to_value()).await? {
            out.insert_key(key.clone(), value.clone());
        }
    }
    Ok(c.fresh(out))
}

async fn first_where(items: &Array, a: &[Value]) -> Result<Value> {
    for (key, value) in items.iter() {
        if matcher(a, value, &key.to_value()).await? {
            return Ok(value.clone());
        }
    }
    Ok(Value::Null)
}

async fn where_in(c: &Collection, items: &Array, a: &[Value], keep: bool, strict: bool) -> Result<Value> {
    let key = arg(a, 0);
    let values = array_of(&arg(a, 1));
    let strict = strict || arg(a, 2).truthy();
    let mut out = Array::new();
    for (k, value) in items.iter() {
        if in_array(&data_get_or_null(value, &key), &values, strict) == keep {
            out.insert_key(k.clone(), value.clone());
        }
    }
    Ok(c.fresh(out))
}

async fn where_between(c: &Collection, items: &Array, a: &[Value], inside: bool) -> Result<Value> {
    let key = arg(a, 0);
    let bounds = array_of(&arg(a, 1));
    let low = bounds.first().map(|(_, v)| v.clone()).unwrap_or_default();
    let high = bounds.last().map(|(_, v)| v.clone()).unwrap_or_default();
    let mut out = Array::new();
    for (k, value) in items.iter() {
        let got = data_get_or_null(value, &key);
        let within = got.ge(&low) && got.le(&high);
        if within == inside {
            out.insert_key(k.clone(), value.clone());
        }
    }
    Ok(c.fresh(out))
}

async fn contains(items: &Array, a: &[Value]) -> Result<Value> {
    if a.len() == 1 && !is_closure(&arg(a, 0)) {
        return Ok(Value::Bool(in_array(&arg(a, 0), items, false)));
    }
    for (key, value) in items.iter() {
        if matcher(a, value, &key.to_value()).await? {
            return Ok(Value::Bool(true));
        }
    }
    Ok(Value::Bool(false))
}

async fn search(items: &Array, a: &[Value]) -> Result<Value> {
    let needle = arg(a, 0);
    if !is_closure(&needle) {
        let found = array_search(&needle, items, arg(a, 1).truthy());
        return Ok(found.map_or(Value::Bool(false), |k| k.to_value()));
    }
    for (key, value) in items.iter() {
        if call2(&needle, value.clone(), key.to_value()).await?.truthy() {
            return Ok(key.to_value());
        }
    }
    Ok(Value::Bool(false))
}

pub async fn pluck_values(items: &Array, value: &Value, key: &Value) -> Result<Array> {
    let mut out = Array::new();
    for (_, item) in items.iter() {
        let picked = pluck_one(value, item).await?;
        if key.is_null() {
            out.push(picked);
        } else {
            let resolved = pluck_one(key, item).await?;
            out.insert_key(into_array_key(&resolved), picked);
        }
    }
    Ok(out)
}

async fn pluck_one(spec: &Value, item: &Value) -> Result<Value> {
    if is_closure(spec) {
        return php_rt::invoke(spec, vec![item.clone()]).await;
    }
    Ok(data_get_or_null(item, spec))
}

async fn pluck(c: &Collection, items: &Array, a: &[Value]) -> Result<Value> {
    Ok(c.fresh(pluck_values(items, &arg(a, 0), &arg(a, 1)).await?))
}

async fn key_by(c: &Collection, items: &Array, spec: &Value) -> Result<Value> {
    let mut out = Array::new();
    for (key, item) in items.iter() {
        let resolved = retrieve(spec, item, &key.to_value()).await?;
        out.insert_key(into_array_key(&resolved), item.clone());
    }
    Ok(c.fresh(out))
}

fn group_key(raw: &Value) -> Key {
    match raw {
        Value::Bool(b) => Key::Int(i64::from(*b)),
        Value::Null => Key::Str(String::new()),
        other => into_array_key(other),
    }
}

async fn group_by(c: &Collection, items: &Array, spec: &Value, preserve: bool) -> Result<Value> {
    let (current, rest) = split_group_spec(spec);
    let mut groups: Vec<(Key, Array)> = Vec::new();
    for (key, item) in items.iter() {
        let resolved = retrieve(&current, item, &key.to_value()).await?;
        let group_keys: Vec<Value> = match &resolved {
            Value::Array(a) => a.values().cloned().collect(),
            other => vec![other.clone()],
        };
        for raw in group_keys {
            let gk = group_key(&raw);
            let slot = match groups.iter().position(|(k, _)| *k == gk) {
                Some(i) => i,
                None => {
                    groups.push((gk, Array::new()));
                    groups.len() - 1
                }
            };
            if preserve {
                groups[slot].1.insert_key(key.clone(), item.clone());
            } else {
                groups[slot].1.push(item.clone());
            }
        }
    }
    let mut out = Array::new();
    for (k, group) in groups {
        let mut value = c.fresh(group);
        if let Some(next) = &rest {
            value = nested_group(&value, next, preserve).await?;
        }
        out.insert_key(k, value);
    }
    Ok(c.fresh(out))
}

fn split_group_spec(spec: &Value) -> (Value, Option<Value>) {
    match spec {
        Value::Array(parts) if !is_closure(spec) => {
            let mut rest = (**parts).clone();
            let first = rest.shift().unwrap_or_default();
            let rest = (!rest.is_empty()).then(|| Value::from(rest));
            (first, rest)
        }
        other => (other.clone(), None),
    }
}

async fn nested_group(group: &Value, next: &Value, preserve: bool) -> Result<Value> {
    group.call("groupBy", vec![next.clone(), Value::Bool(preserve)]).await
}

fn random(c: &Collection, items: &Array, a: &[Value]) -> Result<Value> {
    let number = arg(a, 0);
    let requested = if number.is_null() { 1 } else { number.to_int() };
    let count = items.len() as i64;
    if requested > count {
        return Err(php_rt::Error::of(
            "InvalidArgumentException",
            format!("You requested {requested} items, but there are only {count} items available."),
        ));
    }
    if count == 0 || (!number.is_null() && requested <= 0) {
        return Ok(if number.is_null() { Value::Null } else { c.fresh(Array::new()) });
    }
    let entries: Vec<(Key, Value)> = items.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    let picked = crate::random::pick_keys(entries.len(), requested as usize);
    if number.is_null() {
        return Ok(entries[picked[0]].1.clone());
    }
    let preserve = arg(a, 1).truthy();
    let mut out = Array::new();
    for index in picked {
        let (key, value) = &entries[index];
        if preserve {
            out.insert_key(key.clone(), value.clone());
        } else {
            out.push(value.clone());
        }
    }
    Ok(c.fresh(out))
}
