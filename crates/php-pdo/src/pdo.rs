use std::sync::{Arc, Mutex};

use php_rt::{Array, Error, Key, Result, Value, arg};

use crate::conn::{Attrs, Conn, Driver};
use crate::consts::*;
use crate::error::DbError;
use crate::registry::{self, SharedConn};
use crate::statement::{self, lock, raise};

fn option(options: &Array, attr: i64) -> Option<&Value> {
    options.get_key(&Key::Int(attr))
}

fn connect_error(message: &str) -> DbError {
    DbError::Plain(message.to_owned())
}

pub async fn construct(ctx: php_rt::Ctx, args: Vec<Value>) -> Result<Value> {
    let dsn = arg(&args, 0).to_php_string();
    let user = arg(&args, 1);
    let password = arg(&args, 2);
    let options = match arg(&args, 3) {
        Value::Array(a) => (*a).clone(),
        Value::Null => Array::new(),
        other => {
            return Err(Error::type_error(format!(
                "PDO::__construct(): Argument #4 ($options) must be of type ?array, {} given",
                other.type_name()
            )));
        }
    };
    let Some((driver, rest)) = dsn.split_once(':') else {
        return Err(connect_error("PDO::__construct(): Argument #1 ($dsn) must be a valid data source name").into_error().await);
    };
    let mut attrs = Attrs::default();
    let driver = match driver {
        "sqlite" => {
            let flags = option(&options, SQLITE_ATTR_OPEN_FLAGS).map(Value::to_int);
            let timeout = option(&options, ATTR_TIMEOUT).map_or(60, Value::to_int);
            match crate::sqlite::Db::open(rest, flags, timeout) {
                Ok(db) => Driver::Sqlite(db),
                Err(e) => return Err(e.into_error().await),
            }
        }
        "mysql" => {
            let parsed = crate::mysql::parse_dsn(rest);
            attrs.emulate = option(&options, ATTR_EMULATE_PREPARES)
                .or_else(|| option(&options, MYSQL_ATTR_DIRECT_QUERY))
                .is_none_or(Value::truthy);
            let stringify = option(&options, ATTR_STRINGIFY_FETCHES).is_some_and(Value::truthy);
            let opts = crate::mysql::Options {
                found_rows: option(&options, MYSQL_ATTR_FOUND_ROWS).is_some_and(Value::truthy),
                init_command: option(&options, MYSQL_ATTR_INIT_COMMAND).map(Value::to_php_string),
                timeout: option(&options, ATTR_TIMEOUT).map_or(30, Value::to_int),
                native_numbers: !stringify,
            };
            let user = if user.is_null() { parsed.user.clone().unwrap_or_default() } else { user.to_php_string() };
            let password = if password.is_null() { parsed.password.clone().unwrap_or_default() } else { password.to_php_string() };
            match crate::mysql::Db::connect(&parsed, &user, &password, &opts) {
                Ok(db) => Driver::Mysql(db),
                Err(e) => return Err(e.into_error().await),
            }
        }
        _ => return Err(connect_error("could not find driver").into_error().await),
    };
    let conn: SharedConn = Arc::new(Mutex::new(Conn { driver, attrs, error_code: String::new(), einfo: None }));
    registry::store_conn(&ctx.this, conn.clone());
    for (key, value) in options.iter() {
        if let Key::Int(attr) = key {
            set_attribute_inner(&conn, *attr, value.clone()).await?;
        }
    }
    Ok(Value::Null)
}

fn this_conn(ctx: &php_rt::Ctx) -> Result<SharedConn> {
    registry::conn(&ctx.this)
}

async fn fail(conn: &SharedConn, error: DbError) -> Result<Value> {
    let errmode = {
        let mut c = lock(conn);
        c.record(&error);
        c.attrs.errmode
    };
    raise(error, errmode).await
}

pub async fn prepare(ctx: php_rt::Ctx, args: Vec<Value>) -> Result<Value> {
    let conn = this_conn(&ctx)?;
    let sql = arg(&args, 0).try_to_string()?;
    lock(&conn).clear_error();
    match statement::create(conn.clone(), sql).await {
        Ok(stmt) => Ok(stmt),
        Err(e) => fail(&conn, e).await,
    }
}

