use std::sync::{Arc, Mutex, MutexGuard};

use php_rt::builtins::StdClass;
use php_rt::{Array, Error, Key, Result, Value, arg};

use crate::conn::{Attrs, Bound, Driver, ParamKey, ResultSet};
use crate::consts::*;
use crate::error::DbError;
use crate::mysql::Native;
use crate::registry::{self, SharedConn, SharedStmt};

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub enum Mode {
    Sqlite,
    MysqlEmulated,
    MysqlNative(Native),
}

#[derive(Clone)]
pub struct FetchSpec {
    pub how: i64,
    pub class: Option<String>,
    pub ctor_args: Vec<Value>,
    pub column: i64,
    pub into: Option<Value>,
}

impl FetchSpec {
    pub fn new(how: i64) -> Self {
        Self { how, class: None, ctor_args: Vec::new(), column: 0, into: None }
    }
}

pub struct Stmt {
    pub conn: SharedConn,
    pub sql: String,
    pub mode: Mode,
    pub bound: Vec<Bound>,
    pub result: Option<ResultSet>,
    pub cursor: usize,
    pub executed: bool,
    pub row_count: i64,
    pub column_count: i64,
    pub error_code: String,
    pub einfo: Option<(i64, String)>,
    pub fetch: FetchSpec,
}

impl Drop for Stmt {
    fn drop(&mut self) {
        if let Mode::MysqlNative(native) = &self.mode
            && let Ok(mut conn) = self.conn.try_lock()
            && let Driver::Mysql(db) = &mut conn.driver
        {
            db.close(native.prepared.id);
        }
    }
}

impl Stmt {
    pub fn new(conn: SharedConn, sql: String, mode: Mode, default_fetch: i64) -> Self {
        Self {
            conn,
            sql,
            mode,
            bound: Vec::new(),
            result: None,
            cursor: 0,
            executed: false,
            row_count: 0,
            column_count: 0,
            error_code: String::new(),
            einfo: None,
            fetch: FetchSpec::new(default_fetch),
        }
    }

    pub fn clear_error(&mut self) {
        self.error_code = "00000".into();
    }

    pub fn record(&mut self, error: &DbError) {
        let state = error.state();
        if !state.is_empty() {
            self.error_code = state;
        }
        if let Some(native) = error.native() {
            self.einfo = Some(native.clone());
            let mut conn = lock(&self.conn);
            if conn.is_sqlite() {
                conn.einfo = Some(native);
            }
        }
    }

    fn register(&mut self, key: ParamKey, value: Value, kind: i64) -> std::result::Result<(), DbError> {
        let base = kind & !PARAM_FLAGS;
        let value = match (&value, base) {
            (Value::Null, _) => Value::Null,
            (_, PARAM_STR) => Value::Str(value.try_to_string().map_err(crate::error::php)?),
            (Value::Bool(b), PARAM_INT) => Value::Int(i64::from(*b)),
            (Value::Int(i), PARAM_BOOL) => Value::Bool(*i != 0),
            _ => value,
        };
        let key = match key {
            ParamKey::Name(n) if !n.starts_with(':') => ParamKey::Name(format!(":{n}")),
            other => other,
        };
        let (key, position) = match &self.mode {
            Mode::MysqlNative(native) => {
                let (key, position) = match (&native.names, key) {
                    (Some(names), ParamKey::Pos(p)) => match names.get(p) {
                        Some(name) => (ParamKey::Name(name.clone()), Some(p)),
                        None => return Err(DbError::implementation("HY093", "parameter was not defined")),
                    },
                    (Some(names), ParamKey::Name(n)) => match names.iter().position(|x| *x == n) {
                        Some(p) => (ParamKey::Name(n), Some(p)),
                        None => return Err(DbError::implementation("HY093", "parameter was not defined")),
                    },
                    (None, ParamKey::Pos(p)) => (ParamKey::Pos(p), Some(p)),
                    (None, key) => (key, None),
                };
                if !position.is_some_and(|p| p < native.prepared.params) {
                    return Err(DbError::bare("HY093"));
                }
                (key, position)
            }
            _ => {
                let position = match &key {
                    ParamKey::Pos(p) => Some(*p),
                    ParamKey::Name(_) => None,
                };
                (key, position)
            }
        };
        if let Some(p) = position {
            self.bound.retain(|b| b.key != ParamKey::Pos(p));
        }
        let entry = Bound { key, position, value, kind };
        match self.bound.iter_mut().find(|b| b.key == entry.key) {
            Some(slot) => *slot = entry,
            None => self.bound.push(entry),
        }
        Ok(())
    }

