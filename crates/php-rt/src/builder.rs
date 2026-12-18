use crate::{Array, Error, Key, Result, Value};

#[derive(Default)]
pub struct ArrayBuilder(Array);

impl ArrayBuilder {
    pub fn entry(&mut self, key: Option<Value>, value: Value) {
        match key {
            Some(key) => self.0.insert(key, value),
            None => self.0.push(value),
        }
    }

    pub fn spread(&mut self, value: Value) -> Result<()> {
        let Value::Array(items) = value else {
            return Err(Error::of("Error", "Only arrays and Traversables can be unpacked"));
        };
        for (key, item) in items.iter() {
            match key {
                Key::Int(_) => self.0.push(item.clone()),
                Key::Str(_) => self.0.insert_key(key.clone(), item.clone()),
            }
        }
        Ok(())
    }

    pub fn build(self) -> Value {
        Value::from(self.0)
    }
}

pub fn spread_args(value: &Value) -> Result<Vec<Value>> {
    match value {
        Value::Array(items) => Ok(items.values().cloned().collect()),
        Value::Object(o) => match o.to_array() {
            Some(Value::Array(items)) => Ok(items.values().cloned().collect()),
            _ => Err(Error::of("Error", "Only arrays and Traversables can be unpacked")),
        },
        _ => Err(Error::of("Error", "Only arrays and Traversables can be unpacked")),
    }
}
