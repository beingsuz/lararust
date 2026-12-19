use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde_json::Value;

use super::lower::Receiver;
use super::ty::Ty;
use crate::naming::rust_string;

#[derive(Debug, Deserialize)]
pub struct Case {
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub method: String,
    #[serde(default)]
    pub attrs: serde_json::Map<String, Value>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub php: String,
    #[serde(default)]
    pub rust: String,
    #[serde(default)]
    pub models: std::collections::BTreeMap<String, Fixture>,
    #[serde(default)]
    pub rows: Vec<Row>,
    #[serde(default)]
    pub settings: std::collections::BTreeMap<String, (String, String)>,
}

#[derive(Debug, Deserialize)]
pub struct Row {
    pub table: String,
    pub values: serde_json::Map<String, Value>,
}

#[derive(Debug, Deserialize)]
pub struct Fixture {
    pub model: String,
    pub attrs: serde_json::Map<String, Value>,
}

#[derive(Debug)]
pub struct Outcome {
    pub case: String,
    pub php: Value,
    pub rust: Value,
    pub verdict: Verdict,
}

#[derive(Debug, PartialEq)]
pub enum Verdict {
    Same,
    SameValueOtherType,
    Different,
}

pub fn run(php_app: &Path, rust_app: &Path, cases_file: &Path) -> Result<Vec<Outcome>> {
    let cases: Vec<Case> = serde_json::from_str(&std::fs::read_to_string(cases_file)?).context("reading cases")?;
    let report = super::run(php_app, rust_app)?;
    let dialect = super::dialect::Dialect::of(crate::engine::select(php_app).map(|server| server.connection.as_str()));
    let mut rust_calls = Vec::new();
    let mut php_calls = Vec::new();
    for case in &cases {
        let mut rust_setup = String::new();
        let mut php_setup = String::new();
        if !case.php.is_empty() {
            let mut settings = Vec::new();
            for (key, (value, kind)) in &case.settings {
                let _ = writeln!(
                    rust_setup,
                    "laravel::model::create!(app::models::Setting {{ key: {}, value: Some({}.to_owned()), type_column: {} }}).await?;",
                    rust_string(key),
                    rust_string(value),
                    rust_string(kind)
                );
                settings.push(format!("{} => {}", php_string(key), php_string(value)));
            }
            let _ = write!(php_setup, "config(['settings' => [{}]]); ", settings.join(", "));
            if let Some((zone, _)) = case.settings.get("timezone") {
                let _ = writeln!(rust_setup, "app::clock::use_time_zone({});", rust_string(zone));
                let _ = write!(php_setup, "date_default_timezone_set({0}); config(['app.timezone' => {0}]); ", php_string(zone));
            }
            let mut tables: Vec<&str> = Vec::new();
            for row in &case.rows {
                if !tables.contains(&row.table.as_str()) {
                    tables.push(&row.table);
                }
            }
            for table in tables.iter().rev() {
                let keyed = case.rows.iter().any(|row| row.table == *table && row.values.contains_key("id"));
                if dialect == super::dialect::Dialect::MySql && keyed {
                    let sql = format!("DELETE FROM `{table}` ORDER BY id DESC");
                    let _ = writeln!(rust_setup, "laravel::db::query!({}).statement().await?;", rust_string(&sql));
                    let _ = write!(php_setup, "\\Illuminate\\Support\\Facades\\DB::statement({}); ", php_string(&sql));
                    continue;
                }
                let _ = writeln!(rust_setup, "laravel::db::table({}).delete().await?;", rust_string(table));
                let _ = write!(php_setup, "\\Illuminate\\Support\\Facades\\DB::table({})->delete(); ", php_string(table));
            }
            for row in &case.rows {
                let mut rust_values = Vec::new();
                let mut php_values = Vec::new();
                for (column, value) in &row.values {
                    let rust = match value {
                        Value::String(v) => rust_string(v),
                        Value::Bool(b) => b.to_string(),
                        Value::Number(n) => n.to_string(),
                        other => bail!("row value {other} is not supported"),
                    };
                    rust_values.push(format!("{}: {rust}", rust_string(column)));
                    php_values.push(format!("{} => {}", php_string(column), match value {
                        Value::String(v) => php_string(v),
                        other => other.to_string(),
                    }));
                }
                let _ = writeln!(
                    rust_setup,
                    "laravel::db::table({}).insert(laravel::db::values! {{ {} }}).await?;",
                    rust_string(&row.table),
                    rust_values.join(", ")
                );
                let _ = write!(
                    php_setup,
                    "\\Illuminate\\Support\\Facades\\DB::table({})->insert([{}]); ",
                    php_string(&row.table),
                    php_values.join(", ")
                );
            }
            if dialect == super::dialect::Dialect::Postgres {
                for table in &tables {
                    if case.rows.iter().any(|row| row.table == *table && row.values.contains_key("id")) {
                        let sql = format!("SELECT setval(pg_get_serial_sequence('{table}', 'id'), COALESCE((SELECT MAX(id) FROM {table}), 1))");
                        let _ = writeln!(rust_setup, "laravel::db::query!({}).statement().await?;", rust_string(&sql));
                        let _ = write!(php_setup, "\\Illuminate\\Support\\Facades\\DB::statement({}); ", php_string(&sql));
                    }
                }
            }
            for (var, fixture) in &case.models {
                let info = report.schema.model(&fixture.model).with_context(|| format!("fixture model {}", fixture.model))?;
                let _ = writeln!(rust_setup, "let {var} = {};", struct_literal(info, &fixture.attrs)?);
                let _ = write!(
                    php_setup,
                    "${var} = new \\App\\Models\\{}; ${var}->setRawAttributes(json_decode({}, true)); ",
                    fixture.model,
                    php_string(&Value::Object(fixture.attrs.clone()).to_string())
                );
            }
            let settings = if rust_app.join("src/settings.rs").exists() { "app::settings::flush().await?;\n            " } else { "" };
            rust_calls.push(format!(
                "app.scope(async || -> laravel::Result<serde_json::Value> {{\n            app::models::Setting::query().delete().await?;\n            {rust_setup}            laravel::cache::flush().await?;\n            {settings}Ok(serde_json::to_value({}).unwrap())\n        }}).await?",
                dialect.rewrite(&case.rust)
            ));
            php_calls.push(format!("(function () {{ \\Illuminate\\Support\\Once::flush(); {php_setup}return {}; }})()", dialect.rewrite(&case.php)));
            continue;
        }
        let (sig, attr) = report
            .signatures
            .get(&(case.model.clone(), case.method.clone()))
            .with_context(|| format!("{}::{} was not emitted", case.model, case.method))?;
        if sig.is_async || sig.receiver != Receiver::Ref || !sig.params.is_empty() {
            bail!("{}::{} is not a pure method without arguments", case.model, case.method);
        }
        let info = report.schema.model(&case.model).context("model")?;
        rust_calls.push(format!(
            "serde_json::to_value({}.{}()).unwrap()",
            struct_literal(info, &case.attrs)?,
            sig.name
        ));
        let read = match attr {
            Some(attr) => format!("$m->{attr}"),
            None => format!("$m->{}()", case.method),
        };
        php_calls.push(format!(
            "(function () {{ $m = new \\App\\Models\\{}; $m->setRawAttributes(json_decode({}, true)); return {read}; }})()",
            case.model,
            php_string(&Value::Object(case.attrs.clone()).to_string())
        ));
    }
    let rust = run_rust(rust_app, &rust_calls)?;
    let php = run_php(php_app, &php_calls)?;
    Ok(cases
        .iter()
        .zip(php.into_iter().zip(rust))
        .map(|(case, (php, rust))| Outcome {
            case: if case.name.is_empty() {
                format!("{}::{} {}", case.model, case.method, Value::Object(case.attrs.clone()))
            } else {
                case.name.clone()
            },
            verdict: compare(&php, &rust),
            php,
            rust,
        })
        .collect())
}

