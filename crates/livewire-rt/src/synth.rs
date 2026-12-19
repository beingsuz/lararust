use std::fmt;
use std::future::Future;
use std::ops::{Deref, DerefMut};

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::wire::{Wire, WireError};

pub trait Synth: Sized + Send + Sync + 'static {
    const KEY: &'static str;

    fn dehydrate_synth(&self) -> (Value, Map<String, Value>);

    fn hydrate_synth(data: Value, meta: Map<String, Value>) -> impl Future<Output = laravel::Result<Self>> + Send;
}

pub fn number(value: &laravel::numeric::Decimal) -> Value {
    let text = value.to_string();
    text.parse::<i64>().map(Value::from).or_else(|_| text.parse::<f64>().map(|f| json!(f))).unwrap_or(Value::Null)
}

pub fn decimal(data: &Value, key: &str) -> laravel::numeric::Decimal {
    match data.get(key) {
        Some(Value::Number(n)) => n.to_string().parse().unwrap_or_default(),
        Some(Value::String(s)) => s.parse().unwrap_or_default(),
        _ => laravel::numeric::Decimal::from(0),
    }
}

pub fn flag(data: &Value, key: &str) -> bool {
    data.get(key).and_then(Value::as_bool).unwrap_or(false)
}

pub fn field<T: DeserializeOwned>(data: &Value, key: &str) -> laravel::Result<T> {
    serde_json::from_value(data.get(key).cloned().unwrap_or(Value::Null)).map_err(|e| laravel::Error::msg(format!("synth field {key}: {e}")))
}

pub fn tuple(key: &str, data: Value, mut meta: Map<String, Value>) -> Value {
    meta.insert("s".into(), Value::String(key.to_owned()));
    Value::Array(vec![data, Value::Object(meta)])
}

pub fn split(value: Value) -> (Value, Map<String, Value>) {
    match value {
        Value::Array(mut items) if items.len() == 2 && items[1].get("s").is_some_and(Value::is_string) => {
            let meta = match items.pop() {
                Some(Value::Object(meta)) => meta,
                _ => Map::new(),
            };
            (items.pop().unwrap_or(Value::Null), meta)
        }
        other => (other, Map::new()),
    }
}

#[derive(Debug, Clone)]
enum Slot<T> {
    Pending(Value, Map<String, Value>),
    Ready(T),
}

#[derive(Debug, Clone)]
pub struct Synthetic<T>(Slot<T>);

impl<T: Synth> Synthetic<T> {
    pub fn new(value: T) -> Self {
        Self(Slot::Ready(value))
    }

    pub fn get(&self) -> Option<&T> {
        match &self.0 {
            Slot::Ready(value) => Some(value),
            Slot::Pending(..) => None,
        }
    }

    pub fn into_inner(self) -> Option<T> {
        match self.0 {
            Slot::Ready(value) => Some(value),
            Slot::Pending(..) => None,
        }
    }
}

impl<T: Synth> From<T> for Synthetic<T> {
    fn from(value: T) -> Self {
        Self::new(value)
    }
}

impl<T: Synth> Deref for Synthetic<T> {
    type Target = T;

    fn deref(&self) -> &T {
        match &self.0 {
            Slot::Ready(value) => value,
            Slot::Pending(..) => panic!("the {} synth was read before the component loaded it", T::KEY),
        }
    }
}

impl<T: Synth> DerefMut for Synthetic<T> {
    fn deref_mut(&mut self) -> &mut T {
        match &mut self.0 {
            Slot::Ready(value) => value,
            Slot::Pending(..) => panic!("the {} synth was read before the component loaded it", T::KEY),
        }
    }
}

impl<T: Synth + fmt::Display> fmt::Display for Synthetic<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.get().map_or(Ok(()), |value| value.fmt(f))
    }
}

impl<T: Synth> Wire for Synthetic<T> {
    fn dehydrate(&self) -> Value {
        match &self.0 {
            Slot::Ready(value) => {
                let (data, meta) = value.dehydrate_synth();
                tuple(T::KEY, data, meta)
            }
            Slot::Pending(data, meta) => tuple(T::KEY, data.clone(), meta.clone()),
        }
    }

    fn hydrate(value: Value) -> Result<Self, WireError> {
        let (data, meta) = split(value);
        Ok(Self(Slot::Pending(data, meta)))
    }

