use std::collections::BTreeMap;
use std::fmt;
use std::future::Future;

use indexmap::IndexMap;
use serde_json::{Map, Value, json};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WireError {
    Empty,
    Type(&'static str),
    Path(String),
}

impl fmt::Display for WireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("empty value for a typed property"),
            Self::Type(expected) => write!(f, "expected {expected}"),
            Self::Path(path) => write!(f, "no property at {path}"),
        }
    }
}

impl std::error::Error for WireError {}

pub trait Wire: Sized + Send + Sync {
    fn dehydrate(&self) -> Value;

    fn hydrate(value: Value) -> Result<Self, WireError>;

    fn from_plain(value: Value) -> Result<Self, WireError>;

    fn update(&mut self, path: &[&str], value: Value) -> Result<(), WireError> {
        if path.is_empty() {
            *self = Self::from_plain(value)?;
            return Ok(());
        }
        let mut plain = plain(self.dehydrate());
        set_path(&mut plain, path, value)?;
        *self = Self::from_plain(plain)?;
        Ok(())
    }

    fn load(&mut self) -> impl Future<Output = laravel::Result<()>> + Send {
        async { Ok(()) }
    }
}

pub fn arr(value: Value) -> Value {
    json!([value, {"s": "arr"}])
}

pub fn untuple(value: Value) -> Value {
    match value {
        Value::Array(mut items) if items.len() == 2 && items[1].get("s").is_some_and(Value::is_string) => {
            items.swap_remove(0)
        }
        other => other,
    }
}

pub fn plain(value: Value) -> Value {
    match untuple(value) {
        Value::Array(items) => Value::Array(items.into_iter().map(plain).collect()),
        Value::Object(map) => Value::Object(map.into_iter().map(|(k, v)| (k, plain(v))).collect()),
        other => other,
    }
}

pub fn set_path(target: &mut Value, path: &[&str], value: Value) -> Result<(), WireError> {
    let Some((first, rest)) = path.split_first() else {
        *target = value;
        return Ok(());
    };
    let remove = rest.is_empty() && value.as_str() == Some("__rm__");
    match target {
        Value::Array(items) => {
            let index: usize = first.parse().map_err(|_| WireError::Path((*first).to_owned()))?;
            if remove {
                if index < items.len() {
                    items.remove(index);
                }
                return Ok(());
            }
            while items.len() <= index {
                items.push(Value::Null);
            }
            set_path(&mut items[index], rest, value)
        }
        Value::Object(map) => {
            if remove {
                map.shift_remove(*first);
                return Ok(());
            }
            set_path(map.entry((*first).to_owned()).or_insert(Value::Null), rest, value)
        }
        other => {
            *other = Value::Object(Map::new());
            set_path(other, path, value)
        }
    }
}

fn items(value: Value) -> Result<Vec<Value>, WireError> {
    match untuple(value) {
        Value::Array(items) => Ok(items),
        Value::Object(map) => Ok(map.into_iter().map(|(_, v)| v).collect()),
        Value::Null => Ok(Vec::new()),
        _ => Err(WireError::Type("array")),
    }
}

fn entries(value: Value) -> Result<Vec<(String, Value)>, WireError> {
    match untuple(value) {
        Value::Object(map) => Ok(map.into_iter().collect()),
        Value::Array(items) => Ok(items.into_iter().enumerate().map(|(i, v)| (i.to_string(), v)).collect()),
        Value::Null => Ok(Vec::new()),
        _ => Err(WireError::Type("array")),
    }
}

impl Wire for String {
    fn dehydrate(&self) -> Value {
        Value::String(self.clone())
    }

    fn hydrate(value: Value) -> Result<Self, WireError> {
        Self::from_plain(value)
    }

    fn from_plain(value: Value) -> Result<Self, WireError> {
        match value {
            Value::String(s) => Ok(s),
            Value::Number(n) => Ok(n.to_string()),
            Value::Bool(b) => Ok(if b { "1".into() } else { String::new() }),
            Value::Null => Err(WireError::Empty),
            _ => Err(WireError::Type("string")),
        }
    }
}

impl Wire for bool {
    fn dehydrate(&self) -> Value {
        Value::Bool(*self)
    }

    fn hydrate(value: Value) -> Result<Self, WireError> {
        Self::from_plain(value)
    }

    fn from_plain(value: Value) -> Result<Self, WireError> {
        match value {
            Value::Bool(b) => Ok(b),
            Value::String(s) => Ok(!(s.is_empty() || s == "0")),
            Value::Number(n) => Ok(n.as_f64().is_some_and(|f| f != 0.0)),
            Value::Null => Err(WireError::Empty),
            _ => Err(WireError::Type("bool")),
        }
    }
}

