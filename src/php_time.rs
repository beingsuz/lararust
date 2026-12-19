use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};

const CRATE: &str = "laravel-rust-database";
const VENDORED: &str = "crates/laravel-rust-database";

const EDITS: &[(&str, &str, &str)] = &[
    (
        "src/db/temporal.rs",
        "use jiff::Timestamp;\n",
        "use jiff::Timestamp;\n\nstatic STORAGE_TIME_ZONE: std::sync::RwLock<Option<jiff::tz::TimeZone>> = std::sync::RwLock::new(None);\n\npub fn set_storage_time_zone(zone: jiff::tz::TimeZone) {\n    *STORAGE_TIME_ZONE.write().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(zone);\n}\n\npub fn storage_time_zone() -> jiff::tz::TimeZone {\n    STORAGE_TIME_ZONE.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone().unwrap_or(jiff::tz::TimeZone::UTC)\n}\n",
    ),
    (
        "src/db/temporal.rs",
        "        write_date(&mut text, value);\n        text\n",
        "        write_date(&mut text, value);\n        text.push_str(\" 00:00:00\");\n        text\n",
    ),
    (
        "src/db/temporal.rs",
        "        let value = Offset::UTC.to_datetime(super::truncate_timestamp(value, precision));\n",
        "        let value = super::storage_time_zone().to_datetime(super::truncate_timestamp(value, precision));\n",
    ),
    (
        "src/db/temporal.rs",
        "        text.push('T');\n        write_time(&mut text, value.time(), 9);\n        text.push_str(\"+00:00\");\n",
        "        text.push(' ');\n        write_time(&mut text, value.time(), 9);\n",
    ),
    (
        "src/db/temporal.rs",
        "                Ok(offset.unwrap_or(Offset::UTC).to_timestamp(datetime)?)",
        "                Ok(match offset {\n                    Some(offset) => offset.to_timestamp(datetime)?,\n                    None => super::storage_time_zone().to_timestamp(datetime)?,\n                })",
    ),
    (
        "src/db/temporal.rs",
        "            .filter(|_| parser.0.is_empty())\n            .ok_or_else(|| invalid(\"date\", text))",
        "            .filter(|_| parser.0.is_empty() || (parser.byte(b\" T\").is_some() && parser.time().is_some() && parser.offset().is_some()))\n            .ok_or_else(|| invalid(\"date\", text))",
    ),
    (
        "src/db.rs",
        "mod temporal;\n",
        "mod php_json;\nmod temporal;\npub use self::temporal::{set_storage_time_zone, storage_time_zone};\n",
    ),
    (
        "src/db/driver/mysql.rs",
        "use jiff::tz::Offset;\n",
        "",
    ),
    (
        "src/db/driver/mysql.rs",
        "            wrapper.execute_simple(\"SET time_zone = '+00:00'\").await?;\n",
        "            if let Some(zone) = std::env::var(\"DB_SESSION_TIME_ZONE\").ok().filter(|zone| !zone.is_empty()) {\n                wrapper.execute_simple(&format!(\"SET time_zone = '{}'\", zone.replace('\\'', \"\"))).await?;\n            }\n",
    ),
    (
        "src/db/driver/mysql.rs",
        "                let dt = Offset::UTC.to_datetime(truncated);\n",
        "                let dt = crate::db::storage_time_zone().to_datetime(truncated);\n",
    ),
    (
        "src/db/driver/mysql.rs",
        "        Ok(Offset::UTC.to_timestamp(dt)?)\n",
        "        Ok(crate::db::storage_time_zone().to_timestamp(dt)?)\n",
    ),
    (
        "src/db/driver/postgres.rs",
        "        Value::Timestamp(_) => Type::TIMESTAMPTZ,\n",
        "        Value::Timestamp(_) => Type::TIMESTAMP,\n",
    ),
    (
        "src/db/driver/postgres.rs",
        "                let micros = timestamp_to_pg_micros(*ts, self.time_precision)?;\n",
        "                let micros = if *ty == Type::TIMESTAMP {\n                    datetime_to_pg_micros(crate::db::storage_time_zone().to_datetime(*ts), self.time_precision)?\n                } else {\n                    timestamp_to_pg_micros(*ts, self.time_precision)?\n                };\n",
    ),
    (
        "src/db/driver/postgres.rs",
        "            return Err(type_mismatch(\"Timestamp\", ty));\n        }\n        let micros = read_i64(bytes)?;\n        pg_micros_to_timestamp(micros)\n",
        "            return Err(type_mismatch(\"Timestamp\", ty));\n        }\n        let micros = read_i64(bytes)?;\n        if *ty == Type::TIMESTAMP {\n            return Ok(crate::db::storage_time_zone().to_timestamp(pg_micros_to_datetime(micros)?)?);\n        }\n        pg_micros_to_timestamp(micros)\n",
    ),
    (
        "src/db/driver/mysql.rs",
        "            MyValue::Bytes(bytes) if matches!(col, ColumnType::MYSQL_TYPE_FLOAT | ColumnType::MYSQL_TYPE_DOUBLE) => {\n",
        "            MyValue::Int(n) => Ok(*n as f64),\n            MyValue::UInt(n) => Ok(*n as f64),\n            MyValue::Bytes(bytes) if matches!(col, ColumnType::MYSQL_TYPE_FLOAT | ColumnType::MYSQL_TYPE_DOUBLE | ColumnType::MYSQL_TYPE_DECIMAL | ColumnType::MYSQL_TYPE_NEWDECIMAL) => {\n",
    ),
    (
        "src/db/driver/postgres.rs",
        "            _ => Err(type_mismatch(\"f64\", ty)),\n",
        "            Type::NUMERIC => Ok(self.decode_decimal(index)?.to_string().parse()?),\n            Type::INT2 | Type::INT4 | Type::INT8 => Ok(self.decode_i64(index)? as f64),\n            _ => Err(type_mismatch(\"f64\", ty)),\n",
    ),
    (
        "src/db/value.rs",
        "            Self::Value(value) => value.to_string(),\n",
        "            Self::Value(value) => super::php_json::encode(value),\n",
    ),
];

