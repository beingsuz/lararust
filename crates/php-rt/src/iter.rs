use std::collections::VecDeque;

use crate::{Error, Result, Value};

enum Source {
    Pairs(VecDeque<(Value, Value)>),
    Generator(Value, bool),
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
        Self { source: Source::Pairs(value.iter().into_iter().collect()) }
    }

    pub async fn next(&mut self) -> Result<Option<(Value, Value)>> {
        match &mut self.source {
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
