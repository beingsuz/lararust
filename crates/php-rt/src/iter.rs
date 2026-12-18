use std::collections::VecDeque;

use crate::{Error, Result, Value};

enum Source {
    Pairs(VecDeque<(Value, Value)>),
    Generator(Value, bool),
    Object(Value, bool),
    Pending(Value),
}

pub struct Iter {
    source: Source,
}

impl Iter {
    pub fn new(value: Value) -> Self {
        let is_generator = matches!(&value, Value::Object(o) if o.0.as_generator().is_some());
        if is_generator {
            return Self { source: Source::Generator(value, false) };
        }
        if matches!(&value, Value::Object(o) if o.instance_of("Traversable")) {
            return Self { source: Source::Pending(value) };
        }
        Self { source: Source::Pairs(value.iter().into_iter().collect()) }
    }

    pub async fn next(&mut self) -> Result<Option<(Value, Value)>> {
        let mut depth = 0;
        while let Source::Pending(value) = &self.source {
            depth += 1;
            if depth > 16 {
                return Err(Error::of("Error", "getIterator() nested too deeply"));
            }
            let value = value.clone();
            let Value::Object(o) = &value else { break };
            if o.instance_of("Iterator") {
                o.call("rewind", vec![]).await?;
                self.source = Source::Object(value, false);
            } else if o.instance_of("IteratorAggregate") {
                let inner = o.call("getIterator", vec![]).await?;
                *self = Iter::new(inner);
            } else {
                self.source = Source::Pairs(value.iter().into_iter().collect());
            }
        }
        match &mut self.source {
            Source::Pending(_) => Ok(None),
            Source::Object(value, stepped) => {
                let Value::Object(o) = value.clone() else { return Ok(None) };
                if *stepped {
                    o.call("next", vec![]).await?;
                }
                *stepped = true;
                if !o.call("valid", vec![]).await?.truthy() {
                    return Ok(None);
                }
                let current = o.call("current", vec![]).await?;
                let key = o.call("key", vec![]).await?;
                Ok(Some((key, current)))
            }
            Source::Pairs(pairs) => Ok(pairs.pop_front()),
            Source::Generator(value, stepped) => {
                let Value::Object(o) = value else { return Ok(None) };
                let generator = o.0.clone();
                let Some(generator) = generator.as_generator() else {
                    return Err(Error::of("Error", "not a generator"));
                };
                if *stepped {
                    generator.next().await?;
                }
                *stepped = true;
                generator.step().await
            }
        }
    }

    pub fn into_return(self) -> Value {
        match self.source {
            Source::Generator(Value::Object(o), _) => o.0.as_generator().map(|g| g.returned_value()).unwrap_or_default(),
            _ => Value::Null,
        }
    }
}
