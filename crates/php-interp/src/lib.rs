mod ast;
mod host;
mod interp;
mod lower;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use php_rt::{Ctx, Error, Result, Value, VarTable};

pub use host::{Host, set_host};

pub(crate) struct Unit {
    pub body: ast::Block,
}

type Cached = (Option<SystemTime>, u64, Arc<Unit>);

static FILES: Mutex<Option<HashMap<String, Cached>>> = Mutex::new(None);
static EVALS: Mutex<Option<HashMap<String, Arc<Unit>>>> = Mutex::new(None);

fn absolute(path: &str) -> String {
    let path = std::path::Path::new(path);
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().map(|dir| dir.join(path)).unwrap_or_else(|_| path.to_path_buf())
    };
    let mut parts: Vec<String> = Vec::new();
    for component in joined.components() {
        match component {
            std::path::Component::ParentDir => {
                parts.pop();
            }
            std::path::Component::Normal(part) => parts.push(part.to_string_lossy().into_owned()),
            _ => {}
        }
    }
    format!("/{}", parts.join("/"))
}

fn load(path: &str) -> Result<Arc<Unit>> {
    let path = absolute(path);
    let metadata = std::fs::metadata(&path)
        .map_err(|e| Error::of("Error", format!("Failed opening required '{path}': {e}")))?;
    let stamp = metadata.modified().ok();
    let size = metadata.len();
    if let Some((cached_stamp, cached_size, unit)) = FILES.lock().expect("interp cache").as_ref().and_then(|files| files.get(&path)).cloned()
        && cached_stamp == stamp
        && cached_size == size
        && stamp.is_some()
    {
        return Ok(unit);
    }
    let bytes = std::fs::read(&path).map_err(|e| Error::of("Error", format!("Failed opening required '{path}': {e}")))?;
    let code = php_rt::bytes::from_bytes(&bytes);
    let dir = std::path::Path::new(&path).parent().map(|p| p.display().to_string()).unwrap_or_default();
    let source = lower::Source { path: path.clone(), dir, eval: false };
    let unit = Arc::new(Unit { body: lower::parse(&code, &source) });
    FILES.lock().expect("interp cache").get_or_insert_with(HashMap::new).insert(path, (stamp, size, unit.clone()));
    Ok(unit)
}

fn compile_eval(code: &str) -> Arc<Unit> {
    if let Some(unit) = EVALS.lock().expect("interp cache").as_ref().and_then(|evals| evals.get(code)).cloned() {
        return unit;
    }
    let source = lower::Source { path: "eval()'d code".into(), dir: String::new(), eval: true };
    let unit = Arc::new(Unit { body: lower::parse(&format!("<?php {code}"), &source) });
    let mut evals = EVALS.lock().expect("interp cache");
    let evals = evals.get_or_insert_with(HashMap::new);
    if evals.len() > 256 {
        evals.clear();
    }
    evals.insert(code.to_owned(), unit.clone());
    unit
}

pub fn is_file(path: &str) -> bool {
    std::path::Path::new(path).is_file()
}

pub async fn run_file(path: &str, ctx: Ctx, vars: VarTable) -> Result<Value> {
    let unit = load(path)?;
    match interp::run(&unit, ctx, vars).await? {
        Some(value) => Ok(value),
        None => Ok(Value::Int(1)),
    }
}

pub async fn eval(code: &str, ctx: Ctx, vars: VarTable) -> Result<Value> {
    let unit = compile_eval(code);
    Ok(interp::run(&unit, ctx, vars).await?.unwrap_or_default())
}

#[cfg(test)]
mod tests;
