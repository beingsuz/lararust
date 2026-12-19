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
    pub model: String,
    pub method: String,
    #[serde(default)]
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
    let mut rust_calls = Vec::new();
    let mut php_calls = Vec::new();
    for case in &cases {
        let (sig, attr) = report
            .signatures
            .get(&(case.model.clone(), case.method.clone()))
            .with_context(|| format!("{}::{} was not emitted", case.model, case.method))?;
        if sig.is_async || sig.receiver != Receiver::Ref || !sig.params.is_empty() {
            bail!("{}::{} is not a pure method without arguments", case.model, case.method);
        }
        let info = report.schema.model(&case.model).context("model")?;
        let mut fields = Vec::new();
        for (column, (field, ty)) in &info.fields {
            fields.push(format!("{field}: {}", literal(ty, case.attrs.get(column))?));
        }
        for rel in info.relations.values() {
            fields.push(format!("{}: Default::default()", rel.field));
        }
        fields.push("__connection: Default::default()".into());
        rust_calls.push(format!(
            "serde_json::to_value(app::models::{} {{ {} }}.{}()).unwrap()",
            case.model,
            fields.join(", "),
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
            case: format!("{}::{} {}", case.model, case.method, Value::Object(case.attrs.clone())),
            verdict: compare(&php, &rust),
            php,
            rust,
        })
        .collect())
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
    let mut code = String::from("#[test]\nfn native_diff() {\n    let outputs = vec![\n");
    for call in calls {
        let _ = writeln!(code, "        {call},");
    }
    code.push_str("    ];\n    println!(\"NATIVE_DIFF {}\", serde_json::Value::Array(outputs));\n}\n");
    std::fs::create_dir_all(rust_app.join("tests"))?;
    std::fs::write(rust_app.join("tests/native_diff.rs"), code)?;
    let output = Command::new("cargo")
        .args(["test", "--test", "native_diff", "--", "--nocapture"])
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
    println!("Cases: {}, identical: {same}, same value with another JSON type: {typed}, different: {}", outcomes.len(), outcomes.len() - same - typed);
    for o in outcomes {
        let mark = match o.verdict {
            Verdict::Same => "same",
            Verdict::SameValueOtherType => "type",
            Verdict::Different => "DIFF",
        };
        println!("  {mark}  {}  php={}  rust={}", o.case, o.php, o.rust);
    }
}