fn struct_literal(info: &super::schema::ModelInfo, attrs: &serde_json::Map<String, Value>) -> Result<String> {
    let mut fields = Vec::new();
    for (column, (field, ty)) in &info.fields {
        fields.push(format!("{field}: {}", literal(ty, attrs.get(column))?));
    }
    for rel in info.relations.values() {
        fields.push(format!("{}: Default::default()", rel.field));
    }
    if info.is_model {
        fields.push("__connection: Default::default()".into());
    }
    Ok(format!("app::models::{} {{ {} }}", info.name, fields.join(", ")))
}

fn literal(ty: &Ty, value: Option<&Value>) -> Result<String> {
    let value = value.cloned().unwrap_or(Value::Null);
    if let Ty::Opt(inner) = ty {
        return Ok(if value.is_null() { "None".into() } else { format!("Some({})", literal(inner, Some(&value))?) });
    }
    let text = match &value {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    };
    Ok(match ty {
        Ty::Bool => match value {
            Value::Bool(b) => b.to_string(),
            Value::Null => "false".into(),
            other => (other != Value::from(0) && other != Value::from("0")).to_string(),
        },
        Ty::Int(kind) => format!("{}{kind}", if text.is_empty() { "0" } else { &text }),
        Ty::Float => format!("{}f64", if text.is_empty() { "0" } else { &text }),
        Ty::Str => format!("{}.to_owned()", rust_string(&text)),
        Ty::Decimal => format!("{}.parse::<laravel::numeric::Decimal>().unwrap()", rust_string(if text.is_empty() { "0" } else { &text })),
        Ty::Timestamp if !text.contains('T') && !text.is_empty() => {
            format!("{}.parse().unwrap()", rust_string(&format!("{}Z", text.replacen(' ', "T", 1))))
        }
        Ty::Timestamp | Ty::Date | Ty::Ulid | Ty::Uuid | Ty::Ip => {
            if text.is_empty() {
                bail!("a {ty} column needs a value");
            }
            format!("{}.parse().unwrap()", rust_string(&text))
        }
        Ty::Json => format!("serde_json::from_str({}).unwrap()", rust_string(&if text.is_empty() { "null".into() } else { value.to_string() })),
        Ty::Enum(_) => format!("serde_json::from_value(serde_json::json!({})).unwrap()", rust_string(&text)),
        Ty::Other(_) => format!("{}.into()", rust_string(&text)),
        other => bail!("no literal for {other}"),
    })
}

