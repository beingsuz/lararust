use std::future::Future;

use serde::Serialize;
use serde_json::{Value, json};

use crate::wire::{Wire, WireError};

pub trait Find: Clone + Send + Sync + 'static {
    const CLASS: &'static str;

    fn find_by_key(key: u64) -> impl Future<Output = laravel::Result<Option<Self>>> + Send;

    fn key(&self) -> u64;

    fn find_many(keys: Vec<u64>) -> impl Future<Output = laravel::Result<Vec<Self>>> + Send {
        async move {
            let mut found = Vec::with_capacity(keys.len());
            for key in keys {
                if let Some(model) = Self::find_by_key(key).await? {
                    found.push(model);
                }
            }
            Ok(found)
        }
    }
}

pub const ELOQUENT_COLLECTION: &str = "Illuminate\\Database\\Eloquent\\Collection";

#[derive(Debug, Clone)]
pub struct Records<M> {
    keys: Vec<u64>,
    models: Option<Vec<M>>,
}

impl<M: Find> Records<M> {
    pub fn new(models: Vec<M>) -> Self {
        Self { keys: models.iter().map(Find::key).collect(), models: Some(models) }
    }

    pub fn all(&self) -> &[M] {
        self.models.as_deref().unwrap_or_default()
    }

    pub fn keys(&self) -> &[u64] {
        &self.keys
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    pub fn iter(&self) -> std::slice::Iter<'_, M> {
        self.all().iter()
    }

    pub fn into_vec(self) -> Vec<M> {
        self.models.unwrap_or_default()
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&M) -> bool) {
        if let Some(models) = &mut self.models {
            models.retain(|model| keep(model));
            self.keys = models.iter().map(Find::key).collect();
        }
    }
}

impl<M> Default for Records<M> {
    fn default() -> Self {
        Self { keys: Vec::new(), models: Some(Vec::new()) }
    }
}

impl<M: Find> From<Vec<M>> for Records<M> {
    fn from(models: Vec<M>) -> Self {
        Self::new(models)
    }
}

impl<'a, M: Find> IntoIterator for &'a Records<M> {
    type Item = &'a M;
    type IntoIter = std::slice::Iter<'a, M>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<M: Find> Serialize for Records<M>
where
    M: Serialize,
{
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.all().serialize(serializer)
    }
}

impl<M: Find> Wire for Records<M> {
    fn dehydrate(&self) -> Value {
        let model_class = if self.keys.is_empty() { Value::Null } else { json!(M::CLASS) };
        json!([null, {"keys": self.keys, "class": ELOQUENT_COLLECTION, "modelClass": model_class, "s": "elcln"}])
    }

    fn hydrate(value: Value) -> Result<Self, WireError> {
        let keys = value
            .get(1)
            .and_then(|meta| meta.get("keys"))
            .and_then(Value::as_array)
            .map(|keys| keys.iter().filter_map(Value::as_u64).collect())
            .unwrap_or_default();
        Ok(Self { keys, models: None })
    }

    fn from_plain(_value: Value) -> Result<Self, WireError> {
        Err(WireError::Type("models, which can't be set from the browser"))
    }

    fn update(&mut self, _path: &[&str], _value: Value) -> Result<(), WireError> {
        Err(WireError::Type("models, which can't be set from the browser"))
    }