    fn run(&mut self) -> std::result::Result<(), DbError> {
        let conn = self.conn.clone();
        let mut guard = lock(&conn);
        let table_names = guard.attrs.fetch_table_names;
        let national = guard.attrs.national;
        let outcome = match (&self.mode, &mut guard.driver) {
            (Mode::Sqlite, Driver::Sqlite(db)) => db.execute(&self.sql, &self.bound)?,
            (Mode::MysqlEmulated, Driver::Mysql(db)) => {
                let sql = crate::parser::emulate(&self.sql, &self.bound, &|b| emulated_literal(db, b, national))?;
                db.query(&sql, table_names)?
            }
            (Mode::MysqlNative(native), Driver::Mysql(db)) => {
                if self.bound.len() < native.prepared.params {
                    return Err(DbError::bare("HY093"));
                }
                let mut params = Vec::with_capacity(native.prepared.params);
                for pos in 0..native.prepared.params {
                    match self.bound.iter().find(|b| b.position == Some(pos)) {
                        Some(b) => params.push(crate::mysql::bin_param(b)?),
                        None => return Err(DbError::driver("HY000", 2031, "No data supplied for parameters in prepared statement")),
                    }
                }
                db.execute(native, &params, table_names)?
            }
            _ => return Err(DbError::bare("HY000")),
        };
        drop(guard);
        let is_sqlite = matches!(self.mode, Mode::Sqlite);
        match outcome.row_count {
            Some(n) => self.row_count = n,
            None if !is_sqlite => self.row_count = 0,
            None => {}
        }
        self.column_count = outcome.result.as_ref().map_or(0, |r| r.columns.len() as i64);
        self.result = outcome.result;
        self.cursor = 0;
        self.executed = true;
        Ok(())
    }
}

fn emulated_literal(db: &crate::mysql::Db, b: &Bound, national: bool) -> std::result::Result<String, DbError> {
    if b.value.is_null() {
        return Ok("NULL".into());
    }
    Ok(match b.kind {
        PARAM_BOOL => if b.value.truthy() { "1".into() } else { "0".into() },
        PARAM_INT => b.value.to_int().to_string(),
        PARAM_NULL => "NULL".into(),
        kind => db.quote(&b.value.try_to_string().map_err(crate::error::php)?, kind, national),
    })
}

pub async fn raise(error: DbError, errmode: i64) -> Result<Value> {
    match error {
        DbError::Php(e) => Err(e),
        DbError::Plain(_) => Err(error.into_error().await),
        _ if errmode == ERRMODE_EXCEPTION => Err(error.into_error().await),
        _ => Ok(Value::Bool(false)),
    }
}

async fn fail(stmt: &SharedStmt, error: DbError) -> Result<Value> {
    let conn = {
        let mut s = lock(stmt);
        s.record(&error);
        s.conn.clone()
    };
    let errmode = lock(&conn).attrs.errmode;
    raise(error, errmode).await
}

fn this_stmt(ctx: &php_rt::Ctx) -> Result<SharedStmt> {
    registry::stmt(&ctx.this)
}

pub async fn create(conn: SharedConn, sql: String) -> std::result::Result<Value, DbError> {
    let (mode, default_fetch) = {
        let mut guard = lock(&conn);
        let default_fetch = guard.attrs.default_fetch;
        let emulate = guard.attrs.emulate;
        let mode = match &mut guard.driver {
            Driver::Sqlite(db) => {
                db.check(&sql)?;
                Mode::Sqlite
            }
            Driver::Mysql(_) if emulate => Mode::MysqlEmulated,
            Driver::Mysql(db) => {
                let placeholders = crate::parser::scan_mysql(&sql);
                let (text, names) = match crate::parser::kind(&placeholders)? {
                    crate::parser::Kind::Named => {
                        let (text, names) = crate::parser::rewrite_named(&sql, &placeholders);
                        (text, Some(names))
                    }
                    _ => (sql.clone(), None),
                };
                match db.prepare(&text) {
                    Ok(prepared) => Mode::MysqlNative(Native { prepared, names }),
                    Err(e) if crate::mysql::Db::is_unsupported(&e) => Mode::MysqlEmulated,
                    Err(e) => return Err(e),
                }
            }
        };
        (mode, default_fetch)
    };
    let def = php_rt::class::class("PDOStatement").expect("PDOStatement registered");
    let object = php_rt::class::bare(def).await.map_err(crate::error::php)?;
    php_rt::class::put(&object, "queryString", Value::Str(sql.clone()));
    let stmt = Stmt::new(conn, sql, mode, default_fetch);
    registry::store_stmt(&object, Arc::new(Mutex::new(stmt)));
    Ok(object)
}

pub async fn execute_object(object: &Value) -> std::result::Result<(), DbError> {
    let stmt = registry::stmt(object).map_err(crate::error::php)?;
    let mut s = lock(&stmt);
    s.clear_error();
    let result = s.run();
    if let Err(e) = &result {
        s.record(e);
    }
    result
}

