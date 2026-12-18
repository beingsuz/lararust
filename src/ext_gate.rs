use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

use crate::{db, php};

const PHP_RUNNER: &str = include_str!("../assets/ext_runner.php");
const PHP_NORMALIZE: &str = include_str!("../assets/ext_normalize.php");
const RUST_RUNNER: &str = include_str!("../assets/ext_gate_main.rs");

pub struct Outcome {
    pub passed: usize,
    pub failed: usize,
}

fn marker_json(stdout: &[u8]) -> Result<Value> {
    let text = String::from_utf8_lossy(stdout);
    let payload = text
        .rsplit_once("__LARARUST__")
        .map(|(_, p)| p.trim())
        .with_context(|| format!("runner printed no result:\n{text}"))?;
    Ok(serde_json::from_str(payload)?)
}

fn seed(php_app: &Path, dir: &Path) -> Result<PathBuf> {
    let seed = dir.join("seed.sqlite");
    if !seed.exists() {
        println!("Migrating and seeding a fresh Paymenter database");
        php::fresh_database(php_app, &seed, true)?;
    }
    Ok(seed)
}

fn apply(base: &Path, target: &Path, fixtures: &[String]) -> Result<PathBuf> {
    std::fs::copy(base, target)?;
    let connection = rusqlite::Connection::open(target)?;
    for statement in fixtures {
        connection
            .execute_batch(statement)
            .with_context(|| format!("fixture failed: {statement}"))?;
    }
    Ok(target.to_path_buf())
}

fn models(php_app: &Path, dir: &Path, seed: &Path) -> Result<PathBuf> {
    let path = dir.join("models.json");
    if !path.exists() {
        let _ = seed;
        let probe = crate::probe::Probe::run(php_app, &dir.join("probe.sqlite"))?;
        std::fs::write(&path, serde_json::to_string(&probe.models)?)?;
    }
    Ok(path)
}

fn runner(crate_dir: &Path, dir: &Path, runtime_crates: &Path) -> Result<PathBuf> {
    let report: Value = serde_json::from_str(&std::fs::read_to_string(crate_dir.join("lararust-report.json"))?)?;
    let crate_name = report["crate_name"].as_str().unwrap_or_default().to_owned();
    let runner_dir = dir.join("runner");
    std::fs::create_dir_all(runner_dir.join("src"))?;
    let crates = std::path::absolute(runtime_crates)?;
    std::fs::write(
        runner_dir.join("Cargo.toml"),
        format!(
            "[package]\nname = \"gate-runner\"\nversion = \"0.1.0\"\nedition = \"2024\"\npublish = false\n\n[workspace]\n\n[dependencies]\nextension = {{ package = \"{crate_name}\", path = {:?} }}\npaymenter-ext = {{ path = {:?}, features = [\"sqlite\"] }}\nlaravel-rt = {{ path = {:?} }}\nserde_json = {{ version = \"1\", features = [\"preserve_order\"] }}\npollster = \"0.4\"\n",
            std::path::absolute(crate_dir)?.display().to_string(),
            crates.join("paymenter-ext").display().to_string(),
            crates.join("laravel-rt").display().to_string()
        ),
    )?;
    std::fs::write(runner_dir.join("src/main.rs"), RUST_RUNNER.replace("__EXTENSION__", "extension"))?;
    let output = Command::new("cargo")
        .args(["build", "--quiet"])
        .current_dir(&runner_dir)
        .output()
        .context("building the gate runner")?;
    if !output.status.success() {
        bail!("the converted extension does not compile:\n{}", String::from_utf8_lossy(&output.stderr));
    }
    Ok(std::path::absolute(runner_dir.join("target/debug/gate-runner"))?)
}

pub fn write_php_runner(dir: &Path) -> Result<PathBuf> {
    std::fs::write(dir.join("ext_normalize.php"), PHP_NORMALIZE)?;
    let script = dir.join("ext_runner.php");
    std::fs::write(&script, PHP_RUNNER)?;
    Ok(script)
}

pub fn changes(before: &db::Snapshot, database: &Path, ignore: &[String]) -> Result<Value> {
    let after = db::snapshot(database)?;
    let mut changes = db::changes(before, &after);
    changes.retain(|table, _| !ignore.contains(table));
    Ok(serde_json::to_value(changes)?)
}

pub fn differences(path: &str, php: &Value, rust: &Value, out: &mut Vec<(String, Value, Value)>) {
    match (php, rust) {
        (Value::Object(a), Value::Object(b)) => {
            for key in a.keys().chain(b.keys().filter(|k| !a.contains_key(*k))) {
                differences(&format!("{path}.{key}"), a.get(key).unwrap_or(&Value::Null), b.get(key).unwrap_or(&Value::Null), out);
            }
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            for (i, (x, y)) in a.iter().zip(b).enumerate() {
                differences(&format!("{path}[{i}]"), x, y, out);
            }
        }
        _ if php != rust => out.push((path.to_owned(), php.clone(), rust.clone())),
        _ => {}
    }
}

pub fn diff(path: &str, php: &Value, rust: &Value, out: &mut Vec<String>) {
    let mut found = Vec::new();
    differences(path, php, rust, &mut found);
    out.extend(found.into_iter().map(|(path, php, rust)| format!("{path}: php={php} rust={rust}")));
}

pub struct Harness {
    php_app: PathBuf,
    pub dir: PathBuf,
    class: String,
    binary: PathBuf,
    script: PathBuf,
    models: PathBuf,
    app_config: Value,
    base: PathBuf,
    pub config_db: PathBuf,
    pub ignore: Vec<String>,
}

