use std::cmp::Ordering;
use std::future::Future;

use php_rt::{Array, Key, Result, Value};

use crate::access::data_get_or_null;
use crate::collection::Collection;
use crate::collection_query::retrieve;
use crate::util::{arg, call2, int_or, is_closure, php_compare};

type Outcome = Option<Result<Value>>;

const SORT_NUMERIC: i64 = 1;
const SORT_STRING: i64 = 2;
const SORT_NATURAL: i64 = 6;
const SORT_FLAG_CASE: i64 = 8;

pub async fn call(c: &Collection, method: &str, a: &[Value]) -> Outcome {
    let items = c.items();
    match method {
        "sortBy" => Some(sort_by(c, &items, a, arg(a, 2).truthy()).await),
        "sortByDesc" => Some(sort_by(c, &items, &[arg(a, 0), arg(a, 1)], true).await),
        "sort" => Some(sort_values(c, &items, &arg(a, 0), false).await),
        "sortDesc" => Some(sort_values(c, &items, &arg(a, 0), true).await),
        "sortKeys" => Some(Ok(sort_keys(c, &items, int_or(a, 0, 0), arg(a, 1).truthy()))),
        "sortKeysDesc" => Some(Ok(sort_keys(c, &items, int_or(a, 0, 0), true))),
        "sortKeysUsing" => Some(sort_keys_using(c, &items, &arg(a, 0)).await),
        _ => None,
    }
}

pub fn natural_compare(a: &str, b: &str) -> Ordering {
    let (x, y) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0, 0);
    while i < x.len() && j < y.len() {
        if x[i].is_ascii_digit() && y[j].is_ascii_digit() {
            let (ni, nj) = (digit_run(x, i), digit_run(y, j));
            let order = compare_digit_runs(&x[i..ni], &y[j..nj]);
            if order != Ordering::Equal {
                return order;
            }
            i = ni;
            j = nj;
        } else {
            if x[i] != y[j] {
                return x[i].cmp(&y[j]);
            }
            i += 1;
            j += 1;
        }
    }
    (x.len() - i).cmp(&(y.len() - j))
}

fn digit_run(bytes: &[u8], from: usize) -> usize {
    let mut end = from;
    while end < bytes.len() && bytes[end].is_ascii_digit() {
        end += 1;
    }
    end
}

