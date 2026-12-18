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

    pub async fn spread(&mut self, value: Value) -> Result<()> {
        if let Value::Array(items) = &value {
            for (key, item) in items.iter() {
                match key {
                    Key::Int(_) => self.0.push(item.clone()),
                    Key::Str(_) => self.0.insert_key(key.clone(), item.clone()),
                }
            }
            return Ok(());
        }
        if !matches!(&value, Value::Object(o) if o.instance_of("Traversable")) {
            return Err(Error::of("Error", "Only arrays and Traversables can be unpacked"));
        }
        let mut iter = crate::Iter::new(value);
        while let Some((key, item)) = iter.next().await? {
            match key {
                Value::Str(_) => self.0.insert(key, item),
                _ => self.0.push(item),
            }
        }
        Ok(())
    }

    pub fn build(self) -> Value {
        Value::from(self.0)
    }
}

pub async fn spread_args(value: &Value) -> Result<Vec<Value>> {
    match value {
        Value::Array(items) if items.is_list() => Ok(items.values().cloned().collect()),
        Value::Array(items) => {
            let (mut positional, named) = crate::named::split_spread(items);
            positional.extend(named);
            Ok(positional)
        }
        Value::Object(o) if o.instance_of("Traversable") => {
            let mut iter = crate::Iter::new(value.clone());
            let mut out = Vec::new();
            while let Some((_, item)) = iter.next().await? {
                out.push(item);
            }
            Ok(out)
        }
        _ => Err(Error::of("Error", "Only arrays and Traversables can be unpacked")),
    }
}