pub async fn execute(ctx: php_rt::Ctx, args: Vec<Value>) -> Result<Value> {
    let stmt = this_stmt(&ctx)?;
    let input = arg(&args, 0);
    let outcome = {
        let mut s = lock(&stmt);
        s.clear_error();
        let mut result = Ok(());
        if let Value::Array(items) = &input {
            s.bound.clear();
            for (k, v) in items.iter() {
                let key = match k {
                    Key::Int(i) => ParamKey::Pos(*i as usize),
                    Key::Str(name) => ParamKey::Name(name.clone()),
                };
                if let Err(e) = s.register(key, v.clone(), PARAM_STR) {
                    result = Err(e);
                    break;
                }
            }
        } else if !input.is_null() {
            return Err(Error::type_error(format!(
                "PDOStatement::execute(): Argument #1 ($params) must be of type ?array, {} given",
                input.type_name()
            )));
        }
        result.and_then(|_| s.run())
    };
    match outcome {
        Ok(()) => Ok(Value::Bool(true)),
        Err(e) => fail(&stmt, e).await,
    }
}

async fn bind(ctx: php_rt::Ctx, args: Vec<Value>, method: &str) -> Result<Value> {
    let stmt = this_stmt(&ctx)?;
    let key = arg(&args, 0);
    let kind = if args.len() > 2 { arg(&args, 2).to_int() } else { PARAM_STR };
    let key = match &key {
        Value::Str(s) if s.is_empty() => {
            return Err(Error::of("ValueError", format!("PDOStatement::{method}(): Argument #1 ($param) must not be empty")));
        }
        Value::Str(s) if !key.is_numeric() => ParamKey::Name(s.clone()),
        other => {
            let n = other.to_int();
            if n < 1 {
                return Err(Error::of(
                    "ValueError",
                    format!("PDOStatement::{method}(): Argument #1 ($param) must be greater than or equal to 1"),
                ));
            }
            ParamKey::Pos((n - 1) as usize)
        }
    };
    let result = lock(&stmt).register(key, arg(&args, 1), kind);
    match result {
        Ok(()) => Ok(Value::Bool(true)),
        Err(e) => fail(&stmt, e).await,
    }
}

pub async fn bind_value(ctx: php_rt::Ctx, args: Vec<Value>) -> Result<Value> {
    bind(ctx, args, "bindValue").await
}

pub async fn bind_param(ctx: php_rt::Ctx, args: Vec<Value>) -> Result<Value> {
    bind(ctx, args, "bindParam").await
}

fn fold_case(name: &str, case: i64) -> String {
    match case {
        CASE_LOWER => name.to_ascii_lowercase(),
        CASE_UPPER => name.to_ascii_uppercase(),
        _ => name.to_owned(),
    }
}

fn convert(value: Value, attrs: &Attrs) -> Value {
    let mut value = value;
    if attrs.oracle_nulls == NULL_EMPTY_STRING && matches!(&value, Value::Str(s) if s.is_empty()) {
        value = Value::Null;
    }
    if attrs.stringify && !value.is_null() {
        value = match value {
            Value::Bool(false) => Value::from("0"),
            Value::Str(s) => Value::Str(s),
            other => Value::Str(other.to_php_string()),
        };
    }
    if value.is_null() && attrs.oracle_nulls == NULL_TO_STRING {
        value = Value::from("");
    }
    value
}

pub struct Row {
    pub names: Vec<String>,
    pub values: Vec<Value>,
}

pub fn next_row(stmt: &SharedStmt) -> Option<Row> {
    let mut s = lock(stmt);
    if !s.executed {
        return None;
    }
    let raw = {
        let cursor = s.cursor;
        let result = s.result.as_ref()?;
        let row = result.rows.get(cursor)?.clone();
        let names: Vec<String> = result.columns.iter().map(|c| c.name.clone()).collect();
        (names, row)
    };
    s.cursor += 1;
    let conn = s.conn.clone();
    drop(s);
    let attrs = &lock(&conn).attrs;
    let names = raw.0.iter().map(|n| fold_case(n, attrs.case)).collect();
    let values = raw.1.into_iter().map(|v| convert(v, attrs)).collect();
    Some(Row { names, values })
}

async fn instantiate_into(class: &str, row: &Row, start: usize, flags: i64, ctor_args: &[Value], caller: &str) -> Result<Value> {
    if class.trim_start_matches('\\').eq_ignore_ascii_case("stdClass") {
        let object = StdClass::new();
        for (name, value) in row.names.iter().zip(&row.values).skip(start) {
            object.set_prop(name, value.clone());
        }
        return Ok(object.into_value());
    }
    let def = php_rt::class::class(class)
        .filter(|d| !d.is_interface && !d.is_abstract)
        .ok_or_else(|| Error::type_error(format!("{caller} must be a valid class")))?;
    let object = php_rt::class::bare(def).await?;
    let constructor = php_rt::class::find_method(def.name, "__construct").is_some();
    if constructor && flags & FETCH_PROPS_LATE != 0 {
        object.call("__construct", ctor_args.to_vec()).await?;
    }
    for (name, value) in row.names.iter().zip(&row.values).skip(start) {
        object.set_prop(name, value.clone())?;
    }
    if constructor && flags & FETCH_PROPS_LATE == 0 {
        object.call("__construct", ctor_args.to_vec()).await?;
    }
    Ok(object)
}

