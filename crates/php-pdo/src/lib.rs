mod conn;
mod consts;
mod error;
mod mysql;
mod parser;
mod pdo;
mod registry;
mod sqlite;
mod sqlstate;
mod statement;

use std::sync::Once;

use php_rt::class::{ClassDef, MethodInfo, Visibility, register_class};
use php_rt::{BoxFuture, Result, Value};

macro_rules! method {
    ($class:literal, $f:path) => {
        Some(MethodInfo { func: |ctx, args| Box::pin($f(ctx, args)), is_static: false, visibility: Visibility::Public, class: $class })
    };
    (static $class:literal, $f:path) => {
        Some(MethodInfo { func: |ctx, args| Box::pin($f(ctx, args)), is_static: true, visibility: Visibility::Public, class: $class })
    };
}

fn pdo_methods(name: &str) -> Option<MethodInfo> {
    match name {
        "__construct" => method!("PDO", pdo::construct),
        "connect" => method!(static "PDO", connect),
        "prepare" => method!("PDO", pdo::prepare),
        "query" => method!("PDO", pdo::query),
        "exec" => method!("PDO", pdo::exec),
        "lastinsertid" => method!("PDO", pdo::last_insert_id),
        "begintransaction" => method!("PDO", pdo::begin_transaction),
        "commit" => method!("PDO", pdo::commit),
        "rollback" => method!("PDO", pdo::roll_back),
        "intransaction" => method!("PDO", pdo::in_transaction),
        "getattribute" => method!("PDO", pdo::get_attribute),
        "setattribute" => method!("PDO", pdo::set_attribute),
        "quote" => method!("PDO", pdo::quote),
        "errorcode" => method!("PDO", pdo::error_code),
        "errorinfo" => method!("PDO", pdo::error_info),
        "getavailabledrivers" => method!(static "PDO", pdo::get_available_drivers),
        _ => None,
    }
}

fn statement_methods(name: &str) -> Option<MethodInfo> {
    match name {
        "execute" => method!("PDOStatement", statement::execute),
        "bindvalue" => method!("PDOStatement", statement::bind_value),
        "bindparam" => method!("PDOStatement", statement::bind_param),
        "fetch" => method!("PDOStatement", statement::fetch),
        "fetchall" => method!("PDOStatement", statement::fetch_all),
        "fetchcolumn" => method!("PDOStatement", statement::fetch_column),
        "fetchobject" => method!("PDOStatement", statement::fetch_object),
        "setfetchmode" => method!("PDOStatement", statement::set_fetch_mode),
        "rowcount" => method!("PDOStatement", statement::row_count),
        "columncount" => method!("PDOStatement", statement::column_count_method),
        "closecursor" => method!("PDOStatement", statement::close_cursor),
        "errorcode" => method!("PDOStatement", statement::error_code),
        "errorinfo" => method!("PDOStatement", statement::error_info),
        "getcolumnmeta" => method!("PDOStatement", statement::get_column_meta),
        "getiterator" => method!("PDOStatement", statement::get_iterator),
        "nextrowset" | "bindcolumn" | "getattribute" | "setattribute" => method!("PDOStatement", statement::unsupported_false),
        "debugdumpparams" => method!("PDOStatement", statement::noop),
        _ => None,
    }
}

fn iterator_methods(name: &str) -> Option<MethodInfo> {
    match name {
        "rewind" => method!("InternalIterator", statement::noop),
        "valid" => method!("InternalIterator", statement::iterator_valid),
        "current" => method!("InternalIterator", statement::iterator_current),
        "key" => method!("InternalIterator", statement::iterator_key),
        "next" => method!("InternalIterator", statement::iterator_next),
        _ => None,
    }
}

fn pdo_constants(name: String) -> BoxFuture<'static, Result<Option<Value>>> {
    Box::pin(async move { Ok(consts::lookup(&name)) })
}

fn init_exception(this: Value) -> BoxFuture<'static, Result<()>> {
    Box::pin(async move {
        php_rt::class::put(&this, "errorInfo", Value::Null);
        Ok(())
    })
}

static PDO: ClassDef = ClassDef { methods: pdo_methods, constants: pdo_constants, ..ClassDef::new("PDO") };

fn sqlite_constants(name: String) -> BoxFuture<'static, Result<Option<Value>>> {
    Box::pin(async move { Ok(consts::lookup(&format!("SQLITE_{name}")).or_else(|| consts::lookup(&name))) })
}

fn mysql_constants(name: String) -> BoxFuture<'static, Result<Option<Value>>> {
    Box::pin(async move { Ok(consts::lookup(&format!("MYSQL_{name}")).or_else(|| consts::lookup(&name))) })
}

static PDO_SQLITE: ClassDef = ClassDef { parent: Some("PDO"), constants: sqlite_constants, ..ClassDef::new("Pdo\\Sqlite") };

static PDO_MYSQL: ClassDef = ClassDef { parent: Some("PDO"), constants: mysql_constants, ..ClassDef::new("Pdo\\Mysql") };

async fn connect(_: php_rt::Ctx, args: Vec<Value>) -> Result<Value> {
    let dsn = php_rt::arg(&args, 0).to_php_string();
    let class = match dsn.split_once(':').map(|(driver, _)| driver.to_ascii_lowercase()) {
        Some(driver) if driver == "sqlite" => "Pdo\\Sqlite",
        Some(driver) if driver == "mysql" => "Pdo\\Mysql",
        _ => "PDO",
    };
    php_rt::class::instantiate(class, args).await
}

static PDO_STATEMENT: ClassDef =
    ClassDef { interfaces: &["IteratorAggregate"], methods: statement_methods, ..ClassDef::new("PDOStatement") };

static PDO_EXCEPTION: ClassDef =
    ClassDef { parent: Some("RuntimeException"), init_props: Some(init_exception), ..ClassDef::new("PDOException") };

static INTERNAL_ITERATOR: ClassDef =
    ClassDef { interfaces: &["Iterator"], methods: iterator_methods, ..ClassDef::new("InternalIterator") };

static ONCE: Once = Once::new();

pub fn register() {
    ONCE.call_once(|| {
        for def in [&PDO, &PDO_SQLITE, &PDO_MYSQL, &PDO_STATEMENT, &PDO_EXCEPTION, &INTERNAL_ITERATOR] {
            register_class(def);
        }
    });
}
