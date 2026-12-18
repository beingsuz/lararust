use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use crate::object::BoxFuture;
use crate::{Error, Key, Object, ObjectRef, Result, Value};

#[derive(Default)]
struct Slot {
    current: Option<(Value, Value)>,
    sent: Value,
    next_key: i64,
}

pub struct Yielder {
    slot: Arc<Mutex<Slot>>,
}

struct YieldPoint {
    slot: Arc<Mutex<Slot>>,
    pair: Option<(Option<Value>, Value)>,
}

impl Future for YieldPoint {
    type Output = Value;

    fn poll(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Value> {
        match self.pair.take() {
            Some((key, value)) => {
                let mut slot = self.slot.lock().expect("generator");
                let key = match key {
                    Some(key) => {
                        if let Key::Int(i) = Key::from_value(&key)
                            && i >= slot.next_key
                        {
                            slot.next_key = i + 1;
                        }
                        key
                    }
                    None => {
                        let key = Value::Int(slot.next_key);
                        slot.next_key += 1;
                        key
                    }
                };
                slot.current = Some((key, value));
                slot.sent = Value::Null;
                Poll::Pending
            }
            None => Poll::Ready(std::mem::take(&mut self.slot.lock().expect("generator").sent)),
        }
    }
}

impl Yielder {
    pub fn yield_value(&self, key: Option<Value>, value: Value) -> impl Future<Output = Value> + Send + use<> {
        YieldPoint { slot: self.slot.clone(), pair: Some((key, value)) }
    }

    pub async fn yield_from(&self, source: Value) -> Result<Value> {
        let mut iterator = crate::Iter::new(source);
        while let Some((key, value)) = iterator.next().await? {
            self.yield_value(Some(key), value).await;
        }
        Ok(iterator.into_return())
    }
}

type Body = Pin<Box<dyn Future<Output = Result<Value>> + Send>>;

struct State {
    body: Option<Body>,
    started: bool,
    finished: bool,
    returned: Value,
}

pub struct Generator {
    slot: Arc<Mutex<Slot>>,
    state: tokio_free::AsyncMutex<State>,
}

mod tokio_free {
    use std::sync::Mutex;

    pub struct AsyncMutex<T>(pub Mutex<Option<T>>);

    impl<T> AsyncMutex<T> {
        pub fn new(value: T) -> Self {
            Self(Mutex::new(Some(value)))
        }

        pub fn take(&self) -> Option<T> {
            self.0.lock().expect("generator state").take()
        }

        pub fn put(&self, value: T) {
            *self.0.lock().expect("generator state") = Some(value);
        }
    }
}

impl Generator {
    pub fn create<F, Fut>(build: F) -> Value
    where
        F: FnOnce(Yielder) -> Fut,
        Fut: Future<Output = Result<Value>> + Send + 'static,
    {
        let slot = Arc::new(Mutex::new(Slot::default()));
        let body: Body = Box::pin(build(Yielder { slot: slot.clone() }));
        Value::Object(ObjectRef::new(Generator {
            slot,
            state: tokio_free::AsyncMutex::new(State { body: Some(body), started: false, finished: false, returned: Value::Null }),
        }))
    }

    async fn advance(&self, sent: Value) -> Result<()> {
        let Some(mut state) = self.state.take() else {
            return Err(Error::of("Error", "Cannot resume an already running generator"));
        };
        state.started = true;
        self.slot.lock().expect("generator").current = None;
        self.slot.lock().expect("generator").sent = sent;
        let outcome = match state.body.take() {
            None => Ok(()),
            Some(mut body) => {
                let slot = self.slot.clone();
                let polled = std::future::poll_fn(|cx| match body.as_mut().poll(cx) {
                    Poll::Ready(result) => Poll::Ready(Some(result)),
                    Poll::Pending if slot.lock().expect("generator").current.is_some() => Poll::Ready(None),
                    Poll::Pending => Poll::Pending,
                })
                .await;
                match polled {
                    None => {
                        state.body = Some(body);
                        Ok(())
                    }
                    Some(result) => {
                        state.finished = true;
                        result.map(|value| state.returned = value)
                    }
                }
            }
        };
        self.state.put(state);
        outcome
    }

    async fn ensure_started(&self) -> Result<()> {
        let started = {
            let state = self.state.take();
            let started = state.as_ref().is_some_and(|s| s.started);
            if let Some(state) = state {
                self.state.put(state);
            }
            started
        };
        if !started {
            self.advance(Value::Null).await?;
        }
        Ok(())
    }

    fn current_pair(&self) -> Option<(Value, Value)> {
        self.slot.lock().expect("generator").current.clone()
    }

    pub async fn step(&self) -> Result<Option<(Value, Value)>> {
        self.ensure_started().await?;
        Ok(self.current_pair())
    }

    pub async fn next(&self) -> Result<()> {
        self.ensure_started().await?;
        self.advance(Value::Null).await
    }

    pub fn returned_value(&self) -> Value {
        self.returned()
    }

    fn returned(&self) -> Value {
        let state = self.state.take();
        let value = state.as_ref().map(|s| s.returned.clone()).unwrap_or_default();
        if let Some(state) = state {
            self.state.put(state);
        }
        value
    }
}

impl Object for Generator {
    fn class(&self) -> &str {
        "Generator"
    }

    fn call<'a>(&'a self, method: &'a str, args: Vec<Value>) -> BoxFuture<'a, Result<Value>> {
        Box::pin(async move {
            match method.to_ascii_lowercase().as_str() {
                "current" => Ok(self.step().await?.map(|(_, v)| v).unwrap_or_default()),
                "key" => Ok(self.step().await?.map(|(k, _)| k).unwrap_or_default()),
                "valid" => Ok(Value::Bool(self.step().await?.is_some())),
                "next" => self.next().await.map(|_| Value::Null),
                "send" => {
                    self.ensure_started().await?;
                    self.advance(args.into_iter().next().unwrap_or_default()).await?;
                    Ok(self.current_pair().map(|(_, v)| v).unwrap_or_default())
                }
                "rewind" => self.step().await.map(|_| Value::Null),
                "getreturn" => Ok(self.returned()),
                other => Err(Error::of("Error", format!("Call to undefined method Generator::{other}()"))),
            }
        })
    }

    fn as_generator(&self) -> Option<&Generator> {
        Some(self)
    }

    fn instance_of(&self, class: &str) -> bool {
        ["Generator", "Traversable", "Iterator"].iter().any(|c| crate::object::same_class(c, class))
    }
}