fn symtable_insert(array: &mut Array, name: &str, value: Value) {
    array.insert_key(Key::from_str(name), value);
}

async fn build(how: i64, flags: i64, spec: &FetchSpec, row: Row, start: usize, caller: &str) -> Result<Value> {
    match how {
        FETCH_ASSOC => {
            let mut a = Array::new();
            for (n, v) in row.names.iter().zip(row.values).skip(start) {
                symtable_insert(&mut a, n, v);
            }
            Ok(Value::from(a))
        }
        FETCH_NUM => Ok(Value::from(row.values.into_iter().skip(start).collect::<Vec<_>>())),
        FETCH_BOTH | FETCH_DEFAULT => {
            let mut a = Array::new();
            for (i, (n, v)) in row.names.iter().zip(row.values).enumerate().skip(start) {
                symtable_insert(&mut a, n, v.clone());
                let key = Key::Int((i - start) as i64);
                if a.get_key(&key).is_none() {
                    a.insert_key(key, v);
                }
            }
            Ok(Value::from(a))
        }
        FETCH_NAMED => {
            let mut a = Array::new();
            for (n, v) in row.names.iter().zip(row.values).skip(start) {
                let key = Key::Str(n.clone());
                match a.get_key(&key).cloned() {
                    Some(Value::Array(existing)) => {
                        let mut list = (*existing).clone();
                        list.push(v);
                        a.insert_key(key, Value::from(list));
                    }
                    Some(existing) => a.insert_key(key, Value::from(vec![existing, v])),
                    None => a.insert_key(key, v),
                }
            }
            Ok(Value::from(a))
        }
        FETCH_OBJ | FETCH_LAZY => instantiate_into("stdClass", &row, start, 0, &[], caller).await,
        FETCH_CLASS => {
            let (class, start) = if flags & FETCH_CLASSTYPE != 0 {
                let name = row.values.get(start).filter(|v| !v.is_null()).map(Value::to_php_string);
                let class = name.filter(|n| php_rt::class::class(n).is_some()).unwrap_or_else(|| "stdClass".to_owned());
                (class, start + 1)
            } else {
                (spec.class.clone().unwrap_or_else(|| "stdClass".to_owned()), start)
            };
            instantiate_into(&class, &row, start, flags, &spec.ctor_args, caller).await
        }
        FETCH_INTO => {
            let Some(target) = spec.into.clone() else {
                return Err(Error::of("Error", "No fetch-into object specified."));
            };
            for (n, v) in row.names.iter().zip(row.values).skip(start) {
                target.set_prop(n, v)?;
            }
            Ok(target)
        }
        FETCH_COLUMN => {
            let col = spec.column.max(0) as usize;
            Ok(row.values.into_iter().nth(col).unwrap_or_default())
        }
        FETCH_BOUND => Ok(Value::Bool(true)),
        _ => Err(Error::of("ValueError", "Fetch mode must be a bitmask of PDO::FETCH_* constants")),
    }
}

fn verify_mode(mode: i64, method: &str, fetch_all: bool) -> Result<()> {
    let base = mode & !FETCH_FLAGS;
    if !(0..=FETCH_KEY_PAIR).contains(&base) {
        return Err(Error::of("ValueError", format!("PDOStatement::{method}(): Argument #1 ($mode) must be a bitmask of PDO::FETCH_* constants")));
    }
    if base == FETCH_FUNC && !fetch_all {
        return Err(Error::of("ValueError", "Can only use PDO::FETCH_FUNC in PDOStatement::fetchAll()"));
    }
    if base == FETCH_LAZY && fetch_all {
        return Err(Error::of("ValueError", format!("PDOStatement::{method}(): Argument #1 ($mode) cannot be PDO::FETCH_LAZY in PDOStatement::fetchAll()")));
    }
    if base != FETCH_CLASS && mode & FETCH_CLASSTYPE == FETCH_CLASSTYPE {
        return Err(Error::of("ValueError", format!("PDOStatement::{method}(): Argument #1 ($mode) must use PDO::FETCH_CLASSTYPE with PDO::FETCH_CLASS")));
    }
    Ok(())
}

fn key_pair_error() -> DbError {
    DbError::implementation("HY000", "PDO::FETCH_KEY_PAIR fetch mode requires the result set to contain exactly 2 columns.")
}

fn pair_key(value: &Value) -> Key {
    match value {
        Value::Int(i) => Key::Int(*i),
        other => Key::from_str(&other.to_php_string()),
    }
}

pub async fn fetch(ctx: php_rt::Ctx, args: Vec<Value>) -> Result<Value> {
    let stmt = this_stmt(&ctx)?;
    let mode = if args.is_empty() { FETCH_DEFAULT } else { arg(&args, 0).to_int() };
    verify_mode(mode, "fetch", false)?;
    fetch_one(&stmt, mode).await
}

