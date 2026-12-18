use std::cell::RefCell;
use indexmap::IndexMap;
use std::sync::{Arc, Mutex};

use crate::{Array, Key, Location, Result, Value};

#[derive(Clone, Default)]
pub struct VarTable(Arc<Mutex<Table>>);

#[derive(Default)]
pub struct Table {
    cells: IndexMap<String, Location>,
    order: Vec<String>,
}

thread_local! {
    static INCLUDING: RefCell<Vec<VarTable>> = const { RefCell::new(Vec::new()) };
static INCLUDING_CTX: RefCell<Vec<crate::Ctx>> = const { RefCell::new(Vec::new()) };
}

impl VarTable {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cell(&self, name: &str) -> Location {
        self.0
            .lock()
            .expect("vars")
            .cells
            .entry(name.trim_start_matches('$').to_owned())
            .or_insert_with(|| Location::new(Value::Null))
            .clone()
    }

    pub fn bind(&self, name: &str, value: Value) -> Location {
        let cell = self.cell(name);
        let _ = cell.set(value);
        cell
    }

    pub fn get(&self, name: &str) -> Value {
        self.0.lock().expect("vars").cells.get(name.trim_start_matches('$')).map(Location::get).unwrap_or_default()
    }

    pub fn link(&self, name: &str, location: Location) {
        self.0.lock().expect("vars").cells.insert(name.trim_start_matches('$').to_owned(), location);
    }

    pub fn has(&self, name: &str) -> bool {
        self.0.lock().expect("vars").cells.contains_key(name.trim_start_matches('$'))
    }

    pub fn unset(&self, name: &str) {
        self.0.lock().expect("vars").cells.shift_remove(name.trim_start_matches('$'));
    }

    pub fn reserve(&self, names: &[&str]) {
        let mut table = self.0.lock().expect("vars");
        for name in names {
            if !table.order.iter().any(|n| n == name) {
                table.order.push((*name).to_owned());
            }
        }
    }

    pub fn defined(&self) -> Value {
        let table = self.0.lock().expect("vars");
        let mut out = Array::new();
        for name in &table.order {
            if let Some(cell) = table.cells.get(name) {
                out.insert_key(Key::Str(name.clone()), cell.get());
            }
        }
        for (name, cell) in table.cells.iter() {
            if !table.order.contains(name) {
                out.insert_key(Key::Str(name.clone()), cell.get());
            }
        }
        Value::from(out)
    }

    pub fn extract(&self, values: &Value, skip_existing: bool) -> Result<Value> {
        let mut count = 0;
        for (key, value) in values.iter() {
            let name = key.to_php_string();
            if name.is_empty() || !name.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_') || name == "this" {
                continue;
            }
            if skip_existing && self.has(&name) {
                continue;
            }
            self.bind(&name, value);
            count += 1;
        }
        Ok(Value::Int(count))
    }

    pub fn compact(&self, names: &[Value]) -> Value {
        let mut out = Array::new();
        let mut pending: Vec<Value> = names.to_vec();
        while let Some(name) = pending.pop() {
            if let Value::Array(items) = &name {
                pending.extend(items.values().cloned());
                continue;
            }
            let name = name.to_php_string();
            if self.has(&name) {
                out.insert_key(Key::from_str(&name), self.cell(&name).get());
            }
        }
        let mut ordered = Array::new();
        for (key, value) in out.iter().rev() {
            ordered.insert_key(key.clone(), value.clone());
        }
        Value::from(ordered)
    }

    pub fn push_including_ctx(ctx: &crate::Ctx) {
        INCLUDING_CTX.with(|stack| stack.borrow_mut().push(ctx.clone()));
    }

    pub fn pop_including_ctx() {
        INCLUDING_CTX.with(|stack| {
            stack.borrow_mut().pop();
        });
    }

    pub fn including_ctx() -> crate::Ctx {
        INCLUDING_CTX.with(|stack| stack.borrow().last().cloned()).unwrap_or_else(|| crate::Ctx::for_static("", ""))
    }

    pub fn current_or_new() -> Self {
        INCLUDING.with(|stack| stack.borrow().last().cloned()).unwrap_or_default()
    }

    pub fn push_including(&self) {
        INCLUDING.with(|stack| stack.borrow_mut().push(self.clone()));
    }

    pub fn pop_including() {
        INCLUDING.with(|stack| {
            stack.borrow_mut().pop();
        });
    }
}