fn compare_digit_runs(a: &[u8], b: &[u8]) -> Ordering {
    let a = trim_zeros(a);
    let b = trim_zeros(b);
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

fn trim_zeros(run: &[u8]) -> &[u8] {
    let start = run.iter().position(|d| *d != b'0').unwrap_or(run.len());
    &run[start..]
}

pub fn compare_flagged(a: &Value, b: &Value, flags: i64) -> Ordering {
    let case_fold = flags & SORT_FLAG_CASE != 0;
    match flags & !SORT_FLAG_CASE {
        SORT_NUMERIC => a.to_float().partial_cmp(&b.to_float()).unwrap_or(Ordering::Equal),
        SORT_STRING => compare_strings(a, b, case_fold),
        SORT_NATURAL => {
            let (x, y) = (a.to_php_string(), b.to_php_string());
            if case_fold { natural_compare(&x.to_lowercase(), &y.to_lowercase()) } else { natural_compare(&x, &y) }
        }
        _ => php_compare(a, b),
    }
}

fn compare_strings(a: &Value, b: &Value, case_fold: bool) -> Ordering {
    let (x, y) = (a.to_php_string(), b.to_php_string());
    if case_fold { x.to_lowercase().cmp(&y.to_lowercase()) } else { x.cmp(&y) }
}

pub fn sign(value: &Value) -> Ordering {
    value.to_int().cmp(&0)
}

pub async fn merge_sort<T, F, Fut>(items: Vec<T>, compare: F) -> Result<Vec<T>>
where
    T: Clone,
    F: Fn(T, T) -> Fut,
    Fut: Future<Output = Result<Ordering>>,
{
    let mut current = items;
    let mut width = 1;
    while width < current.len() {
        let mut next = Vec::with_capacity(current.len());
        for chunk in current.chunks(width * 2) {
            let (left, right) = chunk.split_at(width.min(chunk.len()));
            merge_runs(left, right, &compare, &mut next).await?;
        }
        current = next;
        width *= 2;
    }
    Ok(current)
}

async fn merge_runs<T, F, Fut>(left: &[T], right: &[T], compare: &F, out: &mut Vec<T>) -> Result<()>
where
    T: Clone,
    F: Fn(T, T) -> Fut,
    Fut: Future<Output = Result<Ordering>>,
{
    let (mut i, mut j) = (0, 0);
    while i < left.len() && j < right.len() {
        if compare(left[i].clone(), right[j].clone()).await? == Ordering::Greater {
            out.push(right[j].clone());
            j += 1;
        } else {
            out.push(left[i].clone());
            i += 1;
        }
    }
    out.extend_from_slice(&left[i..]);
    out.extend_from_slice(&right[j..]);
    Ok(())
}

fn rebuild(pairs: Vec<(Key, Value)>) -> Array {
    Array::from_pairs(pairs)
}

async fn sort_by(c: &Collection, items: &Array, a: &[Value], descending: bool) -> Result<Value> {
    let spec = arg(a, 0);
    if matches!(spec, Value::Array(_)) && !is_closure(&spec) {
        return sort_by_many(c, items, &spec, int_or(a, 1, 0)).await;
    }
    let flags = int_or(a, 1, 0);
    let mut keyed: Vec<(Key, Value, Value)> = Vec::new();
    for (key, value) in items.iter() {
        keyed.push((key.clone(), value.clone(), retrieve(&spec, value, &key.to_value()).await?));
    }
    keyed.sort_by(|x, y| {
        let order = compare_flagged(&x.2, &y.2, flags);
        if descending { order.reverse() } else { order }
    });
    Ok(c.fresh(rebuild(keyed.into_iter().map(|(k, v, _)| (k, v)).collect())))
}

async fn sort_by_many(c: &Collection, items: &Array, comparisons: &Value, flags: i64) -> Result<Value> {
    let specs: Vec<Value> = comparisons.to_array().values().cloned().collect();
    let pairs: Vec<(Key, Value)> = crate::util::entries(items);
    let sorted = merge_sort(pairs, |x, y| {
        let specs = specs.clone();
        async move { compare_many(&specs, &x.1, &y.1, flags).await }
    })
    .await?;
    Ok(c.fresh(rebuild(sorted)))
}

async fn compare_many(specs: &[Value], a: &Value, b: &Value, flags: i64) -> Result<Ordering> {
    for spec in specs {
        let parts = wrap(spec);
        let prop = parts.first().cloned().unwrap_or_default();
        let ascending = direction_is_ascending(parts.get(1));
        let order = if is_closure(&prop) {
            sign(&call2(&prop, a.clone(), b.clone()).await?)
        } else {
            let (x, y) = (data_get_or_null(a, &prop), data_get_or_null(b, &prop));
            let (x, y) = if ascending { (x, y) } else { (y, x) };
            compare_flagged(&x, &y, flags)
        };
        if order != Ordering::Equal {
            return Ok(order);
        }
    }
    Ok(Ordering::Equal)
}

fn wrap(spec: &Value) -> Vec<Value> {
    match spec {
        Value::Array(a) if !is_closure(spec) => a.values().cloned().collect(),
        other => vec![other.clone()],
    }
}

fn direction_is_ascending(direction: Option<&Value>) -> bool {
    match direction {
        None => true,
        Some(Value::Bool(b)) => *b,
        Some(Value::Str(s)) => s == "asc",
        Some(_) => false,
    }
}

async fn sort_values(c: &Collection, items: &Array, callback: &Value, descending: bool) -> Result<Value> {
    let pairs = crate::util::entries(items);
    if is_closure(callback) {
        let cb = callback.clone();
        let sorted = merge_sort(pairs, |x, y| {
            let cb = cb.clone();
            async move { Ok(sign(&call2(&cb, x.1, y.1).await?)) }
        })
        .await?;
        return Ok(c.fresh(rebuild(sorted)));
    }
    let flags = callback.to_int();
    let mut pairs = pairs;
    pairs.sort_by(|x, y| {
        let order = compare_flagged(&x.1, &y.1, flags);
        if descending { order.reverse() } else { order }
    });
    Ok(c.fresh(rebuild(pairs)))
}

fn sort_keys(c: &Collection, items: &Array, flags: i64, descending: bool) -> Value {
    let mut pairs = crate::util::entries(items);
    pairs.sort_by(|x, y| {
        let order = compare_flagged(&x.0.to_value(), &y.0.to_value(), flags);
        if descending { order.reverse() } else { order }
    });
    c.fresh(rebuild(pairs))
}

async fn sort_keys_using(c: &Collection, items: &Array, callback: &Value) -> Result<Value> {
    let pairs = crate::util::entries(items);
    let cb = callback.clone();
    let sorted = merge_sort(pairs, |x, y| {
        let cb = cb.clone();
        async move { Ok(sign(&call2(&cb, x.0.to_value(), y.0.to_value()).await?)) }
    })
    .await?;
    Ok(c.fresh(rebuild(sorted)))
}
