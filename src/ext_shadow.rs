use std::collections::{BTreeMap, BTreeSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde_json::{Map, Value, json};

use crate::db;
use crate::ext_gate::{self, Harness};

const RECORDER: &str = include_str!("../assets/shadow_recorder.php");
const NORMALIZE: &str = include_str!("../assets/ext_normalize.php");
const ORIGINAL: &str = "        return new $extension($config);\n";
const PATCHED: &str = "        return \\App\\Lararust\\ShadowRecorder::instantiate($extension, $config);\n";
const SENSITIVE_HEADER: &str = "(?i)authorization|cookie|api-key|token|secret|signature";
const VARIANT_SEED: i64 = 7;

fn helper_path(php_app: &Path) -> PathBuf {
    php_app.join("app/Helpers/ExtensionHelper.php")
}

fn shadow_dir(php_app: &Path) -> PathBuf {
    php_app.join("storage/app/lararust-shadow")
}

pub fn recordings_dir(php_app: &Path) -> PathBuf {
    shadow_dir(php_app).join("recordings")
}

fn load_settings(php_app: &Path) -> Result<Map<String, Value>> {
    let path = shadow_dir(php_app).join("settings.json");
    let mut settings = match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str::<Map<String, Value>>(&text).with_context(|| format!("reading {}", path.display()))?,
        Err(_) => Map::new(),
    };
    for (key, value) in [
        ("extensions", json!([])),
        ("max_record_bytes", json!(1_048_576)),
        ("max_body_bytes", json!(262_144)),
        ("max_total_bytes", json!(67_108_864)),
        ("max_files", json!(2000)),
    ] {
        settings.entry(key).or_insert(value);
    }
    Ok(settings)
}

fn save_settings(php_app: &Path, settings: &Map<String, Value>) -> Result<()> {
    let dir = shadow_dir(php_app);
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("settings.json"), serde_json::to_string_pretty(settings)?)?;
    Ok(())
}

fn set_watched(php_app: &Path, name: &str, watched: bool) -> Result<()> {
    let mut settings = load_settings(php_app)?;
    let mut names: Vec<String> = settings["extensions"].as_array().into_iter().flatten().filter_map(|n| n.as_str().map(str::to_owned)).collect();
    names.retain(|n| n != name);
    if watched {
        names.push(name.to_owned());
    }
    settings.insert("extensions".into(), json!(names));
    save_settings(php_app, &settings)
}

pub fn install(php_app: &Path, extensions: &[String]) -> Result<()> {
    let helper = helper_path(php_app);
    let source = std::fs::read_to_string(&helper).with_context(|| format!("reading {}", helper.display()))?;
    if !source.contains(PATCHED) {
        if source.matches(ORIGINAL).count() != 1 {
            bail!("{} no longer creates extensions with `return new $extension($config);`, so the recorder cannot hook in", helper.display());
        }
        std::fs::write(&helper, source.replacen(ORIGINAL, PATCHED, 1))?;
    }
    let dir = php_app.join("app/Lararust");
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("ShadowRecorder.php"), RECORDER)?;
    std::fs::write(dir.join("normalize.php"), NORMALIZE)?;
    save_settings(php_app, &load_settings(php_app)?)?;
    for name in extensions {
        set_watched(php_app, name, true)?;
    }
    Ok(())
}

pub fn uninstall(php_app: &Path) -> Result<()> {
    let helper = helper_path(php_app);
    let source = std::fs::read_to_string(&helper)?;
    if source.contains(PATCHED) {
        std::fs::write(&helper, source.replacen(PATCHED, ORIGINAL, 1))?;
    }
    let dir = php_app.join("app/Lararust");
    for file in ["ShadowRecorder.php", "normalize.php"] {
        let _ = std::fs::remove_file(dir.join(file));
    }
    let _ = std::fs::remove_dir(&dir);
    Ok(())
}

pub fn watch(php_app: &Path, name: &str) -> Result<()> {
    install(php_app, &[name.to_owned()])
}