const PHP_JSON: &str = include_str!("../crates/livewire-rt/src/php_json.rs");

pub fn apply(php_app: &Path, rust_app: &Path) -> Result<()> {
    precision_zero(rust_app)?;
    shared_env(php_app, rust_app)?;
    let manifest = rust_app.join("Cargo.toml");
    let patch = format!("{CRATE} = {{ path = \"{VENDORED}\" }}\n");
    let cargo = std::fs::read_to_string(&manifest)?;
    if cargo.contains(&patch) {
        std::fs::write(&manifest, cargo.replacen(&patch, "", 1))?;
    }
    let Some((source, version)) = registry_source(rust_app)? else {
        return Ok(());
    };
    let target = rust_app.join(VENDORED);
    if target.exists() {
        std::fs::remove_dir_all(&target)?;
    }
    copy(&source, &target)?;
    std::fs::write(target.join("src/db/php_json.rs"), PHP_JSON)?;
    for (file, from, to) in EDITS {
        let path = target.join(file);
        let code = std::fs::read_to_string(&path)?;
        if code.matches(from).count() != 1 {
            bail!("{} changed upstream; the PHP time format edit no longer applies", path.display());
        }
        std::fs::write(&path, code.replacen(from, to, 1))?;
    }
    let mut cargo = std::fs::read_to_string(&manifest)?;
    if !cargo.contains("laravel_database = ") {
        cargo = cargo.replacen("[dependencies]\n", &format!("[dependencies]\nlaravel_database = {{ package = \"{CRATE}\", version = \"{version}\" }}\n"), 1);
    }
    if !cargo.contains("[patch.crates-io]") {
        cargo.push_str("\n[patch.crates-io]\n");
    }
    cargo = cargo.replacen("[patch.crates-io]\n", &format!("[patch.crates-io]\n{patch}"), 1);
    std::fs::write(&manifest, cargo)?;
    Ok(())
}

pub(crate) fn env_value(env: &str, key: &str) -> Option<String> {
    env.lines()
        .find_map(|line| line.strip_prefix(&format!("{key}=")))
        .map(|value| value.trim().trim_matches('"').to_owned())
}

pub(crate) fn set_env(env: &mut String, key: &str, value: &str) {
    let line = format!("{key}={value}");
    match env.lines().position(|l| l.starts_with(&format!("{key}="))) {
        Some(i) => {
            let mut lines: Vec<String> = env.lines().map(str::to_owned).collect();
            lines[i] = line;
            *env = format!("{}\n", lines.join("\n"));
        }
        None => {
            if !env.is_empty() && !env.ends_with('\n') {
                env.push('\n');
            }
            env.push_str(&line);
            env.push('\n');
        }
    }
}

