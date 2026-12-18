use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use php_rt::{Error, Object, ObjectRef, Result, Value};

use crate::conn::Conn;
use crate::statement::Stmt;

pub type SharedConn = Arc<Mutex<Conn>>;
pub type SharedStmt = Arc<Mutex<Stmt>>;

enum Entry {
    Conn(SharedConn),
    Stmt(SharedStmt),
}

static ENTRIES: Mutex<Option<HashMap<u64, Entry>>> = Mutex::new(None);
static NEXT: AtomicU64 = AtomicU64::new(1);

pub const HANDLE: &str = "__pdo_handle";

struct Token {
    id: u64,
}

impl Object for Token {
    fn class(&self) -> &str {
        "PDOHandle"
    }

    fn get(&self, name: &str) -> Value {
        match name {
            "id" => Value::Int(self.id as i64),
            _ => Value::Null,
        }
    }
}

impl Drop for Token {
    fn drop(&mut self) {
        let removed = ENTRIES.lock().unwrap_or_else(|e| e.into_inner()).as_mut().and_then(|m| m.remove(&self.id));
        drop(removed);
    }
}

fn store(this: &Value, entry: Entry) {
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    ENTRIES.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(id, entry);
    php_rt::class::put(this, HANDLE, Value::Object(ObjectRef::new(Token { id })));
}

fn lookup(this: &Value) -> Option<Entry> {
    let id = this.prop(HANDLE).prop("id");
    let Value::Int(id) = id else { return None };
    let guard = ENTRIES.lock().unwrap_or_else(|e| e.into_inner());
    match guard.as_ref()?.get(&(id as u64))? {
        Entry::Conn(c) => Some(Entry::Conn(c.clone())),
        Entry::Stmt(s) => Some(Entry::Stmt(s.clone())),
    }
}

pub fn store_conn(this: &Value, conn: SharedConn) {
    store(this, Entry::Conn(conn));
}

pub fn store_stmt(this: &Value, stmt: SharedStmt) {
    store(this, Entry::Stmt(stmt));
}

pub fn conn(this: &Value) -> Result<SharedConn> {
    match lookup(this) {
        Some(Entry::Conn(c)) => Ok(c),
        _ => Err(Error::of("Error", "PDO object is not initialized, constructor was not called")),
    }
}

pub fn stmt(this: &Value) -> Result<SharedStmt> {
    match lookup(this) {
        Some(Entry::Stmt(s)) => Ok(s),
        _ => Err(Error::of("Error", "PDO object is uninitialized")),
    }
}