pub fn unwatch(php_app: &Path, name: &str) -> Result<()> {
    if shadow_dir(php_app).join("settings.json").exists() {
        set_watched(php_app, name, false)?;
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Pass,
    Fail,
    Inconclusive,
}

pub struct Verdict {
    pub label: String,
    pub method: String,
    pub status: Status,
    pub details: Vec<String>,
    pub fingerprint: u64,
    pub tolerated: (usize, usize),
}

#[derive(Default)]
pub struct Report {
    pub extension: String,
    pub verdicts: Vec<Verdict>,
}

impl Report {
    pub fn count(&self, status: Status) -> usize {
        self.verdicts.iter().filter(|v| v.status == status).count()
    }

    pub fn distinct_passed(&self) -> usize {
        self.verdicts.iter().filter(|v| v.status == Status::Pass).map(|v| v.fingerprint).collect::<BTreeSet<_>>().len()
    }

    pub fn methods(&self) -> BTreeMap<String, [usize; 3]> {
        let mut out: BTreeMap<String, [usize; 3]> = BTreeMap::new();
        for verdict in &self.verdicts {
            let slot = match verdict.status {
                Status::Pass => 0,
                Status::Fail => 1,
                Status::Inconclusive => 2,
            };
            out.entry(verdict.method.clone()).or_default()[slot] += 1;
        }
        out
    }

    pub fn uncovered(&self) -> Vec<String> {
        self.methods().into_iter().filter(|(_, c)| c[0] == 0).map(|(m, _)| m).collect()
    }
}

fn load_recordings(dir: &Path, class: &str) -> Result<Vec<(String, Value)>> {
    let mut out = Vec::new();
    for entry in walkdir::WalkDir::new(dir).sort_by_file_name().into_iter().filter_map(Result::ok) {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let Ok(record) = serde_json::from_str::<Value>(&std::fs::read_to_string(path)?) else {
            continue;
        };
        if record["class"].as_str().map(|c| c.trim_start_matches('\\')) == Some(class.trim_start_matches('\\')) {
            let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            out.push((name, record));
        }
    }
    Ok(out)
}

fn sql_value(value: &Value) -> rusqlite::types::Value {
    use rusqlite::types::Value as Sql;
    match value {
        Value::Null => Sql::Null,
        Value::Bool(b) => Sql::Integer(i64::from(*b)),
        Value::Number(n) => n.as_i64().map(Sql::Integer).unwrap_or_else(|| Sql::Real(n.as_f64().unwrap_or_default())),
        Value::String(s) => Sql::Text(s.clone()),
        other => Sql::Text(other.to_string()),
    }
}

fn table_columns(connection: &rusqlite::Connection, table: &str) -> Result<BTreeSet<String>> {
    let mut statement = connection.prepare(&format!("PRAGMA table_info(\"{table}\")"))?;
    let names = statement.query_map([], |row| row.get::<_, String>(1))?;
    Ok(names.filter_map(Result::ok).collect())
}

fn inserted_table(sql: &str) -> Option<String> {
    let pattern = regex::Regex::new(r#"(?i)^\s*insert\s+(?:or\s+\w+\s+)?into\s+[`"\[]?([A-Za-z0-9_]+)"#).ok()?;
    pattern.captures(sql).map(|c| c[1].to_owned())
}

fn load_rows(database: &Path, record: &Value, issues: &mut Vec<String>) -> Result<()> {
    let connection = rusqlite::Connection::open(database)?;
    connection.execute_batch("PRAGMA foreign_keys = OFF")?;
    for row in record["rows"].as_array().into_iter().flatten() {
        let table = row["table"].as_str().unwrap_or_default();
        let columns = table_columns(&connection, table)?;
        if columns.is_empty() {
            issues.push(format!("recorded row for unknown table {table}"));
            continue;
        }
        let values: Vec<(&String, &Value)> = row["row"].as_object().into_iter().flatten().filter(|(c, _)| columns.contains(*c)).collect();
        let names = values.iter().map(|(c, _)| format!("\"{c}\"")).collect::<Vec<_>>().join(", ");
        let marks = vec!["?"; values.len()].join(", ");
        let params: Vec<rusqlite::types::Value> = values.iter().map(|(_, v)| sql_value(v)).collect();
        connection
            .execute(&format!("INSERT OR REPLACE INTO \"{table}\" ({names}) VALUES ({marks})"), rusqlite::params_from_iter(params))
            .with_context(|| format!("loading a recorded {table} row"))?;
    }
    let mut sequenced = BTreeSet::new();
    for write in record["writes"].as_array().into_iter().flatten() {
        let (Some(table), Some(id)) = (write["sql"].as_str().and_then(inserted_table), write["insert_id"].as_i64()) else {
            continue;
        };
        if !sequenced.insert(table.clone()) {
            continue;
        }
        let highest: i64 = connection.query_row(&format!("SELECT COALESCE(MAX(rowid), 0) FROM \"{table}\""), [], |r| r.get(0)).unwrap_or(0);
        if highest >= id {
            issues.push(format!("{table} already holds ids up to {highest}, production inserted {id}"));
            continue;
        }
        let updated = connection.execute("UPDATE sqlite_sequence SET seq = ?1 WHERE name = ?2", rusqlite::params![id - 1, table])?;
        if updated == 0 {
            connection.execute("INSERT INTO sqlite_sequence (name, seq) VALUES (?1, ?2)", rusqlite::params![table, id - 1])?;
        }
    }
    Ok(())
}

fn production_changes(fixture: &Path, record: &Value, ignore: &[String], issues: &mut Vec<String>) -> Result<Value> {
    let before = db::snapshot(fixture)?;
    let database = fixture.with_file_name("production.sqlite");
    std::fs::copy(fixture, &database)?;
    {
        let connection = rusqlite::Connection::open(&database)?;
        connection.execute_batch("PRAGMA foreign_keys = OFF")?;
        for write in record["writes"].as_array().into_iter().flatten() {
            let sql = write["sql"].as_str().unwrap_or_default();
            let Some(bindings) = write["bindings"].as_array() else {
                issues.push(format!("named bindings are not replayable: {sql}"));
                continue;
            };
            let params: Vec<rusqlite::types::Value> = bindings.iter().map(sql_value).collect();
            if let Err(error) = connection.execute(sql, rusqlite::params_from_iter(params)) {
                issues.push(format!("recorded write could not be applied ({error}): {sql}"));
            }
        }
    }
    ext_gate::changes(&before, &database, ignore)
}

fn production_output(record: &Value, db_changes: Value) -> Value {
    let mut out = json!({"method": record["method"]});
    if let Some(outcome) = record["outcome"].as_object() {
        for (key, value) in outcome {
            out[key] = value.clone();
        }
    }
    out["requests"] = Value::Array(record["http"].as_array().into_iter().flatten().map(|h| h["request"].clone()).collect());
    out["db"] = db_changes;
    out
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                match std::str::from_utf8(&bytes[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                    Some(byte) => {
                        out.push(byte);
                        i += 2;
                    }
                    None => out.push(b'%'),
                }
            }
            byte => out.push(byte),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn pairs(query: &str) -> Value {
    Value::Array(
        query
            .split('&')
            .filter(|p| !p.is_empty())
            .map(|pair| {
                let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
                json!([percent_decode(key), expand(&percent_decode(value))])
            })
            .collect(),
    )
}

fn expand(text: &str) -> Value {
    let trimmed = text.trim_start();
    if (trimmed.starts_with('{') || trimmed.starts_with('['))
        && let Ok(parsed) = serde_json::from_str::<Value>(text)
    {
        return comparable(&parsed);
    }
    Value::String(text.to_owned())
}

fn comparable(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let sensitive = regex::Regex::new(SENSITIVE_HEADER).expect("header pattern");
            let form = map
                .get("headers")
                .and_then(|h| h.get("content-type"))
                .and_then(Value::as_str)
                .is_some_and(|c| c.contains("x-www-form-urlencoded"));
            let mut out = Map::new();
            for (key, item) in map {
                let converted = match (key.as_str(), item) {
                    ("headers", Value::Object(headers)) => Value::Object(
                        headers
                            .iter()
                            .map(|(name, v)| (name.clone(), if sensitive.is_match(name) { json!("[redacted]") } else { v.clone() }))
                            .collect(),
                    ),
                    ("headers", Value::Array(items)) if items.is_empty() => json!({}),
                    ("body", Value::String(body)) if form => json!({"__form": pairs(body)}),
                    ("url", Value::String(url)) => match url.split_once('?') {
                        Some((base, query)) => json!({"__url": base, "query": pairs(query)}),
                        None => json!({"__url": url}),
                    },
                    _ => comparable(item),
                };
                out.insert(key.clone(), converted);
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(comparable).collect()),
        Value::String(text) => expand(text),
        other => other.clone(),
    }
}

fn timestamp(text: &str) -> Option<String> {
    let pattern = regex::Regex::new(r"^\d{4}-\d{2}-\d{2}[ T]\d{2}:\d{2}:\d{2}").ok()?;
    pattern.find(text).map(|m| m.as_str().replace('T', " "))
}

fn within_call(production: &Value, replayed: &Value, record: &Value) -> bool {
    let (Some(seen), Some(frozen)) = (production.as_str().and_then(timestamp), replayed.as_str().and_then(timestamp)) else {
        return false;
    };
    [("now", "ended"), ("now_utc", "ended_utc")].iter().any(|(start, end)| {
        let (Some(start), Some(end)) = (record[*start].as_str(), record[*end].as_str()) else {
            return false;
        };
        frozen == start && seen.as_str() >= start && seen.as_str() <= end
    })
}

fn fingerprint(record: &Value) -> u64 {
    let responses: Vec<Value> = record["http"].as_array().into_iter().flatten().map(|h| json!([h["response"]["status"], h["response"]["body"]])).collect();
    let key = json!([record["method"], record["args"], record["config"], responses]).to_string();
    let mut hasher = DefaultHasher::new();
    key.hash(&mut hasher);
    hasher.finish()
}

fn replay_one(harness: &Harness, name: &str, record: &Value) -> Result<Verdict> {
    let method = record["method"].as_str().unwrap_or_default().to_owned();
    let mut verdict = Verdict { label: format!("{method} {name}"), method, status: Status::Inconclusive, details: Vec::new(), fingerprint: fingerprint(record), tolerated: (0, 0) };
    let mut issues: Vec<String> = record["issues"].as_array().into_iter().flatten().filter_map(|i| i.as_str().map(str::to_owned)).collect();
    if record.get("outcome").is_none() {
        issues.push("the recording holds no outcome".into());
    }
    if record["http"].as_array().into_iter().flatten().any(|h| h["response"].is_null()) {
        issues.push("a request got no response".into());
    }
    if !issues.is_empty() {
        verdict.details = issues;
        return Ok(verdict);
    }
    let fixture = harness.fixture(&[])?;
    load_rows(&fixture, record, &mut issues)?;
    let call = harness.call(
        &json!({
            "label": verdict.label,
            "method": record["method"],
            "config": record["config"],
            "args": record["args"],
            "now": record["now"],
            "auth": record["auth"],
            "http": record["http"].as_array().into_iter().flatten().map(|h| h["response"].clone()).collect::<Vec<_>>(),
        }),
        &Value::Null,
    );
    let php = harness.php(&fixture, &call, "shadow-call")?;
    let rust = harness.rust(&fixture, &call, "shadow-call")?;
    let mut translation = Vec::new();
    ext_gate::diff("", &php, &rust, &mut translation);
    if !translation.is_empty() {
        verdict.status = Status::Fail;
        verdict.details = translation;
        return Ok(verdict);
    }
    let production = production_output(record, production_changes(&fixture, record, &harness.ignore, &mut issues)?);
    let mut unexplained = Vec::new();
    ext_gate::differences("", &comparable(&production), &comparable(&php), &mut unexplained);
    if !unexplained.is_empty() {
        let mut variant_call = call.clone();
        variant_call["seed"] = json!(VARIANT_SEED);
        let variant = harness.php(&fixture, &variant_call, "shadow-variant")?;
        let mut volatile = Vec::new();
        ext_gate::differences("", &comparable(&php), &comparable(&variant), &mut volatile);
        let volatile: BTreeSet<String> = volatile.into_iter().map(|(path, _, _)| path).collect();
        let total = unexplained.len();
        unexplained.retain(|(path, _, _)| !volatile.contains(path));
        let random = total - unexplained.len();
        unexplained.retain(|(_, seen, replayed)| !within_call(seen, replayed, record));
        verdict.tolerated = (random, total - random - unexplained.len());
    }
    issues.extend(unexplained.into_iter().map(|(path, seen, replayed)| format!("{path}: production={seen} replay={replayed}")));
    if issues.is_empty() {
        verdict.status = Status::Pass;
    } else {
        verdict.details = issues;
    }
    Ok(verdict)
}

pub fn replay(php_app: &Path, crate_dir: &Path, recordings: &Path, runtime_crates: &Path) -> Result<Report> {
    let class = ext_gate::extension_class(crate_dir, None)?;
    let records = load_recordings(recordings, &class)?;
    if records.is_empty() {
        bail!("no recordings of {class} under {}", recordings.display());
    }
    let harness = Harness::new(php_app, crate_dir, &class, runtime_crates, &[], vec!["audits".into()])?;
    let mut report = Report { extension: class.rsplit('\\').next().unwrap_or_default().to_owned(), verdicts: Vec::new() };
    for (name, record) in &records {
        let verdict = match replay_one(&harness, name, record) {
            Ok(verdict) => verdict,
            Err(error) => Verdict {
                label: format!("{} {name}", record["method"].as_str().unwrap_or_default()),
                method: record["method"].as_str().unwrap_or_default().to_owned(),
                status: Status::Inconclusive,
                details: vec![format!("replay error: {error:#}")],
                fingerprint: fingerprint(record),
                tolerated: (0, 0),
            },
        };
        let tag = match verdict.status {
            Status::Pass => "PASS",
            Status::Fail => "FAIL",
            Status::Inconclusive => "SKIP",
        };
        match verdict.tolerated {
            (0, 0) => println!("{tag} {}", verdict.label),
            (random, clock) => println!("{tag} {} (production differs only in {random} random and {clock} clock values)", verdict.label),
        }
        for detail in verdict.details.iter().take(20) {
            println!("       {detail}");
        }
        report.verdicts.push(verdict);
    }
    println!(
        "\n{} recorded calls: {} match ({} distinct), {} differ, {} inconclusive",
        report.verdicts.len(),
        report.count(Status::Pass),
        report.distinct_passed(),
        report.count(Status::Fail),
        report.count(Status::Inconclusive)
    );
    for (method, [pass, fail, skip]) in report.methods() {
        println!("  {method}: {pass} match, {fail} differ, {skip} inconclusive");
    }
    Ok(report)
}

pub fn promote(php_app: &Path, rust_app: &Path, runtime_crates: &Path, report: &Report, after: usize) -> Result<bool> {
    let mut registry = crate::ext_install::load(rust_app)?;
    let Some(status) = registry.get_mut(&report.extension) else {
        bail!("{} is not in {}/.lararust/extensions.json", report.extension, rust_app.display());
    };
    let failed = report.count(Status::Fail);
    let distinct = report.distinct_passed();
    let uncovered = report.uncovered();
    let promoted = failed == 0 && distinct >= after && uncovered.is_empty();
    if promoted {
        status.runs = "native".into();
        status.gate = Some(format!("shadow: {distinct} distinct production calls match ({})", report.methods().keys().cloned().collect::<Vec<_>>().join(", ")));
    } else {
        if status.runs == "native" {
            status.runs = "php-shadow".into();
        }
        status.gate = Some(if failed > 0 {
            format!("shadow: {failed} of {} production calls differ; runs in PHP", report.verdicts.len())
        } else if !uncovered.is_empty() {
            format!("shadow: {distinct} of {after} distinct calls match; no passing call yet for {}", uncovered.join(", "))
        } else {
            format!("shadow: {distinct} of {after} distinct calls match; keeps recording in PHP")
        });
    }
    let line = status.gate.clone().unwrap_or_default();
    crate::ext_install::store(rust_app, &registry, runtime_crates)?;
    if promoted {
        unwatch(php_app, &report.extension)?;
    }
    println!("{} runs in {}: {line}", report.extension, if promoted { "native" } else { "php-shadow" });
    Ok(promoted)
}
