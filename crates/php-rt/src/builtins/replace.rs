use std::sync::Arc;

use super::args::Args;
use super::util::{find_bytes, str_value};
use crate::{Array, Error, Result, Value};

fn replace_bytes(subject: &[u8], search: &[u8], with: &[u8], fold_case: bool) -> Vec<u8> {
    if search.is_empty() {
        return subject.to_vec();
    }
    let (haystack, needle) = if fold_case {
        (subject.to_ascii_lowercase(), search.to_ascii_lowercase())
    } else {
        (subject.to_vec(), search.to_vec())
    };
    let mut out = Vec::with_capacity(subject.len());
    let mut at = 0;
    while let Some(found) = find_bytes(&haystack, &needle, at) {
        out.extend_from_slice(&subject[at..found]);
        out.extend_from_slice(with);
        at = found + needle.len();
    }
    out.extend_from_slice(&subject[at..]);
    out
}

fn string_list(value: &Value) -> Result<Vec<Vec<u8>>> {
    value.to_array().values().map(|v| v.try_to_string().map(crate::bytes::into_bytes)).collect()
}

struct Rules {
    searches: Vec<Vec<u8>>,
    replacements: Vec<Vec<u8>>,
    single_replacement: Option<Vec<u8>>,
    fold_case: bool,
}

impl Rules {
    fn apply(&self, subject: &str) -> Vec<u8> {
        let mut current = crate::bytes::to_bytes(subject).into_owned();
        for (i, search) in self.searches.iter().enumerate() {
            let with = match &self.single_replacement {
                Some(single) => single.clone(),
                None => self.replacements.get(i).cloned().unwrap_or_default(),
            };
            current = replace_bytes(&current, search, &with, self.fold_case);
        }
        current
    }
}

fn build_rules(name: &'static str, a: &Args, fold_case: bool) -> Result<Rules> {
    let search = a.value(0);
    let replace = a.value(1);
    let searching_with_array = matches!(search, Value::Array(_));
    if !searching_with_array && matches!(replace, Value::Array(_)) {
        return Err(Error::type_error(format!(
            "{name}(): Argument #2 ($replace) must be of type string when argument #1 ($search) is a string"
        )));
    }
    let searches = if searching_with_array { string_list(&search)? } else { vec![crate::bytes::into_bytes(search.try_to_string()?)] };
    let (replacements, single) = match &replace {
        Value::Array(_) => (string_list(&replace)?, None),
        other => (Vec::new(), Some(crate::bytes::into_bytes(other.try_to_string()?))),
    };
    Ok(Rules { searches, replacements, single_replacement: single, fold_case })
}

fn replace_in(name: &'static str, args: &[Value], fold_case: bool) -> Result<Value> {
    let a = Args::checked(name, args)?;
    let rules = build_rules(name, &a, fold_case)?;
    match a.value(2) {
        Value::Array(subjects) => {
            let mut out = Array::new();
            for (key, item) in subjects.iter() {
                out.insert_key(key.clone(), str_value(rules.apply(&item.to_php_string())));
            }
            Ok(Value::Array(Arc::new(out)))
        }
        other => Ok(str_value(rules.apply(&other.try_to_string()?))),
    }
}

pub fn str_replace(args: &[Value]) -> Result<Value> {
    replace_in("str_replace", args, false)
}

pub fn str_ireplace(args: &[Value]) -> Result<Value> {
    replace_in("str_ireplace", args, true)
}
