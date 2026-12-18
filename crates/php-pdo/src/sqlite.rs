use std::time::Duration;

use php_rt::Value;
use rusqlite::types::{ToSqlOutput, ValueRef};
use rusqlite::{Connection, OpenFlags, ffi};

use crate::conn::{Bound, Column, Outcome, ParamKey, ResultSet};
use crate::consts::*;
use crate::error::DbError;

pub struct Db {
    conn: Connection,
    pub extended: bool,
}

pub const SQLITE_INTEGER: i32 = 1;
pub const SQLITE_FLOAT: i32 = 2;
pub const SQLITE_TEXT: i32 = 3;
pub const SQLITE_BLOB: i32 = 4;
pub const SQLITE_NULL: i32 = 5;

fn state_for(code: i32) -> &'static str {
    match code & 0xff {
        ffi::SQLITE_NOTFOUND => "42S02",
        ffi::SQLITE_INTERRUPT => "01002",
        ffi::SQLITE_NOLFS => "HYC00",
        ffi::SQLITE_TOOBIG => "22001",
        ffi::SQLITE_CONSTRAINT => "23000",
        _ => "HY000",
    }
}

fn parts(error: &rusqlite::Error) -> (i32, String) {
    match error {
        rusqlite::Error::SqliteFailure(e, message) => {
            (e.extended_code, message.clone().unwrap_or_else(|| ffi::code_to_str(e.extended_code).to_owned()))
        }
        rusqlite::Error::SqlInputError { error, msg, .. } => (error.extended_code, msg.clone()),
        other => (ffi::SQLITE_ERROR, other.to_string()),
    }
}

impl Db {
    fn error(&self, error: rusqlite::Error) -> DbError {
        let (code, message) = parts(&error);
        let code = if self.extended { code } else { code & 0xff };
        DbError::driver(state_for(code), i64::from(code), message)
    }

    pub fn open(path: &str, flags: Option<i64>, timeout: i64) -> Result<Db, DbError> {
        let mut open = match flags {
            Some(f) => OpenFlags::from_bits_truncate(f as i32),
            None => OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
        };
        open |= OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let target = if path.len() >= 5 && path[..5].eq_ignore_ascii_case("file:") {
            open |= OpenFlags::SQLITE_OPEN_URI;
            path.to_owned()
        } else if path == ":memory:" || path.is_empty() || std::path::Path::new(path).is_absolute() {
            path.to_owned()
        } else {
            std::env::current_dir().map(|d| d.join(path).to_string_lossy().into_owned()).unwrap_or_else(|_| path.to_owned())
        };
        let conn = Connection::open_with_flags(&target, open).map_err(|e| {
            let (code, message) = parts(&e);
            let suffix = format!(": {target}");
            let message = message.strip_suffix(&suffix).map(str::to_owned).unwrap_or(message);
            DbError::Connect { state: state_for(code).to_owned(), code: i64::from(code & 0xff), message }
        })?;
        let _ = conn.busy_timeout(Duration::from_millis((timeout.max(0) as u64).saturating_mul(1000)));
        conn.set_prepared_statement_cache_capacity(64);
        Ok(Db { conn, extended: false })
    }

    pub fn set_timeout(&mut self, seconds: i64) {
        let _ = self.conn.busy_timeout(Duration::from_millis((seconds.max(0) as u64).saturating_mul(1000)));
    }

    pub fn check(&self, sql: &str) -> Result<(), DbError> {
        self.conn.prepare_cached(sql).map(|_| ()).map_err(|e| self.error(e))
    }