pub async fn query(ctx: php_rt::Ctx, args: Vec<Value>) -> Result<Value> {
    let conn = this_conn(&ctx)?;
    let sql = arg(&args, 0).try_to_string()?;
    if sql.is_empty() {
        return Err(Error::of("ValueError", "PDO::query(): Argument #1 ($query) must not be empty"));
    }
    lock(&conn).clear_error();
    let stmt = match statement::create(conn.clone(), sql).await {
        Ok(stmt) => stmt,
        Err(e) => return fail(&conn, e).await,
    };
    if args.len() > 1 && !arg(&args, 1).is_null() {
        stmt.call("setFetchMode", args[1..].to_vec()).await?;
    }
    match statement::execute_object(&stmt).await {
        Ok(()) => Ok(stmt),
        Err(e) => fail(&conn, e).await,
    }
}

pub async fn exec(ctx: php_rt::Ctx, args: Vec<Value>) -> Result<Value> {
    let conn = this_conn(&ctx)?;
    let sql = arg(&args, 0).try_to_string()?;
    if sql.is_empty() {
        return Err(Error::of("ValueError", "PDO::exec(): Argument #1 ($statement) must not be empty"));
    }
    let result = {
        let mut c = lock(&conn);
        c.clear_error();
        c.exec(&sql)
    };
    match result {
        Ok(n) => Ok(Value::Int(n)),
        Err(e) => fail(&conn, e).await,
    }
}

pub async fn last_insert_id(ctx: php_rt::Ctx, _: Vec<Value>) -> Result<Value> {
    let conn = this_conn(&ctx)?;
    let mut c = lock(&conn);
    c.clear_error();
    Ok(Value::Str(c.last_insert_id()))
}

pub async fn begin_transaction(ctx: php_rt::Ctx, _: Vec<Value>) -> Result<Value> {
    let conn = this_conn(&ctx)?;
    let result = {
        let mut c = lock(&conn);
        if c.in_transaction() {
            Err(DbError::Plain("There is already an active transaction".into()))
        } else {
            c.begin()
        }
    };
    match result {
        Ok(()) => Ok(Value::Bool(true)),
        Err(e) => fail(&conn, e).await,
    }
}

pub async fn commit(ctx: php_rt::Ctx, _: Vec<Value>) -> Result<Value> {
    let conn = this_conn(&ctx)?;
    let result = {
        let mut c = lock(&conn);
        if !c.in_transaction() { Err(DbError::Plain("There is no active transaction".into())) } else { c.commit() }
    };
    match result {
        Ok(()) => Ok(Value::Bool(true)),
        Err(e) => fail(&conn, e).await,
    }
}

pub async fn roll_back(ctx: php_rt::Ctx, _: Vec<Value>) -> Result<Value> {
    let conn = this_conn(&ctx)?;
    let result = {
        let mut c = lock(&conn);
        if !c.in_transaction() { Err(DbError::Plain("There is no active transaction".into())) } else { c.rollback() }
    };
    match result {
        Ok(()) => Ok(Value::Bool(true)),
        Err(e) => fail(&conn, e).await,
    }
}

pub async fn in_transaction(ctx: php_rt::Ctx, _: Vec<Value>) -> Result<Value> {
    let conn = this_conn(&ctx)?;
    let mut c = lock(&conn);
    Ok(Value::Bool(c.in_transaction()))
}

pub async fn quote(ctx: php_rt::Ctx, args: Vec<Value>) -> Result<Value> {
    let conn = this_conn(&ctx)?;
    let text = arg(&args, 0).try_to_string()?;
    let kind = if args.len() > 1 { arg(&args, 1).to_int() } else { PARAM_STR };
    let mut c = lock(&conn);
    c.clear_error();
    Ok(Value::Str(c.quote(&text, kind)))
}

pub async fn error_code(ctx: php_rt::Ctx, _: Vec<Value>) -> Result<Value> {
    let conn = this_conn(&ctx)?;
    let c = lock(&conn);
    Ok(if c.error_code.is_empty() { Value::Null } else { Value::Str(c.error_code.clone()) })
}

pub async fn error_info(ctx: php_rt::Ctx, _: Vec<Value>) -> Result<Value> {
    let conn = this_conn(&ctx)?;
    let c = lock(&conn);
    let einfo = if c.error_code == "00000" { None } else { c.einfo.clone() };
    Ok(Value::from(statement::info_array(&c.error_code, einfo)))
}

pub async fn get_available_drivers(_: php_rt::Ctx, _: Vec<Value>) -> Result<Value> {
    Ok(Value::from(vec![Value::from("sqlite"), Value::from("mysql")]))
}

