use std::future::Future;

use serde_json::{Value, json};

use crate::wire::{Wire, WireError};

pub trait Find: Clone + Send + Sync + 'static {
    const CLASS: &'static str;

    fn find_by_key(key: u64) -> impl Future<Output = laravel::Result<Option<Self>>> + Send;

    fn key(&self) -> u64;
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