    pub fn execute(&mut self, sql: &str, params: &[Bound]) -> Result<Outcome, DbError> {
        let mut stmt = self.conn.prepare_cached(sql).map_err(|e| self.error(e))?;
        for param in params {
            let index = match &param.key {
                ParamKey::Pos(i) => i + 1,
                ParamKey::Name(name) => stmt.parameter_index(name).ok().flatten().unwrap_or(0),
            };
            let value = bind_value(param)?;
            stmt.raw_bind_parameter(index, value).map_err(|e| self.error(e))?;
        }
        let columns: Vec<Column> = stmt
            .columns()
            .iter()
            .map(|c| Column { name: c.name().to_owned(), decl_type: c.decl_type().map(str::to_owned), ..Column::default() })
            .collect();
        let count = columns.len();
        let mut rows = Vec::new();
        let mut types = Vec::new();
        let mut cursor = stmt.raw_query();
        loop {
            let row = match cursor.next() {
                Ok(Some(row)) => row,
                Ok(None) => break,
                Err(e) => {
                    drop(cursor);
                    drop(stmt);
                    return Err(self.error(e));
                }
            };
            let mut values = Vec::with_capacity(count);
            let mut kinds = Vec::with_capacity(count);
            for i in 0..count {
                let (value, kind) = match row.get_ref(i) {
                    Ok(ValueRef::Null) | Err(_) => (Value::Null, SQLITE_NULL),
                    Ok(ValueRef::Integer(n)) => (Value::Int(n), SQLITE_INTEGER),
                    Ok(ValueRef::Real(f)) => (Value::Float(f), SQLITE_FLOAT),
                    Ok(ValueRef::Text(t)) => (Value::Str(php_rt::bytes::from_bytes(t)), SQLITE_TEXT),
                    Ok(ValueRef::Blob(b)) => (Value::Str(php_rt::bytes::from_bytes(b)), SQLITE_BLOB),
                };
                values.push(value);
                kinds.push(kind);
            }
            rows.push(values);
            types.push(kinds);
        }
        drop(cursor);
        drop(stmt);
        let row_count = rows.is_empty().then(|| self.conn.changes() as i64);
        Ok(Outcome { result: Some(ResultSet { columns, rows, sqlite_types: types }), row_count })
    }

    pub fn table_name(&self, sql: &str, column: usize) -> Option<String> {
        let text = std::ffi::CString::new(sql).ok()?;
        let mut stmt: *mut ffi::sqlite3_stmt = std::ptr::null_mut();
        // SAFETY: the handle belongs to the open connection and `text` outlives the call.
        let rc = unsafe { ffi::sqlite3_prepare_v2(self.conn.handle(), text.as_ptr(), -1, &mut stmt, std::ptr::null_mut()) };
        if rc != ffi::SQLITE_OK || stmt.is_null() {
            return None;
        }
        // SAFETY: `stmt` is a valid prepared statement until finalized below.
        unsafe {
            let count = ffi::sqlite3_column_count(stmt);
            let raw = if (column as i32) < count { ffi::sqlite3_column_table_name(stmt, column as i32) } else { std::ptr::null() };
            let name = (!raw.is_null()).then(|| std::ffi::CStr::from_ptr(raw).to_string_lossy().into_owned());
            ffi::sqlite3_finalize(stmt);
            name
        }
    }

    pub fn exec(&mut self, sql: &str) -> Result<i64, DbError> {
        self.conn.execute_batch(sql).map_err(|e| self.error(e))?;
        Ok(self.conn.changes() as i64)
    }

    pub fn run(&mut self, sql: &str) -> Result<(), DbError> {
        self.conn.execute_batch(sql).map_err(|e| self.error(e))
    }

    pub fn in_transaction(&self) -> bool {
        !self.conn.is_autocommit()
    }

    pub fn last_insert_id(&self) -> String {
        self.conn.last_insert_rowid().to_string()
    }

    pub fn version() -> String {
        rusqlite::version().to_owned()
    }
}

fn bind_value(param: &Bound) -> Result<ToSqlOutput<'static>, DbError> {
    use rusqlite::types::Value as Sql;
    let value = &param.value;
    if value.is_null() {
        return Ok(ToSqlOutput::Owned(Sql::Null));
    }
    Ok(ToSqlOutput::Owned(match param.base_kind() {
        PARAM_NULL => Sql::Null,
        PARAM_INT | PARAM_BOOL => Sql::Integer(value.to_int()),
        PARAM_LOB => Sql::Blob(php_rt::bytes::into_bytes(value.try_to_string().map_err(crate::error::php)?)),
        _ => {
            let text = value.try_to_string().map_err(crate::error::php)?;
            if php_rt::bytes::is_utf8(&text) { Sql::Text(text) } else { Sql::Blob(php_rt::bytes::into_bytes(text)) }
        }
    }))
}

pub fn quote(text: &str) -> String {
    let text = text.split('\0').next().unwrap_or_default();
    format!("'{}'", text.replace('\'', "''"))
}
