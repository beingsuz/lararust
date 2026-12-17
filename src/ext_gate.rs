use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

use crate::{db, php};

const PHP_RUNNER: &str = include_str!("../assets/ext_runner.php");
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

fn seed(php_app: &Path, dir: &Path, fixtures: &[String]) -> Result<PathBuf> {
    let seed = dir.join("seed.sqlite");
    if !seed.exists() {
        println!("Migrating and seeding a fresh Paymenter database");
        php::fresh_database(php_app, &seed, true)?;
    }
    let fixture_db = dir.join("fixture.sqlite");
    std::fs::copy(&seed, &fixture_db)?;
    let connection = rusqlite::Connection::open(&fixture_db)?;
    for statement in fixtures {
        connection
            .execute_batch(statement)
            .with_context(|| format!("fixture failed: {statement}"))?;
    }
    Ok(fixture_db)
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

fn run_php(php_app: &Path, database: &Path, call: &Path, script: &Path) -> Result<Value> {
    let output = php::command(php_app, database).arg(script).arg(php_app).arg(call).output()?;
    marker_json(&output.stdout).with_context(|| String::from_utf8_lossy(&output.stderr).into_owned())
}

fn run_rust(binary: &Path, database: &Path, call: &Path, models: &Path) -> Result<Value> {
    let output = Command::new(binary).arg(database).arg(call).arg(models).output()?;
    marker_json(&output.stdout).with_context(|| String::from_utf8_lossy(&output.stderr).into_owned())
}

fn changes(before: &db::Snapshot, database: &Path, ignore: &[String]) -> Result<Value> {
    let after = db::snapshot(database)?;
    let mut changes = db::changes(before, &after);
    changes.retain(|table, _| !ignore.contains(table));
    Ok(serde_json::to_value(changes)?)
}

fn diff(path: &str, php: &Value, rust: &Value, out: &mut Vec<String>) {
    match (php, rust) {
        (Value::Object(a), Value::Object(b)) => {
            for key in a.keys().chain(b.keys().filter(|k| !a.contains_key(*k))) {
                diff(&format!("{path}.{key}"), a.get(key).unwrap_or(&Value::Null), b.get(key).unwrap_or(&Value::Null), out);
            }
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            for (i, (x, y)) in a.iter().zip(b).enumerate() {
                diff(&format!("{path}[{i}]"), x, y, out);
            }
        }
        _ if php != rust => out.push(format!("{path}: php={php} rust={rust}")),
        _ => {}
    }
}

pub fn run(php_app: &Path, crate_dir: &Path, scenario: &Path, runtime_crates: &Path) -> Result<Outcome> {
    let scenario: Value = serde_json::from_str(&std::fs::read_to_string(scenario)?)?;
    let report: Value = serde_json::from_str(&std::fs::read_to_string(crate_dir.join("lararust-report.json"))?)?;
    let class = scenario["class"].as_str().or(report["class"].as_str()).or(report["classes"][0].as_str()).unwrap_or_default().to_owned();
    let dir = std::path::absolute(crate_dir.join(".gate"))?;
    std::fs::create_dir_all(&dir)?;
    let fixtures: Vec<String> = scenario["fixtures"]
        .as_array()
        .map(|f| f.iter().filter_map(|s| s.as_str().map(str::to_owned)).collect())
        .unwrap_or_default();
    let mut ignore: Vec<String> = vec!["audits".into()];
    ignore.extend(scenario["ignore_tables"].as_array().into_iter().flatten().filter_map(|t| t.as_str().map(str::to_owned)));
    let fixture_db = seed(php_app, &dir, &fixtures)?;
    let models = models(php_app, &dir, &fixture_db)?;
    println!("Building the Rust runner");
    let binary = runner(crate_dir, &dir, runtime_crates)?;
    let script = dir.join("ext_runner.php");
    std::fs::write(&script, PHP_RUNNER)?;
    php::command(php_app, &fixture_db).arg(&script).arg(php_app).arg("--warmup").output()?;
    let app_config = marker_json(
        &php::command(php_app, &fixture_db).arg(&script).arg(php_app).arg("--config").arg(&class).output()?.stdout,
    )?;
    let before = db::snapshot(&fixture_db)?;
    let mut outcome = Outcome { passed: 0, failed: 0 };
    for (i, call) in scenario["calls"].as_array().into_iter().flatten().enumerate() {
        let mut call = call.clone();
        call["class"] = json!(class);
        if call.get("config").is_none() {
            call["config"] = scenario["config"].clone();
        }
        call["app_config"] = app_config.clone();
        if call.get("now").is_none() {
            call["now"] = scenario.get("now").cloned().unwrap_or(json!("2026-01-01 00:00:00"));
        }
        let call_path = dir.join(format!("call-{i}.json"));
        std::fs::write(&call_path, serde_json::to_string(&call)?)?;
        let php_db = dir.join("php.sqlite");
        let rust_db = dir.join("rust.sqlite");
        std::fs::copy(&fixture_db, &php_db)?;
        std::fs::copy(&fixture_db, &rust_db)?;
        let mut php_out = run_php(php_app, &php_db, &call_path, &script)?;
        php_out["db"] = changes(&before, &php_db, &ignore)?;
        let mut rust_out = run_rust(&binary, &rust_db, &call_path, &models)?;
        rust_out["db"] = changes(&before, &rust_db, &ignore)?;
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
