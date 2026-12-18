pub mod wire;

use std::time::Duration;

use php_rt::Value;

use crate::conn::{Bound, Column, Outcome, ResultSet};
use crate::consts::*;
use crate::error::DbError;
use wire::*;

pub struct Db {
    wire: Wire,
    pub native_numbers: bool,
}

pub struct Native {
    pub prepared: Prepared,
    pub names: Option<Vec<String>>,
}

pub struct Dsn {
    pub host: String,
    pub port: u16,
    pub socket: Option<String>,
    pub database: String,
    pub charset: Option<String>,
    pub user: Option<String>,
    pub password: Option<String>,
}

pub fn parse_dsn(rest: &str) -> Dsn {
    let mut host = "localhost".to_owned();
    let mut port = 3306u16;
    let mut socket = "/tmp/mysql.sock".to_owned();
    let mut database = String::new();
    let mut charset = None;
    let mut user = None;
    let mut password = None;
    for part in rest.split(';') {
        let Some((key, value)) = part.split_once('=') else { continue };
        let value = value.to_owned();
        match key.trim_start() {
            "host" => host = value,
            "port" => port = value.trim().parse().unwrap_or(0),
            "unix_socket" => socket = value,
            "dbname" => database = value,
            "charset" => charset = Some(value),
            "user" => user = Some(value),
            "password" => password = Some(value),
            _ => {}
        }
    }
    let socket = (host == "localhost").then_some(socket);
    Dsn { host, port, socket, database, charset, user, password }
}

fn collation_for(charset: &str) -> Option<u8> {
    Some(match charset.to_ascii_lowercase().as_str() {
        "utf8mb4" => 45,
        "utf8" | "utf8mb3" => 33,
        "latin1" => 8,
        "binary" => 63,
        "ascii" => 11,
        "ucs2" => 35,
        "utf16" => 54,
        "utf32" => 60,
        "cp1250" => 26,
        "gbk" => 28,
        "big5" => 1,
        "sjis" => 13,
        _ => return None,
    })
}

pub struct Options {
    pub found_rows: bool,
    pub init_command: Option<String>,
    pub timeout: i64,
    pub native_numbers: bool,
}

fn wire_error(error: WireError) -> DbError {
    match error {
        WireError::Server(e) => DbError::driver(&e.state, i64::from(e.code), e.message),
        WireError::Client(code, message) => DbError::driver("HY000", i64::from(code), message),
        WireError::Io(e) => DbError::driver("HY000", 2006, format!("MySQL server has gone away ({e})")),
    }
}

fn connect_failure(error: WireError) -> DbError {
    let (code, message) = match error {
        WireError::Server(e) => (i64::from(e.code), e.message),
        WireError::Client(code, message) => (i64::from(code), message),
        WireError::Io(e) => (2002, e.to_string()),
    };
    DbError::Connect { state: "HY000".into(), code, message }
}

impl Db {
    pub fn connect(dsn: &Dsn, user: &str, password: &str, options: &Options) -> Result<Db, DbError> {
        let collation = dsn.charset.as_deref().map_or(Some(45), collation_for);
        let target = Target {
            host: &dsn.host,
            port: dsn.port,
            socket: dsn.socket.as_deref(),
            user,
            password,
            database: &dsn.database,
            collation: collation.unwrap_or(45),
            found_rows: options.found_rows,
            timeout: (options.timeout > 0).then(|| Duration::from_secs(options.timeout as u64)),
        };
        let wire = Wire::connect(&target).map_err(connect_failure)?;
        let mut db = Db { wire, native_numbers: options.native_numbers };
        if let (Some(charset), None) = (&dsn.charset, collation) {
            db.wire.query(format!("SET NAMES {charset}").as_bytes()).map_err(connect_failure)?;
        }
        if let Some(command) = &options.init_command {
            db.wire.query(command.as_bytes()).map_err(connect_failure)?;
            db.wire.drain().map_err(connect_failure)?;
        }
        Ok(db)
    }

    pub fn server_version(&self) -> String {
        self.wire.server_version.clone()
    }

    pub fn connection_status(&self) -> String {
        self.wire.via.clone()
    }

    pub fn server_info(&mut self) -> Result<String, DbError> {
        self.wire.statistics().map_err(wire_error)
    }

    pub fn exec(&mut self, sql: &str) -> Result<i64, DbError> {
        let response = self.wire.query(sql.as_bytes()).map_err(wire_error)?;
        let affected = match response {
            Response::Ok(ok) => ok.affected_rows as i64,
            Response::Rows(_) => {
                self.wire.poisoned = true;
                return Ok(0);
            }
        };
        self.wire.drain().map_err(wire_error)?;
        Ok(affected)
    }