fn php_string(text: &str) -> String {
    format!("'{}'", text.replace('\\', "\\\\").replace('\'', "\\'"))
}

fn run_rust(rust_app: &Path, calls: &[String]) -> Result<Vec<Value>> {
    let mut code = String::from(
        "#[laravel::test]\nasync fn native_diff(app: laravel::Application) -> laravel::Result<()> {\n    let outputs = vec![\n",
    );
    for call in calls {
        let _ = writeln!(code, "        {call},");
    }
    code.push_str("    ];\n    println!(\"NATIVE_DIFF {}\", serde_json::Value::Array(outputs));\n    Ok(())\n}\n");
    std::fs::create_dir_all(rust_app.join("tests"))?;
    std::fs::write(rust_app.join("tests/native_diff.rs"), &code)?;
    if code.contains("http::Request::builder") {
        let manifest = rust_app.join("Cargo.toml");
        let text = std::fs::read_to_string(&manifest)?;
        if !text.contains("[dev-dependencies]") {
            std::fs::write(&manifest, format!("{text}\n[dev-dependencies]\naxum = \"0.8\"\nhttp = \"1\"\n"))?;
        }
    }
    let output = Command::new("cargo")
        .args(["test", "--test", "native_diff", "--", "--nocapture"])
        .env("RUST_MIN_STACK", "268435456")
        .current_dir(rust_app)
        .output()
        .context("running cargo test")?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let line = stdout
        .lines()
        .find_map(|l| l.strip_prefix("NATIVE_DIFF "))
        .with_context(|| format!("the Rust side failed:\n{}", String::from_utf8_lossy(&output.stderr)))?;
    let Value::Array(values) = serde_json::from_str(line)? else { bail!("unexpected Rust output") };
    Ok(values)
}

fn run_php(php_app: &Path, calls: &[String]) -> Result<Vec<Value>> {
    let mut script = String::from(
        "<?php\nerror_reporting(E_ALL & ~E_DEPRECATED & ~E_USER_DEPRECATED);\n$base = realpath($argv[1]);\nrequire $base.'/vendor/autoload.php';\n$app = require $base.'/bootstrap/app.php';\n$app->make(Illuminate\\Contracts\\Console\\Kernel::class)->bootstrap();\n$outputs = [];\n",
    );
    for call in calls {
        let _ = writeln!(
            script,
            "try {{ $outputs[] = {call}; }} catch (\\Throwable $e) {{ $outputs[] = ['exception' => get_class($e).': '.$e->getMessage()]; }}"
        );
    }
    script.push_str("echo 'NATIVE_DIFF ', json_encode($outputs, JSON_PRESERVE_ZERO_FRACTION | JSON_INVALID_UTF8_SUBSTITUTE | JSON_PARTIAL_OUTPUT_ON_ERROR), \"\\n\";\n");
    let path = std::env::temp_dir().join(format!("lararust-native-diff-{}.php", std::process::id()));
    std::fs::write(&path, script)?;
    let database = std::env::temp_dir().join(format!("lararust-native-diff-{}.sqlite", std::process::id()));
    crate::php::fresh_database(php_app, &database, false)?;
    let output = crate::php::command(php_app, &database).arg(&path).arg(php_app).output().context("running php")?;
    let _ = std::fs::remove_file(&path);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let line = stdout
        .lines()
        .find_map(|l| l.strip_prefix("NATIVE_DIFF "))
        .with_context(|| format!("the PHP side failed:\n{stdout}\n{}", String::from_utf8_lossy(&output.stderr)))?;
    let Value::Array(values) = serde_json::from_str(line)? else { bail!("unexpected PHP output") };
    Ok(values)
}

fn compare(php: &Value, rust: &Value) -> Verdict {
    if php == rust {
        return Verdict::Same;
    }
    let number = |v: &Value| match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.parse::<f64>().ok(),
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        _ => None,
    };
    match (number(php), number(rust)) {
        (Some(a), Some(b)) if (a - b).abs() < 1e-9 => Verdict::SameValueOtherType,
        _ => Verdict::Different,
    }
}

pub fn print(outcomes: &[Outcome]) {
    let same = outcomes.iter().filter(|o| o.verdict == Verdict::Same).count();
    let typed = outcomes.iter().filter(|o| o.verdict == Verdict::SameValueOtherType).count();
    println!(
        "Cases: {}, same value: {} ({same} identical, {typed} with a stricter Rust JSON type), different: {}",
        outcomes.len(),
        same + typed,
        outcomes.len() - same - typed
    );
    for o in outcomes {
        let mark = match o.verdict {
            Verdict::Same => "same",
            Verdict::SameValueOtherType => "type",
            Verdict::Different => "DIFF",
        };
        println!("  {mark}  {}  php={}  rust={}", o.case, o.php, o.rust);
    }
}