    fn from_plain(value: Value) -> Result<Self, WireError> {
        match value {
            Value::Null => Err(WireError::Empty),
            Value::String(s) if s.is_empty() => Err(WireError::Empty),
            value => Self::hydrate(value),
        }
    }

    async fn load(&mut self) -> laravel::Result<()> {
        if let Slot::Pending(data, meta) = &mut self.0 {
            let value = T::hydrate_synth(std::mem::take(data), std::mem::take(meta)).await?;
            self.0 = Slot::Ready(value);
        }
        Ok(())
    }
}

pub trait BackedEnum: Serialize + DeserializeOwned + Send + Sync + 'static {
    const CLASS: &'static str;
}

pub fn enum_dehydrate<E: BackedEnum>(value: &E) -> Value {
    let data = serde_json::to_value(value).unwrap_or(Value::Null);
    tuple("enm", data, [("class".to_owned(), json!(E::CLASS))].into_iter().collect())
}

pub fn enum_from_plain<E: BackedEnum>(value: Value) -> Result<E, WireError> {
    let value = match crate::wire::untuple(value) {
        Value::Null => return Err(WireError::Empty),
        Value::String(s) if s.is_empty() => return Err(WireError::Empty),
        value => value,
    };
    serde_json::from_value::<E>(value.clone())
        .or_else(|error| match &value {
            Value::String(s) => s.trim().parse::<i64>().map_err(|_| error).and_then(|n| serde_json::from_value(json!(n))),
            Value::Number(n) => serde_json::from_value(Value::String(n.to_string())),
            _ => Err(error),
        })
        .map_err(|_| WireError::Type("a case of the enum"))
}

#[macro_export]
macro_rules! enums {
    ($($ty:ty => $class:literal),* $(,)?) => {
        $(
            impl $crate::synth::BackedEnum for $ty {
                const CLASS: &'static str = $class;
            }

            impl $crate::Wire for $ty {
                fn dehydrate(&self) -> $crate::__private::Value {
                    $crate::synth::enum_dehydrate(self)
                }

                fn hydrate(value: $crate::__private::Value) -> Result<Self, $crate::WireError> {
                    $crate::synth::enum_from_plain(value)
                }

                fn from_plain(value: $crate::__private::Value) -> Result<Self, $crate::WireError> {
                    $crate::synth::enum_from_plain(value)
                }
            }
        )*
    };
}

#[cfg(test)]
mod tests {
    use serde::{Deserialize, Serialize};

    use super::*;
    use crate::php_json::encode;

    #[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
    enum Status {
        #[serde(rename = "processing")]
        Processing,
        #[serde(rename = "failed")]
        Failed,
    }

    crate::enums!(Status => "App\\Enums\\InvoiceTransactionStatus");

    #[derive(Debug, PartialEq)]
    struct Money {
        amount: f64,
        currency: Option<String>,
    }

    impl Synth for Money {
        const KEY: &'static str = "price";

        fn dehydrate_synth(&self) -> (Value, Map<String, Value>) {
            (json!({"price": self.amount, "currency": self.currency}), Map::new())
        }

        async fn hydrate_synth(data: Value, _meta: Map<String, Value>) -> laravel::Result<Self> {
            Ok(Self { amount: data["price"].as_f64().unwrap_or_default(), currency: data["currency"].as_str().map(str::to_owned) })
        }
    }

    #[test]
    fn enums_match_php_enum_synth() {
        assert_eq!(
            encode(&Status::Processing.dehydrate()),
            r#"["processing",{"class":"App\\Enums\\InvoiceTransactionStatus","s":"enm"}]"#
        );
        assert_eq!(Status::hydrate(json!(["failed", {"class": "X", "s": "enm"}])).unwrap(), Status::Failed);
        assert_eq!(Option::<Status>::from_plain(json!("")).unwrap(), None);
        assert!(Status::from_plain(json!("nope")).is_err());
    }

    #[test]
    fn custom_synths_carry_their_key() {
        let money = Synthetic::new(Money { amount: 12.5, currency: Some("USD".into()) });
        let value = money.dehydrate();
        assert_eq!(encode(&value), r#"[{"price":12.5,"currency":"USD"},{"s":"price"}]"#);
        let pending = Synthetic::<Money>::hydrate(value).unwrap();
        assert!(pending.get().is_none());
        assert_eq!(encode(&pending.dehydrate()), r#"[{"price":12.5,"currency":"USD"},{"s":"price"}]"#);
        assert!(Option::<Synthetic<Money>>::from_plain(Value::Null).unwrap().is_none());
    }
}