pub fn extension_class(crate_dir: &Path, requested: Option<&str>) -> Result<String> {
    let report: Value = serde_json::from_str(&std::fs::read_to_string(crate_dir.join("lararust-report.json"))?)?;
    Ok(requested.or(report["class"].as_str()).or(report["classes"][0].as_str()).unwrap_or_default().to_owned())
}

impl Harness {
    pub fn new(php_app: &Path, crate_dir: &Path, class: &str, runtime_crates: &Path, fixtures: &[String], ignore: Vec<String>) -> Result<Self> {
        let dir = std::path::absolute(crate_dir.join(".gate"))?;
        std::fs::create_dir_all(&dir)?;
        let seed = seed(php_app, &dir)?;
        let models = models(php_app, &dir, &seed)?;
        println!("Building the Rust runner");
        let binary = runner(crate_dir, &dir, runtime_crates)?;
        let script = write_php_runner(&dir)?;
        let base = dir.join("base.sqlite");
        std::fs::copy(&seed, &base)?;
        php::command(php_app, &base).arg(&script).arg(php_app).arg("--warmup").output()?;
        let config_db = apply(&base, &dir.join("fixture.sqlite"), fixtures)?;
        let app_config = marker_json(
            &php::command(php_app, &config_db).arg(&script).arg(php_app).arg("--config").arg(class).output()?.stdout,
        )?;
        Ok(Harness { php_app: php_app.to_path_buf(), dir, class: class.to_owned(), binary, script, models, app_config, base, config_db, ignore })
    }

    pub fn fixture(&self, statements: &[String]) -> Result<PathBuf> {
        apply(&self.base, &self.dir.join("replay.sqlite"), statements)
    }

    pub fn call(&self, call: &Value, defaults: &Value) -> Value {
        let mut call = call.clone();
        call["class"] = json!(self.class);
        if call.get("config").is_none() {
            call["config"] = defaults["config"].clone();
        }
        call["app_config"] = self.app_config.clone();
        if call.get("now").is_none() {
            call["now"] = defaults.get("now").cloned().unwrap_or(json!("2026-01-01 00:00:00"));
        }
        call
    }

    fn write_call(&self, call: &Value, name: &str) -> Result<PathBuf> {
        let path = self.dir.join(format!("{name}.json"));
        std::fs::write(&path, serde_json::to_string(call)?)?;
        Ok(path)
    }

    pub fn php(&self, fixture: &Path, call: &Value, name: &str) -> Result<Value> {
        let before = db::snapshot(fixture)?;
        let path = self.write_call(call, name)?;
        let database = self.dir.join("php.sqlite");
        std::fs::copy(fixture, &database)?;
        let output = php::command(&self.php_app, &database).arg(&self.script).arg(&self.php_app).arg(&path).output()?;
        let mut out = marker_json(&output.stdout).with_context(|| String::from_utf8_lossy(&output.stderr).into_owned())?;
        out["db"] = changes(&before, &database, &self.ignore)?;
        Ok(out)
    }

    pub fn rust(&self, fixture: &Path, call: &Value, name: &str) -> Result<Value> {
        let before = db::snapshot(fixture)?;
        let path = self.write_call(call, name)?;
        let database = self.dir.join("rust.sqlite");
        std::fs::copy(fixture, &database)?;
        let output = Command::new(&self.binary).arg(&database).arg(&path).arg(&self.models).output()?;
        let mut out = marker_json(&output.stdout).with_context(|| String::from_utf8_lossy(&output.stderr).into_owned())?;
        out["db"] = changes(&before, &database, &self.ignore)?;
        Ok(out)
    }
}

pub fn run(php_app: &Path, crate_dir: &Path, scenario: &Path, runtime_crates: &Path) -> Result<Outcome> {
    let scenario: Value = serde_json::from_str(&std::fs::read_to_string(scenario)?)?;
    let class = extension_class(crate_dir, scenario["class"].as_str())?;
    let fixtures: Vec<String> = scenario["fixtures"]
        .as_array()
        .map(|f| f.iter().filter_map(|s| s.as_str().map(str::to_owned)).collect())
        .unwrap_or_default();
    let mut ignore: Vec<String> = vec!["audits".into()];
    ignore.extend(scenario["ignore_tables"].as_array().into_iter().flatten().filter_map(|t| t.as_str().map(str::to_owned)));
    let harness = Harness::new(php_app, crate_dir, &class, runtime_crates, &fixtures, ignore)?;
    let fixture_db = harness.config_db.clone();
    let mut outcome = Outcome { passed: 0, failed: 0 };
    for (i, call) in scenario["calls"].as_array().into_iter().flatten().enumerate() {
        let call = harness.call(call, &scenario);
        let name = format!("call-{i}");
        let php_out = harness.php(&fixture_db, &call, &name)?;
        let rust_out = harness.rust(&fixture_db, &call, &name)?;
        let mut differences = Vec::new();
        diff("", &php_out, &rust_out, &mut differences);
        let label = call["label"].as_str().or(call["method"].as_str()).unwrap_or_default().to_owned();
        if differences.is_empty() {
            outcome.passed += 1;
            println!("PASS {label}");
        } else {
            outcome.failed += 1;
            println!("FAIL {label}");
            for d in differences.iter().take(20) {
                println!("       {d}");
            }
        }
    }
    println!("\n{} of {} calls match", outcome.passed, outcome.passed + outcome.failed);
    Ok(outcome)
}
