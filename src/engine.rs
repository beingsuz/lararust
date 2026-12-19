use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Mutex, OnceLock};

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

const HELPER: &str = include_str!("engine_helper.php");

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerDatabase {
    pub connection: String,
    pub host: String,
    pub port: String,
    pub database: String,
    pub username: String,
    pub password: String,
}

static SELECTED: OnceLock<Option<ServerDatabase>> = OnceLock::new();
static HELPER_PROCESS: Mutex<Option<Helper>> = Mutex::new(None);

struct Helper {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn select(app: &Path) -> Option<&'static ServerDatabase> {
    SELECTED.get_or_init(|| ServerDatabase::of(app)).as_ref()
}

pub fn selected() -> Option<&'static ServerDatabase> {
    SELECTED.get().and_then(Option::as_ref)
}

impl ServerDatabase {
    pub fn of(app: &Path) -> Option<Self> {
        let env = std::fs::read_to_string(app.join(".env")).ok()?;
        let value = |key: &str| crate::php_time::env_value(&env, key).unwrap_or_default();
        let connection = value("DB_CONNECTION");
        if !matches!(connection.as_str(), "mysql" | "mariadb" | "pgsql") {
            return None;
        }
        let default_port = if connection == "pgsql" { "5432" } else { "3306" };
        Some(ServerDatabase {
            host: Some(value("DB_HOST")).filter(|h| !h.is_empty()).unwrap_or_else(|| "127.0.0.1".into()),
            port: Some(value("DB_PORT")).filter(|p| !p.is_empty()).unwrap_or_else(|| default_port.into()),
            database: Some(value("DB_DATABASE")).filter(|d| !d.is_empty()).unwrap_or_else(|| "laravel".into()),
            username: value("DB_USERNAME"),
            password: value("DB_PASSWORD"),
            connection,
        })
    }

    pub fn scratch(&self, file: &Path) -> String {
        let stem = file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let stem = stem.trim_end_matches(|c: char| c.is_ascii_digit() || c == '-' || c == '_');
        let name = format!("{}_{}", self.database, crate::php_time::slug(stem));
        name.chars().take(63).collect()
    }

    pub fn php_env(&self, database: &str) -> Vec<(&'static str, String)> {
        vec![
            ("DB_CONNECTION", self.connection.clone()),
            ("DB_HOST", self.host.clone()),
            ("DB_PORT", self.port.clone()),
            ("DB_DATABASE", database.to_owned()),
            ("DB_USERNAME", self.username.clone()),
            ("DB_PASSWORD", self.password.clone()),
        ]
    }

    pub fn url(&self, database: &str) -> String {
        let scheme = match self.connection.as_str() {
            "pgsql" => "postgres",
            "mariadb" => "mariadb",
            _ => "mysql",
        };
        let encode = |s: &str| form_urlencoded::byte_serialize(s.as_bytes()).collect::<String>().replace('+', "%20");
        let credentials = match (self.username.is_empty(), self.password.is_empty()) {
            (true, _) => String::new(),
            (false, true) => format!("{}@", encode(&self.username)),
            (false, false) => format!("{}:{}@", encode(&self.username), encode(&self.password)),
        };
        format!("{scheme}://{credentials}{}:{}/{database}", self.host, self.port)
    }

    pub fn create(&self, database: &str) -> Result<()> {
        self.call(json!({ "op": "create", "database": database })).map(drop)
    }

    pub fn copy(&self, from: &str, to: &str) -> Result<()> {
        self.call(json!({ "op": "copy", "from": from, "to": to })).map(drop)
    }

    pub fn exec(&self, database: &str, sql: &str) -> Result<()> {
        self.call(json!({ "op": "exec", "database": database, "sql": sql })).map(drop)
    }

    pub fn exists(&self, database: &str) -> Result<bool> {
        Ok(self.call(json!({ "op": "exists", "database": database }))? == Value::Bool(true))
    }

    pub fn snapshot(&self, database: &str, ignored: &[&str]) -> Result<Value> {
        self.call(json!({ "op": "snapshot", "database": database, "ignored": ignored }))
    }

    pub fn first_value(&self, database: &str, table: &str, column: &str) -> Result<Value> {
        self.call(json!({ "op": "first", "database": database, "table": table, "column": column }))
    }

    fn call(&self, request: Value) -> Result<Value> {
        let mut guard = HELPER_PROCESS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard.is_none() {
            *guard = Some(self.spawn()?);
        }
        let helper = guard.as_mut().context("database helper")?;
        let sent = writeln!(helper.input, "{request}").and_then(|()| helper.input.flush());
        let mut line = String::new();
        let read = sent.is_ok() && helper.output.read_line(&mut line).is_ok_and(|n| n > 0);
        if !read {
            guard.take();
            bail!("the database helper stopped while running {request}");
        }
        let mut response: Value = serde_json::from_str(&line).with_context(|| format!("database helper answered {line}"))?;
        if let Some(error) = response.get("error").and_then(Value::as_str) {
            bail!("{}: {error}", request["op"]);
        }
        Ok(response["result"].take())
    }

    fn spawn(&self) -> Result<Helper> {
        let script = std::env::temp_dir().join(format!("lararust-engine-{}.php", std::process::id()));
        std::fs::write(&script, HELPER)?;
        let mut child = Command::new(crate::php::php_binary())
            .arg(&script)
            .envs(self.php_env(""))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .context("starting the database helper")?;
        let input = child.stdin.take().context("helper stdin")?;
        let output = BufReader::new(child.stdout.take().context("helper stdout")?);
        Ok(Helper { child, input, output })
    }
}