pub async fn fetch_one(stmt: &SharedStmt, mode: i64) -> Result<Value> {
    let spec = {
        let mut s = lock(stmt);
        s.clear_error();
        s.fetch.clone()
    };
    let how = if mode & !FETCH_FLAGS == FETCH_DEFAULT { spec.how } else { mode };
    let (base, flags) = (how & !FETCH_FLAGS, how & FETCH_FLAGS);
    let Some(row) = next_row(stmt) else { return Ok(Value::Bool(false)) };
    if base == FETCH_KEY_PAIR && row.values.len() != 2 {
        return fail(stmt, key_pair_error()).await;
    }
    if base == FETCH_COLUMN && spec.column as usize >= row.values.len() {
        return Err(Error::of("ValueError", "Invalid column index"));
    }
    if base == FETCH_KEY_PAIR {
        let mut a = Array::new();
        let mut values = row.values.into_iter();
        let k = values.next().unwrap_or_default();
        a.insert_key(pair_key(&k), values.next().unwrap_or_default());
        return Ok(Value::from(a));
    }
    build(base, flags, &spec, row, 0, "PDOStatement::fetch(): Argument #1").await
}

pub async fn fetch_all(ctx: php_rt::Ctx, args: Vec<Value>) -> Result<Value> {
    let stmt = this_stmt(&ctx)?;
    let mode = if args.is_empty() { FETCH_DEFAULT } else { arg(&args, 0).to_int() };
    verify_mode(mode, "fetchAll", true)?;
    let mut spec = lock(&stmt).fetch.clone();
    let mut func = None;
    match mode & !FETCH_FLAGS {
        FETCH_CLASS => {
            spec.class = Some(match args.get(1) {
                None | Some(Value::Null) => "stdClass".to_owned(),
                Some(Value::Str(s)) => {
                    if !s.eq_ignore_ascii_case("stdClass") && php_rt::class::class(s).is_none() {
                        return Err(Error::type_error("PDOStatement::fetchAll(): Argument #2 must be a valid class"));
                    }
                    s.clone()
                }
                Some(other) => {
                    return Err(Error::type_error(format!("PDOStatement::fetchAll(): Argument #2 must be of type string, {} given", other.type_name())));
                }
            });
            spec.ctor_args = arg(&args, 2).as_array().map(|a| a.values().cloned().collect()).unwrap_or_default();
        }
        FETCH_FUNC => {
            if args.len() != 2 {
                return Err(Error::of("ArgumentCountError", format!("PDOStatement::fetchAll() expects exactly 2 argument for PDO::FETCH_FUNC, {} given", args.len())));
            }
            func = Some(arg(&args, 1));
        }
        FETCH_COLUMN => {
            if args.len() > 2 {
                return Err(Error::of("ArgumentCountError", format!("PDOStatement::fetchAll() expects at most 2 argument for the fetch mode provided, {} given", args.len())));
            }
            spec.column = match args.get(1) {
                Some(Value::Int(i)) if *i < 0 => return Err(Error::of("ValueError", "PDOStatement::fetchAll(): Argument #2 must be greater than or equal to 0")),
                Some(Value::Int(i)) => *i,
                Some(other) => return Err(Error::type_error(format!("PDOStatement::fetchAll(): Argument #2 must be of type int, {} given", other.type_name()))),
                None if mode & FETCH_GROUP != 0 => -1,
                None => 0,
            };
            lock(&stmt).fetch.column = spec.column;
        }
        FETCH_DEFAULT => {
            if args.len() > 1 {
                return Err(Error::of("ArgumentCountError", format!("PDOStatement::fetchAll() expects exactly 1 argument for the fetch mode provided, {} given", args.len())));
            }
        }
        _ if args.len() > 1 => {
            return Err(Error::of("ArgumentCountError", format!("PDOStatement::fetchAll() expects exactly 1 argument for the fetch mode provided, {} given", args.len())));
        }
        _ => {}
    }
    let mut how = mode;
    if mode & !FETCH_FLAGS == FETCH_DEFAULT {
        how = (mode & FETCH_FLAGS) | spec.how;
    }
    lock(&stmt).clear_error();
    let (base, flags) = (how & !FETCH_FLAGS, how & FETCH_FLAGS);
    let grouped = flags & FETCH_GROUP != 0 || base == FETCH_KEY_PAIR;
    let mut out = Array::new();
    if base == FETCH_KEY_PAIR {
        while let Some(row) = next_row(&stmt) {
            if row.values.len() != 2 {
                fail(&stmt, key_pair_error()).await?;
                return Ok(Value::from(out));
            }
            let mut values = row.values.into_iter();
            let k = values.next().unwrap_or_default();
            out.insert_key(pair_key(&k), values.next().unwrap_or_default());
        }
        return Ok(Value::from(out));
    }
    while let Some(row) = next_row(&stmt) {
        if base == FETCH_COLUMN {
            let col = if flags & FETCH_GROUP != 0 && spec.column == -1 { 1 } else { spec.column };
            if col as usize >= row.values.len() {
                return Err(Error::of("ValueError", "Invalid column index"));
            }
        }
        if !grouped {
            let value = match &func {
                Some(f) => php_rt::invoke(f, row.values).await?,
                None => build(base, flags, &spec, row, 0, "PDOStatement::fetchAll(): Argument #2").await?,
            };
            out.push(value);
            continue;
        }
        let (group, value) = if base == FETCH_COLUMN {
            let col = spec.column;
            let (g, v) = if col == -1 {
                (0, 1)
            } else if col > 0 {
                (col as usize, 0)
            } else {
                (0, 0)
            };
            (row.values[g].clone(), row.values[v].clone())
        } else {
            let group = row.values.first().cloned().unwrap_or_default();
            let value = match &func {
                Some(f) => php_rt::invoke(f, row.values.into_iter().skip(1).collect()).await?,
                None => build(base, flags, &spec, row, 1, "PDOStatement::fetchAll(): Argument #2").await?,
            };
            (group, value)
        };
        let key = Key::from_str(&group.to_php_string());
        if flags & FETCH_UNIQUE == FETCH_UNIQUE {
            out.insert_key(key, value);
        } else {
            let mut list = match out.get_key(&key) {
                Some(Value::Array(a)) => (**a).clone(),
                _ => Array::new(),
            };
            list.push(value);
            out.insert_key(key, Value::from(list));
        }
    }
    Ok(Value::from(out))
}

