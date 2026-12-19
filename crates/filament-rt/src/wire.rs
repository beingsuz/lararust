use serde::{Deserialize, Serialize};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

pub fn arr(value: Value) -> Value {
    json!([value, {"s": "arr"}])
}

pub fn tuple(value: Value) -> Value {
    match value {
        Value::Array(items) => arr(Value::Array(items.into_iter().map(tuple).collect())),
        Value::Object(map) => arr(Value::Object(map.into_iter().map(|(k, v)| (k, tuple(v))).collect())),
        other => other,
    }
}

pub fn plain(value: Value) -> Value {
    let value = match value {
        Value::Array(mut items) if items.len() == 2 && items[1].get("s").is_some_and(Value::is_string) => items.swap_remove(0),
        other => other,
    };
    match value {
        Value::Array(items) => Value::Array(items.into_iter().map(plain).collect()),
        Value::Object(map) => Value::Object(map.into_iter().map(|(k, v)| (k, plain(v))).collect()),
        other => other,
    }
}

pub fn dehydrate<T: Serialize>(value: &T) -> Value {
    tuple(serde_json::to_value(value).unwrap_or(Value::Null))
}

pub fn hydrate<T: DeserializeOwned>(value: Value) -> Result<T, livewire::WireError> {
    serde_json::from_value(plain(value)).map_err(|_| livewire::WireError::Type("filament state"))
}

pub fn update<T: Serialize + DeserializeOwned>(target: &mut T, path: &[&str], value: Value) -> Result<(), livewire::WireError> {
    let mut current = serde_json::to_value(&*target).unwrap_or(Value::Null);
    set(&mut current, path, plain(value))?;
    *target = serde_json::from_value(current).map_err(|_| livewire::WireError::Type("filament state"))?;
    Ok(())
}

fn set(target: &mut Value, path: &[&str], value: Value) -> Result<(), livewire::WireError> {
    let Some((first, rest)) = path.split_first() else {
        *target = value;
        return Ok(());
    };
    let remove = rest.is_empty() && value.as_str() == Some("__rm__");
    match target {
        Value::Array(items) => {
            let index: usize = first.parse().map_err(|_| livewire::WireError::Path((*first).to_owned()))?;
            if remove {
                if index < items.len() {
                    items.remove(index);
                }
                return Ok(());
            }
            while items.len() <= index {
                items.push(Value::Null);
            }
            set(&mut items[index], rest, value)
        }
        Value::Object(map) => {
            if remove {
                map.shift_remove(*first);
                return Ok(());
            }
            set(map.entry((*first).to_owned()).or_insert(Value::Null), rest, value)
        }
        other => {
            *other = Value::Object(Map::new());
            set(other, path, value)
        }
    }
}

pub fn text(value: &Option<String>) -> &str {
    value.as_deref().unwrap_or_default()
}

pub fn json_contains(list: Option<&Value>, needle: &str) -> bool {
    list.and_then(Value::as_array).is_some_and(|items| items.iter().any(|item| item.as_str() == Some(needle)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key(pub u64, pub bool);

impl Key {
    pub fn of(key: u64) -> Self {
        Key(key, false)
    }
}

impl Serialize for Key {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.1 { serializer.serialize_str(&self.0.to_string()) } else { serializer.serialize_u64(self.0) }
    }
}

impl<'de> serde::Deserialize<'de> for Key {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match Value::deserialize(deserializer)? {
            Value::Number(n) => n.as_u64().map(Key::of).ok_or_else(|| serde::de::Error::custom("negative key")),
            Value::String(s) => s.parse().map(|k| Key(k, true)).map_err(serde::de::Error::custom),
            _ => Err(serde::de::Error::custom("expected a key")),
        }
    }
}

pub fn key<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<Key>, D::Error> {
    match Value::deserialize(deserializer)? {
        Value::Null => Ok(None),
        Value::String(s) if s.is_empty() => Ok(None),
        other => serde_json::from_value(other).map(Some).map_err(serde::de::Error::custom),
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Files(pub indexmap::IndexMap<String, String>);

impl Files {
    pub fn single(path: Option<&str>) -> Self {
        let mut map = indexmap::IndexMap::new();
        if let Some(path) = path.filter(|p| !p.is_empty()) {
            let bytes: [u8; 16] = rand::RngExt::random(&mut rand::rng());
            let h = hex::encode(bytes);
            map.insert(format!("{}-{}-4{}-a{}-{}", &h[..8], &h[8..12], &h[13..16], &h[17..20], &h[20..32]), path.to_owned());
        }
        Files(map)
    }

    pub fn first(&self) -> Option<String> {
        self.0.values().next().cloned()
    }
}

impl Serialize for Files {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.0.is_empty() { Vec::<String>::new().serialize(serializer) } else { self.0.serialize(serializer) }
    }
}

impl<'de> serde::Deserialize<'de> for Files {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match Value::deserialize(deserializer)? {
            Value::Object(map) => Ok(Files(map.into_iter().filter_map(|(k, v)| v.as_str().map(|s| (k, s.to_owned()))).collect())),
            Value::Array(items) => Ok(Files(items.into_iter().enumerate().filter_map(|(i, v)| v.as_str().map(|s| (i.to_string(), s.to_owned()))).collect())),
            Value::Null => Ok(Files::default()),
            _ => Err(serde::de::Error::custom("expected uploaded files")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_arrays_become_tuples() {
        let doc = json!({"type": "doc", "content": [{"type": "paragraph", "content": []}]});
        assert_eq!(
            tuple(doc.clone()),
            json!([{"type": "doc", "content": [[[{"type": "paragraph", "content": [[], {"s": "arr"}]}, {"s": "arr"}]], {"s": "arr"}]}, {"s": "arr"}])
        );
        assert_eq!(plain(tuple(doc.clone())), doc);
    }
}
