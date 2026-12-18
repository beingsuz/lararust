use std::cmp::Ordering;

use crate::{Key, Result, Value};

pub type Entry = (Key, Value);

fn merge_runs<T: Clone>(
    left: &[T],
    right: &[T],
    out: &mut Vec<T>,
    mut compare: impl FnMut(&T, &T) -> Result<Ordering>,
) -> Result<()> {
    let (mut i, mut j) = (0, 0);
    while i < left.len() && j < right.len() {
        if compare(&right[j], &left[i])? == Ordering::Less {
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

pub fn stable_sort<T: Clone>(
    mut items: Vec<T>,
    mut compare: impl FnMut(&T, &T) -> Result<Ordering>,
) -> Result<Vec<T>> {
    let mut width = 1;
    while width < items.len() {
        let mut merged = Vec::with_capacity(items.len());
        for chunk in items.chunks(width * 2) {
            let (left, right) = chunk.split_at(width.min(chunk.len()));
            merge_runs(left, right, &mut merged, &mut compare)?;
        }
        items = merged;
        width *= 2;
    }
    Ok(items)
}

pub async fn stable_sort_async<T: Clone, F>(mut items: Vec<T>, compare: F) -> Result<Vec<T>>
where
    F: Fn(T, T) -> crate::BoxFuture<'static, Result<Ordering>>,
{
    let mut width = 1;
    while width < items.len() {
        let mut merged = Vec::with_capacity(items.len());
        for chunk in items.chunks(width * 2) {
            let (left, right) = chunk.split_at(width.min(chunk.len()));
            let (mut i, mut j) = (0, 0);
            while i < left.len() && j < right.len() {
                if compare(right[j].clone(), left[i].clone()).await? == Ordering::Less {
                    merged.push(right[j].clone());
                    j += 1;
                } else {
                    merged.push(left[i].clone());
                    i += 1;
                }
            }
            merged.extend_from_slice(&left[i..]);
            merged.extend_from_slice(&right[j..]);
        }
        items = merged;
        width *= 2;
    }
    Ok(items)
}

pub fn natural_compare(a: &str, b: &str, fold_case: bool) -> Ordering {
    let (a, b) = if fold_case { (a.to_ascii_lowercase(), b.to_ascii_lowercase()) } else { (a.into(), b.into()) };
    let (x, y) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0, 0);
    while i < x.len() && j < y.len() {
        if x[i].is_ascii_digit() && y[j].is_ascii_digit() {
            let (si, sj) = (i, j);
            while i < x.len() && x[i].is_ascii_digit() {
                i += 1;
            }
            while j < y.len() && y[j].is_ascii_digit() {
                j += 1;
            }
            let (dx, dy) = (trim_zeros(&x[si..i]), trim_zeros(&y[sj..j]));
            match dx.len().cmp(&dy.len()).then_with(|| dx.cmp(dy)) {
                Ordering::Equal => continue,
                other => return other,
            }
        }
        match x[i].cmp(&y[j]) {
            Ordering::Equal => {
                i += 1;
                j += 1;
            }
            other => return other,
        }
    }
    (x.len() - i).cmp(&(y.len() - j))
}

fn trim_zeros(digits: &[u8]) -> &[u8] {
    let start = digits.iter().position(|d| *d != b'0').unwrap_or(digits.len());
    &digits[start..]
}

pub fn flag_compare(a: &Value, b: &Value, flags: i64) -> Ordering {
    let fold = flags & 8 != 0;
    match flags & !8 {
        1 => a.to_float().partial_cmp(&b.to_float()).unwrap_or(Ordering::Equal),
        2 | 5 if fold => a.to_php_string().to_ascii_lowercase().cmp(&b.to_php_string().to_ascii_lowercase()),
        2 | 5 => a.to_php_string().cmp(&b.to_php_string()),
        6 => natural_compare(&a.to_php_string(), &b.to_php_string(), fold),
        _ => a.compare(b).unwrap_or(Ordering::Greater),
    }
}