pub async fn fetch_column(ctx: php_rt::Ctx, args: Vec<Value>) -> Result<Value> {
    let stmt = this_stmt(&ctx)?;
    let col = arg(&args, 0).to_int();
    lock(&stmt).clear_error();
    let Some(row) = next_row(&stmt) else { return Ok(Value::Bool(false)) };
    if col < 0 {
        return Err(Error::of("ValueError", "Column index must be greater than or equal to 0"));
    }
    row.values.into_iter().nth(col as usize).ok_or_else(|| Error::of("ValueError", "Invalid column index"))
}

pub async fn fetch_object(ctx: php_rt::Ctx, args: Vec<Value>) -> Result<Value> {
    let stmt = this_stmt(&ctx)?;
    let class = match arg(&args, 0) {
        Value::Null => "stdClass".to_owned(),
        other => {
            let name = other.to_php_string();
            if !name.eq_ignore_ascii_case("stdClass") && php_rt::class::class(&name).is_none() {
                return Err(Error::type_error(format!(
                    "PDOStatement::fetchObject(): Argument #1 ($class) must be a valid class name, {name} given"
                )));
            }
            name
        }
    };
    let ctor_args: Vec<Value> = arg(&args, 1).as_array().map(|a| a.values().cloned().collect()).unwrap_or_default();
    lock(&stmt).clear_error();
    let Some(row) = next_row(&stmt) else { return Ok(Value::Bool(false)) };
    instantiate_into(&class, &row, 0, 0, &ctor_args, "PDOStatement::fetchObject(): Argument #1 ($class)").await
}

pub async fn set_fetch_mode(ctx: php_rt::Ctx, args: Vec<Value>) -> Result<Value> {
    let stmt = this_stmt(&ctx)?;
    let mode = arg(&args, 0).to_int();
    verify_mode(mode, "setFetchMode", false)?;
    let extra = args.len().saturating_sub(1);
    let mut spec = FetchSpec::new(mode);
    let count_error = |expected: &str| {
        Error::of(
            "ArgumentCountError",
            format!("PDOStatement::setFetchMode() expects {expected} for the fetch mode provided, {} given", args.len()),
        )
    };
    match mode & !FETCH_FLAGS {
        FETCH_COLUMN => {
            if extra != 1 {
                return Err(count_error("exactly 2 arguments"));
            }
            spec.column = arg(&args, 1).to_int();
        }
        FETCH_CLASS => {
            if mode & FETCH_CLASSTYPE != 0 {
                if extra > 0 {
                    return Err(count_error("exactly 1 argument"));
                }
            } else {
                if extra == 0 {
                    return Err(count_error("at least 2 arguments"));
                }
                let class = arg(&args, 1).to_php_string();
                if !class.eq_ignore_ascii_case("stdClass") && php_rt::class::class(&class).is_none() {
                    return Err(Error::type_error("PDOStatement::setFetchMode(): Argument #2 must be a valid class"));
                }
                spec.class = Some(class);
                spec.ctor_args = arg(&args, 2).as_array().map(|a| a.values().cloned().collect()).unwrap_or_default();
            }
        }
        FETCH_INTO => {
            if extra != 1 {
                return Err(count_error("exactly 2 arguments"));
            }
            spec.into = Some(arg(&args, 1));
        }
        _ => {
            if extra > 0 {
                return Err(count_error("exactly 1 argument"));
            }
        }
    }
    lock(&stmt).fetch = spec;
    Ok(Value::Bool(true))
}

pub async fn row_count(ctx: php_rt::Ctx, _: Vec<Value>) -> Result<Value> {
    let stmt = this_stmt(&ctx)?;
    Ok(Value::Int(lock(&stmt).row_count))
}