macro_rules! integer {
    ($($t:ty),*) => {$(
        impl Wire for $t {
            fn dehydrate(&self) -> Value {
                json!(*self)
            }

            fn hydrate(value: Value) -> Result<Self, WireError> {
                Self::from_plain(value)
            }

            fn from_plain(value: Value) -> Result<Self, WireError> {
                match value {
                    Value::Number(n) => n
                        .as_i64()
                        .and_then(|i| <$t>::try_from(i).ok())
                        .or_else(|| n.as_u64().and_then(|u| <$t>::try_from(u).ok()))
                        .or_else(|| n.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as $t))
                        .ok_or(WireError::Type("integer")),
                    Value::String(s) if s.is_empty() => Err(WireError::Empty),
                    Value::String(s) => s.trim().parse().map_err(|_| WireError::Type("integer")),
                    Value::Bool(b) => Ok(<$t>::from(b)),
                    Value::Null => Err(WireError::Empty),
                    _ => Err(WireError::Type("integer")),
                }
            }
        }
    )*};
}

integer!(i32, i64, u8, u32, u64, usize);

impl Wire for f64 {
    fn dehydrate(&self) -> Value {
        json!(*self)
    }

    fn hydrate(value: Value) -> Result<Self, WireError> {
        Self::from_plain(value)
    }

    fn from_plain(value: Value) -> Result<Self, WireError> {
        match value {
            Value::Number(n) => n.as_f64().ok_or(WireError::Type("float")),
            Value::String(s) if s.is_empty() => Err(WireError::Empty),
            Value::String(s) => s.trim().parse().map_err(|_| WireError::Type("float")),
            Value::Null => Err(WireError::Empty),
            _ => Err(WireError::Type("float")),
        }
    }
}

impl<T: Wire> Wire for Option<T> {
    fn dehydrate(&self) -> Value {
        self.as_ref().map_or(Value::Null, Wire::dehydrate)
    }

    fn hydrate(value: Value) -> Result<Self, WireError> {
        match value {
            Value::Null => Ok(None),
            value => T::hydrate(value).map(Some),
        }
    }

    fn from_plain(value: Value) -> Result<Self, WireError> {
        match value {
            Value::Null => Ok(None),
            value => match T::from_plain(value) {
                Err(WireError::Empty) => Ok(None),
                other => other.map(Some),
            },
        }
    }

    async fn load(&mut self) -> laravel::Result<()> {
        match self {
            Some(inner) => inner.load().await,
            None => Ok(()),
        }
    }
}

impl<T: Wire> Wire for Vec<T> {
    fn dehydrate(&self) -> Value {
        arr(Value::Array(self.iter().map(Wire::dehydrate).collect()))
    }

    fn hydrate(value: Value) -> Result<Self, WireError> {
        items(value)?.into_iter().map(T::hydrate).collect()
    }

    fn from_plain(value: Value) -> Result<Self, WireError> {
        items(value)?.into_iter().map(T::from_plain).collect()
    }

    async fn load(&mut self) -> laravel::Result<()> {
        for item in self.iter_mut() {
            item.load().await?;
        }
        Ok(())
    }
}

impl<T: Wire> Wire for IndexMap<String, T> {
    fn dehydrate(&self) -> Value {
        arr(Value::Object(self.iter().map(|(k, v)| (k.clone(), v.dehydrate())).collect()))
    }

    fn hydrate(value: Value) -> Result<Self, WireError> {
        entries(value)?.into_iter().map(|(k, v)| Ok((k, T::hydrate(v)?))).collect()
    }

    fn from_plain(value: Value) -> Result<Self, WireError> {
        entries(value)?.into_iter().map(|(k, v)| Ok((k, T::from_plain(v)?))).collect()
    }

    async fn load(&mut self) -> laravel::Result<()> {
        for item in self.values_mut() {
            item.load().await?;
        }
        Ok(())
    }
}

impl<T: Wire> Wire for BTreeMap<String, T> {
    fn dehydrate(&self) -> Value {
        arr(Value::Object(self.iter().map(|(k, v)| (k.clone(), v.dehydrate())).collect()))
    }

    fn hydrate(value: Value) -> Result<Self, WireError> {
        entries(value)?.into_iter().map(|(k, v)| Ok((k, T::hydrate(v)?))).collect()
    }

    fn from_plain(value: Value) -> Result<Self, WireError> {
        entries(value)?.into_iter().map(|(k, v)| Ok((k, T::from_plain(v)?))).collect()
    }

    async fn load(&mut self) -> laravel::Result<()> {
        for item in self.values_mut() {
            item.load().await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrays_are_synth_tuples() {
        let list = vec!["a".to_owned()];
        assert_eq!(list.dehydrate(), json!([["a"], {"s": "arr"}]));
        assert_eq!(Vec::<String>::hydrate(json!([["a"], {"s": "arr"}])).unwrap(), list);
        let mut map: IndexMap<String, Vec<i64>> = IndexMap::new();
        map.update(&["x", "1"], json!("7")).unwrap();
        assert_eq!(map["x"], vec![7]);
    }

    #[test]
    fn empty_strings_clear_optional_integers() {
        assert_eq!(Option::<i64>::from_plain(json!("")).unwrap(), None);
        assert_eq!(i64::from_plain(json!("12")).unwrap(), 12);
        assert_eq!(Option::<String>::from_plain(json!("")).unwrap(), Some(String::new()));
    }
}
