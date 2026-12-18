use std::ops::{Deref, DerefMut};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::{ObjectRef, Result, Value};

#[derive(Clone)]
enum Root {
    Cell(Arc<Mutex<Value>>),
    Prop(ObjectRef, String),
}

#[derive(Clone)]
pub struct Location {
    root: Root,
    path: Vec<Value>,
}

enum Held<'a> {
    Cell(MutexGuard<'a, Value>),
    Owned(Value, ObjectRef, String),
}

pub struct LocationGuard<'a> {
    held: Held<'a>,
    path: &'a [Value],
}

impl Location {
    pub fn new(value: Value) -> Self {
        Self::cell(Arc::new(Mutex::new(value)))
    }

    pub fn cell(cell: Arc<Mutex<Value>>) -> Self {
        Self { root: Root::Cell(cell), path: Vec::new() }
    }

    pub fn prop(object: &Value, name: &str) -> Result<Self> {
        match object {
            Value::Object(o) => Ok(Self { root: Root::Prop(o.clone(), name.to_owned()), path: Vec::new() }),
            other => Err(crate::Error::of(
                "Error",
                format!("Attempt to assign property \"{name}\" on {}", other.type_name()),
            )),
        }
    }

    pub fn child(&self, key: Value) -> Self {
        let mut path = self.path.clone();
        path.push(key);
        Self { root: self.root.clone(), path }
    }

    pub fn append(&self) -> Result<Self> {
        let mut guard = self.lock()?;
        let next = {
            let array = guard.array_mut()?;
            array.push(Value::Null);
            array.last().map(|(k, _)| k.to_value()).unwrap_or_default()
        };
        drop(guard);
        Ok(self.child(next))
    }

    pub fn get(&self) -> Value {
        let base = match &self.root {
            Root::Cell(cell) => cell.lock().expect("location").clone(),
            Root::Prop(object, name) => object.get(name),
        };
        self.path.iter().fold(base, |value, key| value.index(key.clone()))
    }

    pub fn set(&self, value: Value) -> Result<()> {
        *self.lock()? = value;
        Ok(())
    }

    pub fn lock(&self) -> Result<LocationGuard<'_>> {
        let held = match &self.root {
            Root::Cell(cell) => Held::Cell(cell.lock().expect("location")),
            Root::Prop(object, name) => Held::Owned(object.get(name), object.clone(), name.clone()),
        };
        let mut guard = LocationGuard { held, path: &self.path };
        guard.navigate()?;
        Ok(guard)
    }
}

impl LocationGuard<'_> {
    fn base(&mut self) -> &mut Value {
        match &mut self.held {
            Held::Cell(guard) => guard,
            Held::Owned(value, _, _) => value,
        }
    }

    fn navigate(&mut self) -> Result<&mut Value> {
        let path = self.path;
        let mut current = self.base();
        for key in path {
            current = current.index_mut(key.clone())?;
        }
        Ok(current)
    }
}

impl Deref for LocationGuard<'_> {
    type Target = Value;

    fn deref(&self) -> &Value {
        let base = match &self.held {
            Held::Cell(guard) => &**guard,
            Held::Owned(value, _, _) => value,
        };
        self.path.iter().fold(base, |value, key| match value {
            Value::Array(items) => items.get(key).unwrap_or(&NULL),
            _ => &NULL,
        })
    }
}

impl DerefMut for LocationGuard<'_> {
    fn deref_mut(&mut self) -> &mut Value {
        self.navigate().expect("location navigated when locked")
    }
}

impl Drop for LocationGuard<'_> {
    fn drop(&mut self) {
        if let Held::Owned(value, object, name) = &self.held {
            let _ = object.set(name, value.clone());
        }
    }
}

static NULL: Value = Value::Null;
