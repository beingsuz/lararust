use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex};

use php_rt::{Result, Value};

use crate::classes;

pub type Cell = Arc<Mutex<Value>>;

static STATICS: Mutex<Option<HashMap<String, Cell>>> = Mutex::new(None);

fn existing(key: &str) -> Option<Cell> {
    STATICS.lock().expect("statics").get_or_insert_with(HashMap::new).get(key).cloned()
}

fn store(key: String, value: Value) -> Cell {
    let mut guard = STATICS.lock().expect("statics");
    guard.get_or_insert_with(HashMap::new).entry(key).or_insert_with(|| Arc::new(Mutex::new(value))).clone()
}

fn key(class: &str, name: &str) -> String {
    format!("{}::${name}", class.trim_start_matches('\\').to_ascii_lowercase())
}

pub async fn prop_cell(class: &str, name: &str) -> Result<Cell> {
    for candidate in classes::ancestry(class) {
        if let Some(cell) = existing(&key(&candidate, name)) {
            return Ok(cell);
        }
        if let Some(entry) = classes::lookup(&candidate)
            && let Some(default) = (entry.statics)(name.to_owned()).await?
        {
            return Ok(store(key(&candidate, name), default));
        }
    }
    Err(php_rt::Error::of(
        "Error",
        format!("Access to undeclared static property {}::${name}", class.trim_start_matches('\\')),
    ))
}

pub async fn prop(class: &str, name: &str) -> Result<Value> {
    let cell = prop_cell(class, name).await?;
    let value = cell.lock().expect("static").clone();
    Ok(value)
}

pub async fn set_prop(class: &str, name: &str, value: Value) -> Result<()> {
    let cell = prop_cell(class, name).await?;
    *cell.lock().expect("static") = value;
    Ok(())
}

pub async fn var<F, Fut>(site: &str, init: F) -> Result<Cell>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<Value>>,
{
    let key = format!("fn:{site}");
    if let Some(cell) = existing(&key) {
        return Ok(cell);
    }
    let value = init().await?;
    Ok(store(key, value))
}
