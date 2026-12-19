use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde_json::Value;

use super::context::T;
use crate::native::ast::Expr;
use crate::naming::rust_string;

const APP_NAME: &str = "Paymenter";
const APP_URL: &str = "http://localhost";

#[derive(Debug, Deserialize)]
pub struct Case {
    pub name: String,
    #[serde(default)]
    pub mail: String,
    #[serde(default)]
    pub view: String,
    #[serde(default)]
    pub blade: String,
    #[serde(default)]
    pub php: BTreeMap<String, String>,
    #[serde(default)]
    pub rust: String,
    #[serde(default)]
    pub data: serde_json::Map<String, Value>,
    #[serde(default)]
    pub rows: Vec<Row>,
    #[serde(default)]
    pub settings: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
pub struct Row {
    pub table: String,
    pub values: serde_json::Map<String, Value>,
}

#[derive(Debug)]
pub struct Outcome {
    pub case: String,
    pub part: String,
    pub php: String,
    pub rust: String,
    pub same: bool,
    pub exact: bool,
}

pub fn run(php_app: &Path, rust_app: &Path, cases_file: &Path) -> Result<Vec<Outcome>> {
    let cases: Vec<Case> = serde_json::from_str(&std::fs::read_to_string(cases_file)?).context("reading cases")?;
    let report = super::run(php_app, rust_app)?;
    let converted: Vec<&str> = report.roots.iter().filter(|r| r.result.is_ok()).map(|r| r.view.as_str()).collect();
    let mail_parts = mail_parts(php_app);
    let mut rust_calls = Vec::new();
    let mut php_calls = Vec::new();
    let mut parts = Vec::new();
    for (index, case) in cases.iter().enumerate() {
        let (rust_setup, php_setup) = setup(php_app, case)?;
        if !case.mail.is_empty() {
            let root = format!("notifications.{}", case.mail);
            if !converted.contains(&root.as_str()) {
                bail!("{root} was not converted");
            }
            let names = mail_parts.get(&case.mail).cloned().unwrap_or_default();
            let mut rust_views = vec![("html".to_owned(), "components.mail.base".to_owned())];
            let mut php_parts = vec!["'html' => $m->render()".to_owned(), "'subject' => $m->envelope()->subject".to_owned()];
            rust_views.push(("subject".into(), format!("{root}.subject")));
            for part in names.iter().filter(|p| p.starts_with("in_app")) {
                rust_views.push((part.clone(), format!("{root}.{part}")));
                php_parts.push(format!("'{part}' => \\Illuminate\\View\\Compilers\\BladeCompiler::render($t->{part}, $data)"));
            }
            let renders: Vec<String> = rust_views
                .iter()
                .map(|(part, view)| format!("({}, laravel::view::view({}, &context).render()?.into_string())", rust_string(part), rust_string(view)))
                .collect();
            rust_calls.push(format!(
                "{{\n            {rust_setup}let context = {};\n            serde_json::json!(std::collections::BTreeMap::from([{}]))\n        }}",
                case.rust,
                renders.join(", ")
            ));
            php_calls.push(format!(
                "(function () {{ {php_setup}$t = (new \\App\\Models\\NotificationTemplate)->forceFill(\\Database\\Seeders\\EmailTemplateSeeder::mapping[{}]); $data = [{}]; $m = new \\App\\Mail\\Mail($t, $data); return [{}]; }})()",
                php_string(&case.mail),
                php_data(&case.php),
                php_parts.join(", ")
            ));
            parts.push(rust_views.into_iter().map(|(p, _)| p).collect::<Vec<_>>());
            continue;
        }
        let (view, context) = if !case.blade.is_empty() {
            let view = format!("native_check.case_{index}");
            snippet(php_app, rust_app, &view, case)?;
            let mut data = case.data.clone();
            if !case.settings.is_empty() {
                let settings: serde_json::Map<String, Value> =
                    case.settings.iter().map(|(k, v)| (crate::naming::snake(k), Value::String(v.clone()))).collect();
                data.insert("settings".into(), Value::Object(settings));
            }
            (view, format!("serde_json::json!({})", Value::Object(data)))
        } else if !case.view.is_empty() {
            if !converted.contains(&case.view.as_str()) {
                bail!("{} was not converted", case.view);
            }
            (case.view.clone(), case.rust.clone())
        } else {
            bail!("case {} names no mail, view or blade", case.name);
        };
        rust_calls.push(format!(
            "{{\n            {rust_setup}let context = {context};\n            serde_json::json!({{\"html\": laravel::view::view({}, &context).render()?.into_string()}})\n        }}",
            rust_string(&view)
        ));
        let php_render = if case.blade.is_empty() {
            format!("view({}, $data)->render()", php_string(&case.view))
        } else {
            format!("\\Illuminate\\Support\\Facades\\Blade::render({}, $data)", php_string(&case.blade))
        };
        let data = if case.blade.is_empty() { php_data(&case.php) } else { php_json(&case.data) };
        php_calls.push(format!(
            "(function () {{ {php_setup}\\Illuminate\\Support\\Facades\\View::share('errors', new \\Illuminate\\Support\\ViewErrorBag); $data = [{data}]; return ['html' => {php_render}]; }})()"
        ));
        parts.push(vec!["html".to_owned()]);
    }
    let rust = run_rust(rust_app, &rust_calls)?;
    let php = run_php(php_app, &php_calls)?;
    let mut outcomes = Vec::new();
    for (((case, names), php), rust) in cases.iter().zip(parts).zip(php).zip(rust) {
        for name in names {
            let pick = |v: &Value| match v.get(&name) {
                Some(Value::String(s)) => s.clone(),
                Some(other) => other.to_string(),
                None => format!("(missing) {v}"),
            };
            let (php, rust) = (pick(&php), pick(&rust));
            outcomes.push(Outcome { case: case.name.clone(), part: name, same: normalise(&php) == normalise(&rust), exact: php == rust, php, rust });
        }
    }
    Ok(outcomes)
}

fn mail_parts(php_app: &Path) -> BTreeMap<String, Vec<String>> {
    let Ok(source) = std::fs::read_to_string(php_app.join("database/seeders/EmailTemplateSeeder.php")) else { return BTreeMap::new() };
    let Some(class) = crate::native::ast::parse_class(&source) else { return BTreeMap::new() };
    let Some(Expr::Array(items)) = class.consts.iter().find(|c| c.name == "mapping").map(|c| c.value.clone()) else { return BTreeMap::new() };
    items
        .into_iter()
        .filter_map(|(k, v)| match (k, v) {
            (Some(Expr::Str(k)), Expr::Array(fields)) => Some((
                k,
                fields
                    .into_iter()
                    .filter_map(|(f, _)| match f {
                        Some(Expr::Str(f)) if super::mail::PARTS.contains(&f.as_str()) => Some(f),
                        _ => None,
                    })
                    .collect(),
            )),
            _ => None,
        })
        .collect()
}

fn snippet(php_app: &Path, rust_app: &Path, view: &str, case: &Case) -> Result<()> {
    let found = super::discover(php_app);
    let models = super::super::run(php_app, rust_app)?;
    let mut lib = found.lib;
    lib.sources.insert(view.to_owned(), case.blade.clone());
    let roots: BTreeMap<String, T> = case.data.iter().map(|(k, v)| (super::Env::var_name(k), json_type(v))).collect();
    let probe: crate::probe::Probe = serde_json::from_str(&std::fs::read_to_string(rust_app.join(".lararust/probe.json"))?)?;
    let decimals = super::decimal_casts(&probe);
    let closure = super::convert_root(&lib, &models.schema, &models.signatures, &[view.to_owned()], &roots, &std::collections::BTreeSet::new(), BTreeMap::new(), false, &decimals)
        .map_err(|gap| anyhow::anyhow!("{}: {}: {}", case.name, gap.category(), gap.detail()))?;
    for (name, text) in &closure.outputs {
        let path = rust_app.join("resources/views").join(format!("{}.html", name.replace('.', "/")));
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        if name == view || !path.exists() {
            std::fs::write(path, text)?;
        }
    }
    Ok(())
}

fn json_type(value: &Value) -> T {
    match value {
        Value::String(_) => T::Str,
        Value::Bool(_) => T::Bool,
        Value::Number(n) if n.is_i64() || n.is_u64() => T::Int,
        Value::Number(_) => T::Float,
        Value::Array(items) => T::List(Box::new(items.first().map_or(T::Mixed, json_type))),
        Value::Object(_) => T::Map(Box::new(T::Mixed)),
        Value::Null => T::Opt(Box::new(T::Mixed)),
    }
}

fn setup(php_app: &Path, case: &Case) -> Result<(String, String)> {
    let mut rust = String::new();
    let mut php = String::new();
    let mut settings: BTreeMap<String, String> = BTreeMap::new();
    for name in ["mail_header", "mail_footer", "mail_css"] {
        if let Ok(text) = std::fs::read_to_string(php_app.join("database/seeders/data").join(name)) {
            settings.insert(name.to_owned(), text);
        }
    }
    settings.extend(case.settings.clone());
    let mut php_settings = Vec::new();
    for (key, value) in &settings {
        if !matches!(key.as_str(), "mail_header" | "mail_footer") {
            let _ = writeln!(
                rust,
                "laravel::model::create!(app::models::Setting {{ key: {}, value: Some({}.to_owned()), type_column: \"string\" }}).await?;",
                rust_string(key),
                rust_string(value)
            );
        }
        php_settings.push(format!("{} => {}", php_string(key), php_string(value)));
    }
    let _ = write!(php, "config(['settings' => [{}]]); ", php_settings.join(", "));
    let mut tables: Vec<&str> = Vec::new();
    for row in &case.rows {
        if !tables.contains(&row.table.as_str()) {
            tables.push(&row.table);
        }
    }
    for table in tables.iter().rev() {
        let _ = writeln!(rust, "laravel::db::table({}).delete().await?;", rust_string(table));
        let _ = write!(php, "\\Illuminate\\Support\\Facades\\DB::table({})->delete(); ", php_string(table));
    }
    for row in &case.rows {
        let mut rust_values = Vec::new();
        let mut php_values = Vec::new();
        for (column, value) in &row.values {
            let (r, p) = match value {
                Value::String(v) => (rust_string(v), php_string(v)),
                Value::Bool(b) => (b.to_string(), b.to_string()),
                Value::Number(n) => (n.to_string(), n.to_string()),
                other => bail!("row value {other} is not supported"),
            };
            rust_values.push(format!("{}: {r}", rust_string(column)));
            php_values.push(format!("{} => {p}", php_string(column)));
        }
        let _ = writeln!(rust, "laravel::db::table({}).insert(laravel::db::values! {{ {} }}).await?;", rust_string(&row.table), rust_values.join(", "));
        let _ = write!(php, "\\Illuminate\\Support\\Facades\\DB::table({})->insert([{}]); ", php_string(&row.table), php_values.join(", "));
    }
    Ok((format!("app::models::Setting::query().delete().await?;\n            {rust}"), php))
}

fn php_data(data: &BTreeMap<String, String>) -> String {
    data.iter().map(|(k, v)| format!("{} => {v}", php_string(k))).collect::<Vec<_>>().join(", ")
}

fn php_json(data: &serde_json::Map<String, Value>) -> String {
    data.iter()
        .map(|(k, v)| format!("{} => json_decode({}, true)", php_string(k), php_string(&v.to_string())))
        .collect::<Vec<_>>()
        .join(", ")
}

fn php_string(text: &str) -> String {
    format!("'{}'", text.replace('\\', "\\\\").replace('\'', "\\'"))
}

fn run_rust(rust_app: &Path, calls: &[String]) -> Result<Vec<Value>> {
    let mut code = String::from("#[laravel::test]\nasync fn native_views(_app: laravel::Application) -> laravel::Result<()> {\n    let outputs = vec![\n");
    for call in calls {
        let _ = writeln!(code, "        {call},");
    }
    code.push_str("    ];\n    println!(\"NATIVE_VIEWS {}\", serde_json::Value::Array(outputs));\n    Ok(())\n}\n");
    std::fs::create_dir_all(rust_app.join("tests"))?;
    std::fs::write(rust_app.join("tests/native_views.rs"), code)?;
    let output = Command::new("cargo")
        .args(["test", "--test", "native_views", "--", "--nocapture"])
        .env("APP_NAME", APP_NAME)
        .env("APP_URL", APP_URL)
        .env("RUST_MIN_STACK", "268435456")
        .current_dir(rust_app)
        .output()
        .context("running cargo test")?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let line = stdout
        .lines()
        .find_map(|l| l.strip_prefix("NATIVE_VIEWS "))
        .with_context(|| format!("the Rust side failed:\n{stdout}\n{}", String::from_utf8_lossy(&output.stderr)))?;
    let Value::Array(values) = serde_json::from_str(line)? else { bail!("unexpected Rust output") };
    Ok(values)
}

fn run_php(php_app: &Path, calls: &[String]) -> Result<Vec<Value>> {
    let mut script = String::from(
        "<?php\nerror_reporting(E_ALL & ~E_DEPRECATED & ~E_USER_DEPRECATED);\n$base = realpath($argv[1]);\nrequire $base.'/vendor/autoload.php';\n$app = require $base.'/bootstrap/app.php';\n$app->make(Illuminate\\Contracts\\Console\\Kernel::class)->bootstrap();\n$outputs = [];\n",
    );
    for call in calls {
        let _ = writeln!(script, "try {{ $outputs[] = {call}; }} catch (\\Throwable $e) {{ $outputs[] = ['html' => 'EXCEPTION '.get_class($e).': '.$e->getMessage()]; }}");
    }
    script.push_str("echo 'NATIVE_VIEWS ', json_encode($outputs, JSON_INVALID_UTF8_SUBSTITUTE | JSON_PARTIAL_OUTPUT_ON_ERROR), \"\\n\";\n");
    let path = std::env::temp_dir().join(format!("lararust-native-views-{}.php", std::process::id()));
    std::fs::write(&path, script)?;
    let database = std::env::temp_dir().join(format!("lararust-native-views-{}.sqlite", std::process::id()));
    crate::php::fresh_database(php_app, &database, false)?;
    let output = crate::php::command(php_app, &database)
        .env("APP_NAME", APP_NAME)
        .env("APP_URL", APP_URL)
        .arg(&path)
        .arg(php_app)
        .output()
        .context("running php")?;
    let _ = std::fs::remove_file(&path);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let line = stdout
        .lines()
        .find_map(|l| l.strip_prefix("NATIVE_VIEWS "))
        .with_context(|| format!("the PHP side failed:\n{stdout}\n{}", String::from_utf8_lossy(&output.stderr)))?;
    let Value::Array(values) = serde_json::from_str(line)? else { bail!("unexpected PHP output") };
    Ok(values)
}

pub fn normalise(html: &str) -> String {
    let collapsed = html.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.replace("> <", "><").trim().to_owned()
}

pub fn print(outcomes: &[Outcome]) {
    let same = outcomes.iter().filter(|o| o.same).count();
    let exact = outcomes.iter().filter(|o| o.exact).count();
    println!(
        "Rendered parts: {}, identical after whitespace normalisation: {same} ({exact} byte-identical), different: {}",
        outcomes.len(),
        outcomes.len() - same
    );
    for o in outcomes {
        println!("  {}  {} [{}]", if o.exact { "exact" } else if o.same { "same " } else { "DIFF " }, o.case, o.part);
        if !o.same {
            let (php, rust) = (normalise(&o.php), normalise(&o.rust));
            let at = php.chars().zip(rust.chars()).take_while(|(a, b)| a == b).count();
            let window = |s: &str| s.chars().skip(at.saturating_sub(80)).take(240).collect::<String>();
            println!("      php:  ...{}", window(&php));
            println!("      rust: ...{}", window(&rust));
        }
    }
}
