use std::sync::Arc;

use php_rt::{Array, Key, Result, Value};

use crate::collection::Collection;
use crate::collection_query::{WhereSpec, retrieve};
use crate::util::{arg, array_merge, call2, into_array_key, is_closure, php_compare, unwrap_items};

type Outcome = Option<Result<Value>>;

pub async fn call(c: &Collection, method: &str, a: &[Value]) -> Outcome {
    if let Some(r) = transforming(c, method, a).await {
        return Some(r);
    }
    if let Some(r) = aggregating(c, method, a).await {
        return Some(r);
    }
    controlling(c, method, a).await
}

pub async fn map_values(items: &Array, callback: &Value) -> Result<Array> {
    let mut out = Array::new();
    for (key, value) in items.iter() {
        out.insert_key(key.clone(), call2(callback, value.clone(), key.to_value()).await?);
    }
    Ok(out)
}

async fn transforming(c: &Collection, method: &str, a: &[Value]) -> Outcome {
    let items = c.items();
    let callback = arg(a, 0);
    match method {
        "map" => Some(map_values(&items, &callback).await.map(|m| c.fresh(m))),
        "mapWithKeys" => Some(map_with_keys(c, &items, &callback).await),
        "flatMap" => Some(flat_map(c, &items, &callback).await),
        "filter" => Some(filter(c, &items, &callback).await),
        "reject" => Some(reject(c, &items, &callback).await),
        "unique" => Some(unique(c, &items, a).await),
        "partition" => Some(partition(c, &items, a).await),
        "countBy" => Some(count_by(c, &items, &callback).await),
        "transform" => Some(transform(c, &items, &callback).await),
        _ => None,
    }
}

async fn map_with_keys(c: &Collection, items: &Array, callback: &Value) -> Result<Value> {
    let mut out = Array::new();
    for (key, value) in items.iter() {
        let pair = call2(callback, value.clone(), key.to_value()).await?;
        for (k, v) in pair.to_array().iter() {
            out.insert_key(k.clone(), v.clone());
        }
    }
    Ok(c.fresh(out))
}

async fn flat_map(c: &Collection, items: &Array, callback: &Value) -> Result<Value> {
    let mapped = map_values(items, callback).await?;
    let arrays: Vec<Arc<Array>> = mapped
        .values()
        .filter_map(|v| match unwrap_items(v) {
            Value::Array(a) => Some(a),
            _ => None,
        })
        .collect();
    let refs: Vec<&Array> = arrays.iter().map(|a| a.as_ref()).collect();
    Ok(c.fresh(array_merge(&refs)))
}

async fn filter(c: &Collection, items: &Array, callback: &Value) -> Result<Value> {
    let mut out = Array::new();
    for (key, value) in items.iter() {
        let keep = if callback.is_null() {
            value.truthy()
        } else {
            call2(callback, value.clone(), key.to_value()).await?.truthy()
        };
        if keep {
            out.insert_key(key.clone(), value.clone());
        }
    }
    Ok(c.fresh(out))
}

async fn reject(c: &Collection, items: &Array, callback: &Value) -> Result<Value> {
    let callable = is_closure(callback);
    let mut out = Array::new();
    for (key, value) in items.iter() {
        let drop = if callable {
            call2(callback, value.clone(), key.to_value()).await?.truthy()
        } else {
            value.loose_eq(callback)
        };
        if !drop {
            out.insert_key(key.clone(), value.clone());
        }
    }
    Ok(c.fresh(out))
}

async fn unique(c: &Collection, items: &Array, a: &[Value]) -> Result<Value> {
    let strict = arg(a, 1).truthy();
    let mut seen: Vec<Value> = Vec::new();
    let mut out = Array::new();
    for (key, value) in items.iter() {
        let id = if arg(a, 0).is_null() { value.clone() } else { retrieve(&arg(a, 0), value, &key.to_value()).await? };
        let exists = seen.iter().any(|s| if strict { s.strict_eq(&id) } else { s.loose_eq(&id) });
        if !exists {
            seen.push(id);
            out.insert_key(key.clone(), value.clone());
        }
    }
    Ok(c.fresh(out))
}

async fn partition(c: &Collection, items: &Array, a: &[Value]) -> Result<Value> {
    let mut passed = Array::new();
    let mut failed = Array::new();
    for (key, value) in items.iter() {
        let target = if truthy_for(a, value, key).await? { &mut passed } else { &mut failed };
        target.insert_key(key.clone(), value.clone());
    }
    Ok(c.fresh(Array::from_values([c.fresh(passed), c.fresh(failed)])))
}

async fn truthy_for(a: &[Value], value: &Value, key: &Key) -> Result<bool> {
    let first = arg(a, 0);
    if a.len() == 1 {
        return Ok(retrieve(&first, value, &key.to_value()).await?.truthy());
    }
    Ok(WhereSpec::parse(a).matches(value))
}