    async fn load(&mut self) -> laravel::Result<()> {
        if self.models.is_none() {
            let mut unique = self.keys.clone();
            unique.sort_unstable();
            unique.dedup();
            let found = M::find_many(unique).await?;
            let models: Vec<M> =
                self.keys.iter().filter_map(|key| found.iter().find(|model| model.key() == *key).cloned()).collect();
            self.keys = models.iter().map(Find::key).collect();
            self.models = Some(models);
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct Record<M> {
    key: Option<u64>,
    model: Option<M>,
}

impl<M: Find> Record<M> {
    pub fn new(model: M) -> Self {
        Self { key: Some(model.key()), model: Some(model) }
    }

    pub fn get(&self) -> Option<&M> {
        self.model.as_ref()
    }

    pub fn get_mut(&mut self) -> Option<&mut M> {
        self.model.as_mut()
    }

    pub fn key(&self) -> Option<u64> {
        self.key
    }
}

impl<M> Default for Record<M> {
    fn default() -> Self {
        Self { key: None, model: None }
    }
}

impl<M: Find> Wire for Record<M> {
    fn dehydrate(&self) -> Value {
        let mut meta = json!({"class": M::CLASS});
        if let Some(key) = self.key {
            meta["key"] = json!(key);
        }
        meta["s"] = json!("mdl");
        json!([null, meta])
    }

    fn hydrate(value: Value) -> Result<Self, WireError> {
        let key = value.get(1).and_then(|meta| meta.get("key")).and_then(Value::as_u64);
        Ok(Self { key, model: None })
    }

    fn from_plain(_value: Value) -> Result<Self, WireError> {
        Err(WireError::Type("a model, which can't be set from the browser"))
    }

    fn update(&mut self, _path: &[&str], _value: Value) -> Result<(), WireError> {
        Err(WireError::Type("a model, which can't be set from the browser"))
    }

    async fn load(&mut self) -> laravel::Result<()> {
        if let (Some(key), None) = (self.key, &self.model) {
            self.model = Some(M::find_by_key(key).await?.ok_or_else(|| laravel::abort(404))?);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub enum Input<M> {
    #[default]
    Empty,
    Text(String),
    Record(Record<M>),
}

impl<M: Find + Serialize> Input<M> {
    pub fn record(&self) -> Option<&M> {
        match self {
            Self::Record(record) => record.get(),
            _ => None,
        }
    }

    pub fn text(&self) -> String {
        match self {
            Self::Empty => String::new(),
            Self::Text(text) => text.clone(),
            Self::Record(record) => record.get().and_then(|model| serde_json::to_string(model).ok()).unwrap_or_default(),
        }
    }

    pub fn is_truthy(&self) -> bool {
        match self {
            Self::Empty => false,
            Self::Text(text) => !text.is_empty() && text != "0",
            Self::Record(_) => true,
        }
    }
}

impl<M: Find> From<Option<M>> for Input<M> {
    fn from(model: Option<M>) -> Self {
        model.map_or(Self::Empty, |model| Self::Record(Record::new(model)))
    }
}

impl<M: Find> From<M> for Input<M> {
    fn from(model: M) -> Self {
        Self::Record(Record::new(model))
    }
}

impl<M: Find> Wire for Input<M> {
    fn dehydrate(&self) -> Value {
        match self {
            Self::Empty => Value::Null,
            Self::Text(text) => Value::String(text.clone()),
            Self::Record(record) => record.dehydrate(),
        }
    }

    fn hydrate(value: Value) -> Result<Self, WireError> {
        match value {
            Value::Null => Ok(Self::Empty),
            Value::Array(_) => Record::hydrate(value).map(Self::Record),
            other => Self::from_plain(other),
        }
    }

    fn from_plain(value: Value) -> Result<Self, WireError> {
        match value {
            Value::Null => Ok(Self::Empty),
            Value::String(text) => Ok(Self::Text(text)),
            Value::Number(number) => Ok(Self::Text(number.to_string())),
            _ => Err(WireError::Type("text")),
        }
    }

    async fn load(&mut self) -> laravel::Result<()> {
        match self {
            Self::Record(record) => record.load().await,
            _ => Ok(()),
        }
    }
}

#[macro_export]
macro_rules! records {
    ($($model:ty => $class:literal),* $(,)?) => {
        $(
            impl $crate::Find for $model {
                const CLASS: &'static str = $class;

                fn find_by_key(key: u64) -> impl ::std::future::Future<Output = $crate::__private::Result<Option<Self>>> + Send {
                    <$model>::find(key)
                }

                fn key(&self) -> u64 {
                    self.id
                }
            }
        )*
    };
}

#[derive(Debug, Clone)]
pub struct RecordList<M> {
    keys: Vec<u64>,
    models: Option<Vec<M>>,
}

impl<M> Default for RecordList<M> {
    fn default() -> Self {
        Self { keys: Vec::new(), models: Some(Vec::new()) }
    }
}

impl<M: Find> From<Vec<M>> for RecordList<M> {
    fn from(models: Vec<M>) -> Self {
        Self { keys: models.iter().map(Find::key).collect(), models: Some(models) }
    }
}

impl<M> std::ops::Deref for RecordList<M> {
    type Target = [M];

    fn deref(&self) -> &[M] {
        self.models.as_deref().unwrap_or_default()
    }
}

impl<M: Find + Serialize> Serialize for RecordList<M> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        (**self).serialize(serializer)
    }
}

impl<M: Find> Wire for RecordList<M> {
    fn dehydrate(&self) -> Value {
        let items: Vec<Value> = self.keys.iter().map(|key| json!([null, {"class": M::CLASS, "key": key, "s": "mdl"}])).collect();
        json!([items, {"s": "arr"}])
    }

    fn hydrate(value: Value) -> Result<Self, WireError> {
        let keys = value
            .get(0)
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(|item| item.get(1).and_then(|meta| meta.get("key")).and_then(Value::as_u64)).collect())
            .unwrap_or_default();
        Ok(Self { keys, models: None })
    }

    fn from_plain(_value: Value) -> Result<Self, WireError> {
        Err(WireError::Type("models, which can't be set from the browser"))
    }

    fn update(&mut self, _path: &[&str], _value: Value) -> Result<(), WireError> {
        Err(WireError::Type("models, which can't be set from the browser"))
    }

    async fn load(&mut self) -> laravel::Result<()> {
        if self.models.is_none() {
            let mut models = Vec::with_capacity(self.keys.len());
            for key in &self.keys {
                models.push(M::find_by_key(*key).await?.ok_or_else(|| laravel::abort(404))?);
            }
            self.models = Some(models);
        }
        Ok(())
    }
}