fn long_param(value: &Value) -> Result<i64> {
    match value {
        Value::Int(i) => Ok(*i),
        Value::Bool(b) => Ok(i64::from(*b)),
        Value::Str(s) if s.trim().parse::<i64>().is_ok() => Ok(s.trim().parse().unwrap_or(0)),
        other => Err(Error::type_error(format!(
            "Attribute value must be of type int for selected attribute, {} given",
            type_label(other)
        ))),
    }
}

fn type_label(value: &Value) -> String {
    match value {
        Value::Object(o) => o.class().to_owned(),
        Value::Bool(true) => "true".into(),
        Value::Bool(false) => "false".into(),
        other => other.type_name().to_owned(),
    }
}

fn bool_param(value: &Value) -> Result<bool> {
    match value {
        Value::Bool(b) => Ok(*b),
        Value::Int(i) => Ok(*i != 0),
        Value::Str(_) if value.is_numeric() => Ok(value.to_int() != 0),
        other => Err(Error::type_error(format!(
            "Attribute value must be of type bool for selected attribute, {} given",
            type_label(other)
        ))),
    }
}

async fn set_attribute_inner(conn: &SharedConn, attr: i64, value: Value) -> Result<bool> {
    match attr {
        ATTR_ERRMODE => {
            let mode = long_param(&value)?;
            if !(ERRMODE_SILENT..=ERRMODE_EXCEPTION).contains(&mode) {
                return Err(Error::of("ValueError", "Error mode must be one of the PDO::ERRMODE_* constants"));
            }
            lock(conn).attrs.errmode = mode;
            Ok(true)
        }
        ATTR_CASE => {
            let mode = long_param(&value)?;
            if !matches!(mode, CASE_NATURAL | CASE_UPPER | CASE_LOWER) {
                return Err(Error::of("ValueError", "Case folding mode must be one of the PDO::CASE_* constants"));
            }
            lock(conn).attrs.case = mode;
            Ok(true)
        }
        ATTR_ORACLE_NULLS => {
            let mode = long_param(&value)?;
            if !matches!(mode, NULL_NATURAL | NULL_EMPTY_STRING | NULL_TO_STRING) {
                return Err(Error::of("ValueError", "PDO::ATTR_ORACLE_NULLS must be one of the PDO::NULL_* constants"));
            }
            lock(conn).attrs.oracle_nulls = mode;
            Ok(true)
        }
        ATTR_DEFAULT_FETCH_MODE => {
            let mode = match &value {
                Value::Array(a) => {
                    if matches!(a.get_key(&Key::Int(0)), Some(Value::Int(FETCH_INTO | FETCH_CLASS))) {
                        return Err(Error::of("ValueError", "PDO::FETCH_INTO and PDO::FETCH_CLASS cannot be set as the default fetch mode"));
                    }
                    i64::from(!a.is_empty())
                }
                other => long_param(other)?,
            };
            if mode == FETCH_DEFAULT {
                return Err(Error::of("ValueError", "Fetch mode must be a bitmask of PDO::FETCH_* constants"));
            }
            lock(conn).attrs.default_fetch = mode;
            Ok(true)
        }
        ATTR_STRINGIFY_FETCHES => {
            let on = bool_param(&value)?;
            let mut c = lock(conn);
            c.attrs.stringify = on;
            if let Driver::Mysql(db) = &mut c.driver {
                db.native_numbers = !on;
            }
            Ok(true)
        }
        ATTR_STATEMENT_CLASS => Err(Error::of("LararustUnsupported", "PDO::ATTR_STATEMENT_CLASS is not supported")),
        _ => {
            let outcome = driver_attribute(conn, attr, &value);
            match outcome {
                Ok(done) => Ok(done),
                Err(DbError::Php(e)) => Err(e),
                Err(e) => fail(conn, e).await.map(|_| false),
            }
        }
    }
}