pub async fn column_count_method(ctx: php_rt::Ctx, _: Vec<Value>) -> Result<Value> {
    let stmt = this_stmt(&ctx)?;
    Ok(Value::Int(lock(&stmt).column_count))
}

pub async fn close_cursor(ctx: php_rt::Ctx, _: Vec<Value>) -> Result<Value> {
    let stmt = this_stmt(&ctx)?;
    let mut s = lock(&stmt);
    s.clear_error();
    if !matches!(s.mode, Mode::Sqlite) {
        s.result = None;
    }
    s.cursor = s.result.as_ref().map_or(0, |r| r.rows.len());
    s.executed = false;
    Ok(Value::Bool(true))
}

pub async fn error_code(ctx: php_rt::Ctx, _: Vec<Value>) -> Result<Value> {
    let stmt = this_stmt(&ctx)?;
    let s = lock(&stmt).error_code.clone();
    Ok(if s.is_empty() { Value::Null } else { Value::Str(s) })
}

pub async fn error_info(ctx: php_rt::Ctx, _: Vec<Value>) -> Result<Value> {
    let stmt = this_stmt(&ctx)?;
    let s = lock(&stmt);
    let conn = lock(&s.conn);
    let einfo = if conn.is_sqlite() { conn.einfo.clone() } else { s.einfo.clone() };
    Ok(Value::from(info_array(&s.error_code, einfo)))
}

pub fn info_array(code: &str, einfo: Option<(i64, String)>) -> Vec<Value> {
    let mut out = vec![Value::from(code)];
    if let Some((native, message)) = einfo.filter(|(n, _)| *n != 0) {
        out.push(Value::Int(native));
        out.push(Value::Str(message));
    }
    while out.len() < 3 {
        out.push(Value::Null);
    }
    out
}

pub async fn get_column_meta(ctx: php_rt::Ctx, args: Vec<Value>) -> Result<Value> {
    let stmt = this_stmt(&ctx)?;
    let colno = arg(&args, 0).to_int();
    if colno < 0 {
        return Err(Error::of("ValueError", "PDOStatement::getColumnMeta(): Argument #1 ($column) must be greater than or equal to 0"));
    }
    let meta = (|| -> std::result::Result<Value, DbError> {
        let mut s = lock(&stmt);
        s.clear_error();
        let (case, table) = {
            let mut conn = lock(&s.conn);
            let case = conn.attrs.case;
            let table = match &mut conn.driver {
                Driver::Sqlite(db) => db.table_name(&s.sql, colno as usize),
                Driver::Mysql(_) => None,
            };
            (case, table)
        };
        let executed = s.executed;
        let cursor = s.cursor;
        let sqlite = matches!(s.mode, Mode::Sqlite);
        let Some(result) = s.result.as_ref().filter(|_| executed || !sqlite) else { return Ok(Value::Bool(false)) };
        let Some(col) = result.columns.get(colno as usize) else {
            if sqlite && cursor < result.rows.len() {
                return Err(DbError::driver("HY000", 100, "another row available"));
            }
            return Ok(Value::Bool(false));
        };
        let mut a = Array::new();
        if sqlite {
            let row = if cursor == 0 { 0 } else { cursor - 1 };
            let kind = result.sqlite_types.get(row).and_then(|r| r.get(colno as usize)).copied().unwrap_or(crate::sqlite::SQLITE_NULL);
            let (native, pdo_type) = match kind {
                crate::sqlite::SQLITE_NULL => ("null", PARAM_NULL),
                crate::sqlite::SQLITE_FLOAT => ("double", PARAM_STR),
                crate::sqlite::SQLITE_INTEGER => ("integer", PARAM_INT),
                _ => ("string", PARAM_STR),
            };
            a.insert_key(Key::from_str("native_type"), Value::from(native));
            a.insert_key(Key::from_str("pdo_type"), Value::Int(pdo_type));
            if let Some(decl) = &col.decl_type {
                a.insert_key(Key::from_str("sqlite:decl_type"), Value::from(decl.as_str()));
            }
            if let Some(table) = table {
                a.insert_key(Key::from_str("table"), Value::Str(table));
            }
            let flags: Vec<Value> = if kind == crate::sqlite::SQLITE_BLOB { vec![Value::from("blob")] } else { Vec::new() };
            a.insert_key(Key::from_str("flags"), Value::from(flags));
            a.insert_key(Key::from_str("name"), Value::from(fold_case(&col.name, case)));
            a.insert_key(Key::from_str("len"), Value::Int(-1));
            a.insert_key(Key::from_str("precision"), Value::Int(0));
        } else if let Some(def) = &col.mysql {
            mysql_meta(&mut a, def);
            a.insert_key(Key::from_str("name"), Value::from(fold_case(&col.name, case)));
            a.insert_key(Key::from_str("len"), Value::Int(i64::from(def.length)));
            a.insert_key(Key::from_str("precision"), Value::Int(i64::from(def.decimals)));
        }
        Ok(Value::from(a))
    })();
    match meta {
        Ok(v) => Ok(v),
        Err(e) => fail(&stmt, e).await,
    }
}