pub(crate) fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('_') && !out.is_empty() {
            out.push('_');
        }
    }
    out.trim_end_matches('_').to_owned()
}

fn driver_feature(rust_app: &Path, connection: &str) -> Result<()> {
    let manifest = rust_app.join("Cargo.toml");
    let Ok(text) = std::fs::read_to_string(&manifest) else { return Ok(()) };
    let feature = if connection == "pgsql" { "database-postgres" } else { "database-mysql" };
    let lines: Vec<String> = text
        .lines()
        .map(|line| match line.starts_with("laravel-rust = ") {
            true => ["database-sqlite", "database-postgres", "database-mysql"].iter().fold(line.to_owned(), |line, from| line.replace(from, feature)),
            false => line.to_owned(),
        })
        .collect();
    let updated = format!("{}\n", lines.join("\n"));
    if updated != text {
        std::fs::write(&manifest, updated)?;
    }
    Ok(())
}

fn shared_env(php_app: &Path, rust_app: &Path) -> Result<()> {
    let php = std::fs::read_to_string(php_app.join(".env")).unwrap_or_default();
    let php_store = env_value(&php, "CACHE_STORE").unwrap_or_else(|| "file".to_owned());
    let php_prefix = env_value(&php, "CACHE_PREFIX").unwrap_or_else(|| format!("{}_cache_", slug(&env_value(&php, "APP_NAME").unwrap_or_else(|| "laravel".to_owned()))));
    let php_table = env_value(&php, "DB_CACHE_TABLE").filter(|t| !t.is_empty()).unwrap_or_else(|| "cache".to_owned());
    for file in [".env", ".env.example"] {
        let path = rust_app.join(file);
        let Ok(mut env) = std::fs::read_to_string(&path) else { continue };
        let name = slug(&env_value(&env, "APP_NAME").unwrap_or_else(|| "laravel".to_owned()));
        if env_value(&env, "CACHE_PREFIX").is_none_or(|p| p.is_empty() || p == php_prefix) {
            set_env(&mut env, "CACHE_PREFIX", &format!("{name}_rs_cache_"));
        }
        set_env(&mut env, "PHP_CACHE_STORE", &php_store);
        set_env(&mut env, "PHP_CACHE_PREFIX", &php_prefix);
        set_env(&mut env, "PHP_CACHE_TABLE", &php_table);
        if let Some(server) = crate::engine::ServerDatabase::of(php_app).filter(|_| file == ".env") {
            set_env(&mut env, "DB_CONNECTION", &server.connection);
            set_env(&mut env, "DATABASE_URL", &server.url(&server.database));
            driver_feature(rust_app, &server.connection)?;
        }
        std::fs::write(&path, env)?;
    }
    Ok(())
}

fn precision_zero(rust_app: &Path) -> Result<()> {
    for file in [".env", ".env.example"] {
        let path = rust_app.join(file);
        let Ok(env) = std::fs::read_to_string(&path) else { continue };
        if env.lines().any(|line| line.starts_with("DB_TIME_PRECISION=")) {
            continue;
        }
        let separator = if env.ends_with('\n') || env.is_empty() { "" } else { "\n" };
        std::fs::write(&path, format!("{env}{separator}DB_TIME_PRECISION=0\n"))?;
    }
    Ok(())
}

fn registry_source(rust_app: &Path) -> Result<Option<(std::path::PathBuf, String)>> {
    let output = Command::new("cargo")
        .args(["metadata", "--format-version", "1"])
        .current_dir(rust_app)
        .output()
        .context("running cargo metadata")?;
    if !output.status.success() {
        bail!("cargo metadata failed:\n{}", String::from_utf8_lossy(&output.stderr));
    }
    let metadata: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    let package = metadata["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| p["name"] == CRATE)
        .with_context(|| format!("the app doesn't depend on {CRATE}"))?;
    if !package["source"].as_str().is_some_and(|s| s.starts_with("registry+")) {
        return Ok(None);
    }
    let manifest = package["manifest_path"].as_str().context("no manifest_path")?;
    let version = package["version"].as_str().context("no version")?.to_owned();
    Ok(Path::new(manifest).parent().map(|dir| (dir.to_path_buf(), version)))
}

fn copy(from: &Path, to: &Path) -> Result<()> {
    for entry in walkdir::WalkDir::new(from) {
        let entry = entry?;
        let target = to.join(entry.path().strip_prefix(from)?);
        if entry.file_type().is_dir() {
            std::fs::create_dir_all(&target)?;
        } else {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}