async fn count_by(c: &Collection, items: &Array, callback: &Value) -> Result<Value> {
    let mut out = Array::new();
    for (key, value) in items.iter() {
        let group = if callback.is_null() { value.clone() } else { call2(callback, value.clone(), key.to_value()).await? };
        let slot = out.entry_mut(&into_array_key(&group).to_value());
        *slot = Value::Int(slot.to_int() + 1);
    }
    Ok(c.fresh(out))
}

async fn transform(c: &Collection, items: &Array, callback: &Value) -> Result<Value> {
    c.replace(map_values(items, callback).await?);
    Ok(c.this())
}

async fn aggregating(c: &Collection, method: &str, a: &[Value]) -> Outcome {
    let items = c.items();
    let spec = arg(a, 0);
    match method {
        "sum" => Some(sum(&items, &spec).await),
        "avg" | "average" => Some(avg(&items, &spec).await),
        "min" => Some(extreme(&items, &spec, true).await),
        "max" => Some(extreme(&items, &spec, false).await),
        "reduce" => Some(reduce(&items, &spec, arg(a, 1)).await),
        "median" => Some(median(c, &items, &spec).await),
        _ => None,
    }
}

async fn sum(items: &Array, spec: &Value) -> Result<Value> {
    let mut total = Value::Int(0);
    for (key, value) in items.iter() {
        let resolved = if spec.is_null() { value.clone() } else { retrieve(spec, value, &key.to_value()).await? };
        total = total.add(&resolved)?;
    }
    Ok(total)
}

async fn avg(items: &Array, spec: &Value) -> Result<Value> {
    let mut total = Value::Int(0);
    let mut count = 0;
    for (key, value) in items.iter() {
        let resolved = retrieve(spec, value, &key.to_value()).await?;
        if !resolved.is_null() {
            total = total.add(&resolved)?;
            count += 1;
        }
    }
    if count == 0 {
        return Ok(Value::Null);
    }
    total.div(&Value::Int(count))
}

async fn extreme(items: &Array, spec: &Value, smallest: bool) -> Result<Value> {
    let mut best = Value::Null;
    for (key, value) in items.iter() {
        let resolved = retrieve(spec, value, &key.to_value()).await?;
        if resolved.is_null() {
            continue;
        }
        let better = best.is_null() || if smallest { resolved.lt(&best) } else { resolved.gt(&best) };
        if better {
            best = resolved;
        }
    }
    Ok(best)
}

async fn reduce(items: &Array, callback: &Value, initial: Value) -> Result<Value> {
    let mut carry = initial;
    for (key, value) in items.iter() {
        carry = php_rt::invoke(callback, vec![carry, value.clone(), key.to_value()]).await?;
    }
    Ok(carry)
}

async fn median(c: &Collection, items: &Array, spec: &Value) -> Result<Value> {
    let mut values = Vec::new();
    for (key, value) in items.iter() {
        let resolved = if spec.is_null() { value.clone() } else { retrieve(spec, value, &key.to_value()).await? };
        if !resolved.is_null() {
            values.push(resolved);
        }
    }
    values.sort_by(php_compare);
    if values.is_empty() {
        return Ok(Value::Null);
    }
    let middle = values.len() / 2;
    if values.len() % 2 == 1 {
        return Ok(values[middle].clone());
    }
    let pair = c.fresh(Array::from_values([values[middle - 1].clone(), values[middle].clone()]));
    pair.call("avg", Vec::new()).await
}

async fn controlling(c: &Collection, method: &str, a: &[Value]) -> Outcome {
    let items = c.items();
    let callback = arg(a, 0);
    match method {
        "each" => Some(each(c, &items, &callback).await),
        "every" => Some(every(&items, a).await),
        "pipe" => Some(php_rt::invoke(&callback, vec![c.this()]).await),
        "tap" => Some(php_rt::invoke(&callback, vec![c.this()]).await.map(|_| c.this())),
        "when" => Some(when(c, a, true).await),
        "unless" => Some(when(c, a, false).await),
        _ => None,
    }
}

async fn each(c: &Collection, items: &Array, callback: &Value) -> Result<Value> {
    for (key, value) in items.iter() {
        let out = call2(callback, value.clone(), key.to_value()).await?;
        if matches!(out, Value::Bool(false)) {
            break;
        }
    }
    Ok(c.this())
}

async fn every(items: &Array, a: &[Value]) -> Result<Value> {
    for (key, value) in items.iter() {
        if !truthy_for(a, value, key).await? {
            return Ok(Value::Bool(false));
        }
    }
    Ok(Value::Bool(true))
}

async fn when(c: &Collection, a: &[Value], expect: bool) -> Result<Value> {
    let mut condition = arg(a, 0);
    if is_closure(&condition) {
        condition = php_rt::invoke(&condition, vec![c.this()]).await?;
    }
    let branch = if condition.truthy() == expect { arg(a, 1) } else { arg(a, 2) };
    if branch.is_null() {
        return Ok(c.this());
    }
    let out = php_rt::invoke(&branch, vec![c.this(), condition]).await?;
    Ok(if out.is_null() { c.this() } else { out })
}