fn mysql_meta(a: &mut Array, def: &crate::mysql::wire::ColumnDef) {
    use crate::mysql::wire::*;
    let mut flags = Vec::new();
    if def.flags & NOT_NULL_FLAG != 0 {
        flags.push(Value::from("not_null"));
    }
    if def.flags & PRI_KEY_FLAG != 0 {
        flags.push(Value::from("primary_key"));
    }
    if def.flags & MULTIPLE_KEY_FLAG != 0 {
        flags.push(Value::from("multiple_key"));
    }
    if def.flags & UNIQUE_KEY_FLAG != 0 {
        flags.push(Value::from("unique_key"));
    }
    if def.flags & BLOB_FLAG != 0 {
        flags.push(Value::from("blob"));
    }
    let native = match def.kind {
        TYPE_STRING => Some("STRING"),
        TYPE_VAR_STRING => Some("VAR_STRING"),
        TYPE_TINY => Some("TINY"),
        TYPE_BIT => Some("BIT"),
        TYPE_SHORT => Some("SHORT"),
        TYPE_LONG => Some("LONG"),
        TYPE_LONGLONG => Some("LONGLONG"),
        TYPE_INT24 => Some("INT24"),
        TYPE_FLOAT => Some("FLOAT"),
        TYPE_DOUBLE => Some("DOUBLE"),
        TYPE_DECIMAL => Some("DECIMAL"),
        TYPE_NEWDECIMAL => Some("NEWDECIMAL"),
        TYPE_GEOMETRY => Some("GEOMETRY"),
        TYPE_TIMESTAMP => Some("TIMESTAMP"),
        TYPE_YEAR => Some("YEAR"),
        TYPE_SET => Some("SET"),
        TYPE_ENUM => Some("ENUM"),
        TYPE_DATE => Some("DATE"),
        TYPE_NEWDATE => Some("NEWDATE"),
        TYPE_JSON => Some("JSON"),
        TYPE_TIME => Some("TIME"),
        TYPE_DATETIME => Some("DATETIME"),
        TYPE_TINY_BLOB => Some("TINY_BLOB"),
        TYPE_MEDIUM_BLOB => Some("MEDIUM_BLOB"),
        TYPE_LONG_BLOB => Some("LONG_BLOB"),
        TYPE_BLOB => Some("BLOB"),
        TYPE_NULL => Some("NULL"),
        _ => None,
    };
    if let Some(native) = native {
        a.insert_key(Key::from_str("native_type"), Value::from(native));
    }
    let pdo_type = match def.kind {
        TYPE_BIT | TYPE_YEAR | TYPE_TINY | TYPE_SHORT | TYPE_INT24 | TYPE_LONG | TYPE_LONGLONG => PARAM_INT,
        _ => PARAM_STR,
    };
    a.insert_key(Key::from_str("pdo_type"), Value::Int(pdo_type));
    a.insert_key(Key::from_str("flags"), Value::from(flags));
    a.insert_key(Key::from_str("table"), Value::from(def.table.as_str()));
}

pub async fn get_iterator(ctx: php_rt::Ctx, _: Vec<Value>) -> Result<Value> {
    let stmt = this_stmt(&ctx)?;
    let def = php_rt::class::class("InternalIterator").expect("InternalIterator registered");
    let iterator = php_rt::class::bare(def).await?;
    php_rt::class::put(&iterator, "__statement", ctx.this.clone());
    let first = fetch_one(&stmt, FETCH_DEFAULT).await?;
    php_rt::class::put(&iterator, "__key", Value::Int(0));
    php_rt::class::put(&iterator, "__current", first);
    Ok(iterator)
}

pub async fn iterator_next(ctx: php_rt::Ctx, _: Vec<Value>) -> Result<Value> {
    let statement = ctx.this.prop("__statement");
    let stmt = registry::stmt(&statement)?;
    let next = fetch_one(&stmt, FETCH_DEFAULT).await?;
    let key = ctx.this.prop("__key").to_int();
    php_rt::class::put(&ctx.this, "__key", Value::Int(key + 1));
    php_rt::class::put(&ctx.this, "__current", next);
    Ok(Value::Null)
}

pub async fn iterator_valid(ctx: php_rt::Ctx, _: Vec<Value>) -> Result<Value> {
    Ok(Value::Bool(!matches!(ctx.this.prop("__current"), Value::Bool(false))))
}

pub async fn iterator_current(ctx: php_rt::Ctx, _: Vec<Value>) -> Result<Value> {
    Ok(ctx.this.prop("__current"))
}

pub async fn iterator_key(ctx: php_rt::Ctx, _: Vec<Value>) -> Result<Value> {
    Ok(ctx.this.prop("__key"))
}

pub async fn noop(_: php_rt::Ctx, _: Vec<Value>) -> Result<Value> {
    Ok(Value::Null)
}

pub async fn unsupported_false(_: php_rt::Ctx, _: Vec<Value>) -> Result<Value> {
    Ok(Value::Bool(false))
}