    pub fn query(&mut self, sql: &str, fetch_table_names: bool) -> Result<Outcome, DbError> {
        let response = self.wire.query(sql.as_bytes()).map_err(wire_error)?;
        let outcome = match response {
            Response::Ok(ok) => Outcome { result: None, row_count: Some(ok.affected_rows as i64) },
            Response::Rows(result) => {
                let native = self.native_numbers;
                let rows: Vec<Vec<Value>> = result
                    .rows
                    .into_iter()
                    .map(|row| row.into_iter().zip(&result.columns).map(|(cell, col)| text_value(col, cell, native)).collect())
                    .collect();
                let count = rows.len() as i64;
                let columns = columns(&result.columns, fetch_table_names);
                Outcome { result: Some(ResultSet { columns, rows, sqlite_types: Vec::new() }), row_count: Some(count) }
            }
        };
        let _ = self.wire.drain();
        Ok(outcome)
    }

    pub fn prepare(&mut self, sql: &str) -> Result<Prepared, DbError> {
        self.wire.prepare(sql.as_bytes()).map_err(wire_error)
    }

    pub fn is_unsupported(error: &DbError) -> bool {
        matches!(error, DbError::Driver { native: Some((1295, _)), .. })
    }

    pub fn close(&mut self, id: u32) {
        let _ = self.wire.close_statement(id);
    }

    pub fn execute(&mut self, native: &Native, params: &[BinParam], fetch_table_names: bool) -> Result<Outcome, DbError> {
        let (cols, rows) = self.wire.execute(&native.prepared, params).map_err(wire_error)?;
        let _ = self.wire.drain();
        Ok(match cols {
            None => Outcome { result: None, row_count: Some(self.wire.affected_rows as i64) },
            Some(cols) => {
                let rows: Vec<Vec<Value>> =
                    rows.into_iter().map(|row| row.into_iter().zip(&cols).map(|(v, c)| binary_value(c, v)).collect()).collect();
                let count = rows.len() as i64;
                Outcome { result: Some(ResultSet { columns: columns(&cols, fetch_table_names), rows, sqlite_types: Vec::new() }), row_count: Some(count) }
            }
        })
    }

    pub fn in_transaction(&self) -> bool {
        self.wire.status & SERVER_STATUS_IN_TRANS != 0
    }

    pub fn last_insert_id(&self) -> String {
        self.wire.last_insert_id.to_string()
    }

    pub fn quote(&self, text: &str, kind: i64, national: bool) -> String {
        let no_backslash = self.wire.status & SERVER_STATUS_NO_BACKSLASH_ESCAPES != 0;
        let mut out = String::with_capacity(text.len() + 3);
        if kind & PARAM_LOB == PARAM_LOB {
            out.push_str("_binary'");
        } else if (national || kind & PARAM_STR_NATL != 0) && kind & PARAM_STR_CHAR == 0 {
            out.push_str("N'");
        } else {
            out.push('\'');
        }
        for c in text.chars() {
            if no_backslash {
                if c == '\'' {
                    out.push_str("''");
                } else {
                    out.push(c);
                }
                continue;
            }
            match c {
                '\0' => out.push_str("\\0"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\\' => out.push_str("\\\\"),
                '\'' => out.push_str("\\'"),
                '"' => out.push_str("\\\""),
                '\x1a' => out.push_str("\\Z"),
                other => out.push(other),
            }
        }
        out.push('\'');
        out
    }
}

impl Drop for Db {
    fn drop(&mut self) {
        self.wire.quit();
    }
}

fn columns(defs: &[ColumnDef], fetch_table_names: bool) -> Vec<Column> {
    defs.iter()
        .map(|d| Column {
            name: if fetch_table_names { format!("{}.{}", d.table, d.name) } else { d.name.clone() },
            decl_type: None,
            mysql: Some(d.clone()),
        })
        .collect()
}

fn is_integer(kind: u8) -> bool {
    matches!(kind, TYPE_TINY | TYPE_SHORT | TYPE_INT24 | TYPE_LONG | TYPE_LONGLONG | TYPE_YEAR)
}

fn bit_value(bytes: &[u8], native: bool) -> Value {
    let v = bytes.iter().fold(0u64, |acc, b| (acc << 8) | u64::from(*b));
    if native {
        if v > i64::MAX as u64 { Value::Str(v.to_string()) } else { Value::Int(v as i64) }
    } else {
        Value::Str(v.to_string())
    }
}

fn lossy(bytes: Vec<u8>) -> Value {
    match String::from_utf8(bytes) {
        Ok(s) => Value::Str(s),
        Err(e) => Value::Str(String::from_utf8_lossy(e.as_bytes()).into_owned()),
    }
}

fn atoll(text: &str) -> i64 {
    let t = text.trim_start();
    let (neg, digits) = match t.as_bytes().first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t),
    };
    let mut v: i64 = 0;
    for b in digits.bytes().take_while(u8::is_ascii_digit) {
        v = v.wrapping_mul(10).wrapping_add(i64::from(b - b'0'));
    }
    if neg { v.wrapping_neg() } else { v }
}