fn driver_attribute(conn: &SharedConn, attr: i64, value: &Value) -> std::result::Result<bool, DbError> {
    let php = DbError::Php;
    let mut c = lock(conn);
    c.clear_error();
    let c = &mut *c;
    let attrs = &mut c.attrs;
    match &mut c.driver {
        Driver::Sqlite(db) => match attr {
            ATTR_TIMEOUT => {
                db.set_timeout(long_param(value).map_err(php)?);
                Ok(true)
            }
            SQLITE_ATTR_EXTENDED_RESULT_CODES => {
                db.extended = bool_param(value).map_err(php)?;
                Ok(true)
            }
            _ => Ok(false),
        },
        Driver::Mysql(db) => match attr {
            ATTR_AUTOCOMMIT => {
                let on = bool_param(value).map_err(php)?;
                if on != attrs.autocommit {
                    attrs.autocommit = on;
                    db.exec(if on { "SET autocommit=1" } else { "SET autocommit=0" })?;
                }
                Ok(true)
            }
            ATTR_DEFAULT_STR_PARAM => {
                attrs.national = long_param(value).map_err(php)? == PARAM_STR_NATL;
                Ok(true)
            }
            MYSQL_ATTR_USE_BUFFERED_QUERY => {
                bool_param(value).map_err(php)?;
                Ok(true)
            }
            MYSQL_ATTR_DIRECT_QUERY | ATTR_EMULATE_PREPARES => {
                attrs.emulate = bool_param(value).map_err(php)?;
                Ok(true)
            }
            ATTR_FETCH_TABLE_NAMES => {
                attrs.fetch_table_names = bool_param(value).map_err(php)?;
                Ok(true)
            }
            _ => Ok(false),
        },
    }
}

pub async fn set_attribute(ctx: php_rt::Ctx, args: Vec<Value>) -> Result<Value> {
    let conn = this_conn(&ctx)?;
    let attr = arg(&args, 0).to_int();
    Ok(Value::Bool(set_attribute_inner(&conn, attr, arg(&args, 1)).await?))
}

pub async fn get_attribute(ctx: php_rt::Ctx, args: Vec<Value>) -> Result<Value> {
    let conn = this_conn(&ctx)?;
    let attr = arg(&args, 0).to_int();
    let result = {
        let mut c = lock(&conn);
        c.clear_error();
        let a = &c.attrs;
        let generic = match attr {
            ATTR_PERSISTENT => Some(Value::Bool(false)),
            ATTR_CASE => Some(Value::Int(a.case)),
            ATTR_ORACLE_NULLS => Some(Value::Int(a.oracle_nulls)),
            ATTR_ERRMODE => Some(Value::Int(a.errmode)),
            ATTR_DRIVER_NAME => Some(Value::from(c.driver_name())),
            ATTR_STATEMENT_CLASS => Some(Value::from(vec![Value::from("PDOStatement")])),
            ATTR_DEFAULT_FETCH_MODE => Some(Value::Int(a.default_fetch)),
            ATTR_STRINGIFY_FETCHES => Some(Value::Bool(a.stringify)),
            _ => None,
        };
        match generic {
            Some(v) => Ok(v),
            None => {
                let (emulate, autocommit, national, table_names) = (a.emulate, a.autocommit, a.national, a.fetch_table_names);
                match &mut c.driver {
                    Driver::Sqlite(_) => match attr {
                        ATTR_CLIENT_VERSION | ATTR_SERVER_VERSION => Ok(Value::Str(crate::sqlite::Db::version())),
                        _ => Err(DbError::implementation("IM001", "driver does not support that attribute")),
                    },
                    Driver::Mysql(db) => match attr {
                        ATTR_CLIENT_VERSION => Ok(Value::Str(crate::mysql::native_client_version())),
                        ATTR_SERVER_VERSION => Ok(Value::Str(db.server_version())),
                        ATTR_CONNECTION_STATUS => Ok(Value::Str(db.connection_status())),
                        ATTR_SERVER_INFO => db.server_info().map(Value::Str),
                        ATTR_AUTOCOMMIT => Ok(Value::Bool(autocommit)),
                        ATTR_DEFAULT_STR_PARAM => Ok(Value::Int(if national { PARAM_STR_NATL } else { PARAM_STR_CHAR })),
                        MYSQL_ATTR_USE_BUFFERED_QUERY => Ok(Value::Bool(true)),
                        ATTR_EMULATE_PREPARES | MYSQL_ATTR_DIRECT_QUERY => Ok(Value::Bool(emulate)),
                        MYSQL_ATTR_LOCAL_INFILE => Ok(Value::Bool(false)),
                        MYSQL_ATTR_LOCAL_INFILE_DIRECTORY => Ok(Value::Null),
                        ATTR_FETCH_TABLE_NAMES => Ok(Value::Bool(table_names)),
                        _ => Err(DbError::implementation("IM001", "driver does not support that attribute")),
                    },
                }
            }
        }
    };
    match result {
        Ok(v) => Ok(v),
        Err(e) => fail(&conn, e).await,
    }
}
