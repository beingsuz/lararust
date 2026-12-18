use php_rt::Value;

use crate::consts::*;
use crate::error::DbError;

pub struct Attrs {
    pub errmode: i64,
    pub case: i64,
    pub oracle_nulls: i64,
    pub stringify: bool,
    pub default_fetch: i64,
    pub emulate: bool,
    pub autocommit: bool,
    pub fetch_table_names: bool,
    pub national: bool,
}

impl Default for Attrs {
    fn default() -> Self {
        Self {
            errmode: ERRMODE_EXCEPTION,
            case: CASE_NATURAL,
            oracle_nulls: NULL_NATURAL,
            stringify: false,
            default_fetch: FETCH_BOTH,
            emulate: true,
            autocommit: true,
            fetch_table_names: false,
            national: false,
        }
    }
}

pub enum Driver {
    Sqlite(crate::sqlite::Db),
    Mysql(crate::mysql::Db),
}

pub struct Conn {
    pub driver: Driver,
    pub attrs: Attrs,
    pub error_code: String,
    pub einfo: Option<(i64, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParamKey {
    Pos(usize),
    Name(String),
}

#[derive(Clone, Debug)]
pub struct Bound {
    pub key: ParamKey,
    pub position: Option<usize>,
    pub value: Value,
    pub kind: i64,
}

impl Bound {
    pub fn base_kind(&self) -> i64 {
        self.kind & !PARAM_FLAGS
    }
}

#[derive(Clone, Debug, Default)]
pub struct Column {
    pub name: String,
    pub decl_type: Option<String>,
    pub mysql: Option<crate::mysql::wire::ColumnDef>,
}

#[derive(Clone, Debug, Default)]
pub struct ResultSet {
    pub columns: Vec<Column>,
    pub rows: Vec<Vec<Value>>,
    pub sqlite_types: Vec<Vec<i32>>,
}

pub struct Outcome {
    pub result: Option<ResultSet>,
    pub row_count: Option<i64>,
}

impl Conn {
    pub fn driver_name(&self) -> &'static str {
        match self.driver {
            Driver::Sqlite(_) => "sqlite",
            Driver::Mysql(_) => "mysql",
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
            self.einfo = Some(native);
        }
    }

    pub fn is_sqlite(&self) -> bool {
        matches!(self.driver, Driver::Sqlite(_))
    }

    pub fn in_transaction(&mut self) -> bool {
        match &mut self.driver {
            Driver::Sqlite(db) => db.in_transaction(),
            Driver::Mysql(db) => db.in_transaction(),
        }
    }

    pub fn exec(&mut self, sql: &str) -> Result<i64, DbError> {
        match &mut self.driver {
            Driver::Sqlite(db) => db.exec(sql),
            Driver::Mysql(db) => db.exec(sql),
        }
    }

    pub fn last_insert_id(&mut self) -> String {
        match &mut self.driver {
            Driver::Sqlite(db) => db.last_insert_id(),
            Driver::Mysql(db) => db.last_insert_id(),
        }
    }

    pub fn quote(&self, text: &str, kind: i64) -> String {
        match &self.driver {
            Driver::Sqlite(_) => crate::sqlite::quote(text),
            Driver::Mysql(db) => db.quote(text, kind, self.attrs.national),
        }
    }

    pub fn begin(&mut self) -> Result<(), DbError> {
        match &mut self.driver {
            Driver::Sqlite(db) => db.run("BEGIN"),
            Driver::Mysql(db) => db.exec("START TRANSACTION").map(|_| ()),
        }
    }

    pub fn commit(&mut self) -> Result<(), DbError> {
        match &mut self.driver {
            Driver::Sqlite(db) => db.run("COMMIT"),
            Driver::Mysql(db) => db.exec("COMMIT").map(|_| ()),
        }
    }

    pub fn rollback(&mut self) -> Result<(), DbError> {
        match &mut self.driver {
            Driver::Sqlite(db) => db.run("ROLLBACK"),
            Driver::Mysql(db) => db.exec("ROLLBACK").map(|_| ()),
        }
    }
}