fn text_value(col: &ColumnDef, cell: Cell, native: bool) -> Value {
    let Cell::Bytes(bytes) = cell else { return Value::Null };
    if col.kind == TYPE_BIT {
        return bit_value(&bytes, native);
    }
    if native && is_integer(col.kind) && col.flags & ZEROFILL_FLAG == 0 {
        let text = String::from_utf8_lossy(&bytes);
        if col.kind == TYPE_LONGLONG {
            let t = text.trim();
            let unsigned = col.flags & UNSIGNED_FLAG != 0;
            let v = match t.strip_prefix('-') {
                Some(rest) => rest.parse::<u64>().map(|n| n.wrapping_neg()).unwrap_or(0),
                None => t.trim_start_matches('+').parse::<u64>().unwrap_or(u64::MAX),
            };
            if unsigned && v > i64::MAX as u64 {
                return Value::Str(text.into_owned());
            }
            return Value::Int(v as i64);
        }
        return Value::Int(atoll(&text));
    }
    if native && matches!(col.kind, TYPE_FLOAT | TYPE_DOUBLE) {
        let text = String::from_utf8_lossy(&bytes);
        return Value::Float(text.trim().parse().unwrap_or(0.0));
    }
    lossy(bytes)
}

fn float_to_double(f: f32, decimals: u8) -> f64 {
    let text = if decimals >= 31 { format!("{:.5e}", f64::from(f)) } else { format!("{:.*}", usize::from(decimals), f64::from(f)) };
    text.parse().unwrap_or(f64::from(f))
}

fn fraction(decimals: u8, micros: u32) -> String {
    if decimals > 0 && decimals < 7 {
        let scaled = f64::from(micros) / 10f64.powi(6 - i32::from(decimals));
        format!(".{:0width$}", scaled as u32, width = usize::from(decimals))
    } else {
        String::new()
    }
}

fn binary_value(col: &ColumnDef, value: BinValue) -> Value {
    match value {
        BinValue::Null => Value::Null,
        BinValue::Int(i) if col.flags & ZEROFILL_FLAG != 0 => Value::Str(format!("{:0width$}", i as u64, width = col.length as usize)),
        BinValue::UInt(u) if col.flags & ZEROFILL_FLAG != 0 => Value::Str(format!("{:0width$}", u, width = col.length as usize)),
        BinValue::Int(i) => Value::Int(i),
        BinValue::UInt(u) => {
            if u > i64::MAX as u64 {
                Value::Str(u.to_string())
            } else {
                Value::Int(u as i64)
            }
        }
        BinValue::Float(f) => Value::Float(float_to_double(f, col.decimals)),
        BinValue::Double(d) => Value::Float(d),
        BinValue::Date(y, mo, d, h, mi, s, us) => {
            if matches!(col.kind, TYPE_DATE | TYPE_NEWDATE) {
                Value::Str(format!("{y:04}-{mo:02}-{d:02}"))
            } else {
                Value::Str(format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}{}", fraction(col.decimals, us)))
            }
        }
        BinValue::Time(neg, days, h, mi, s, us) => {
            let hours = u32::from(h) + days * 24;
            Value::Str(format!("{}{hours:02}:{mi:02}:{s:02}{}", if neg { "-" } else { "" }, fraction(col.decimals, us)))
        }
        BinValue::Bytes(bytes) if col.kind == TYPE_BIT => bit_value(&bytes, true),
        BinValue::Bytes(bytes) => lossy(bytes),
    }
}

pub fn bin_param(param: &Bound) -> Result<BinParam, DbError> {
    if param.base_kind() == PARAM_NULL {
        return Ok(BinParam::Null);
    }
    Ok(match &param.value {
        Value::Null => BinParam::Null,
        Value::Str(s) => BinParam::Bytes(s.clone().into_bytes()),
        Value::Int(i) => BinParam::Int(*i),
        Value::Bool(b) => BinParam::Tiny(*b),
        Value::Float(f) => BinParam::Double(*f),
        _ => return Err(DbError::bare("HY000")),
    })
}

pub fn native_client_version() -> String {
    "mysqlnd 8.4.28".to_owned()
}
