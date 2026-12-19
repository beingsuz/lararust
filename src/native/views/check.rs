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
    #[serde(default)]
    pub send: String,
    #[serde(default)]
    pub templates: BTreeMap<String, serde_json::Map<String, Value>>,
    #[serde(default)]
    pub fallback: bool,
    #[serde(default)]
    pub http: String,
    #[serde(default)]
    pub ambient: serde_json::Map<String, Value>,
    #[serde(default)]
    pub livewire_seams: bool,
}

#[derive(Debug, Clone, Deserialize)]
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
    let models = super::super::run(php_app, rust_app)?;
    let probe: crate::probe::Probe = serde_json::from_str(&std::fs::read_to_string(rust_app.join(".lararust/probe.json"))?)?;
    let report = super::run(php_app, rust_app)?;
    let converted: Vec<&str> = report.roots.iter().filter(|r| r.result.is_ok()).map(|r| r.view.as_str()).collect();
    let mut rust_calls = Vec::new();
    let mut php_calls = Vec::new();
    let mut parts = Vec::new();
    for (index, case) in cases.iter().enumerate() {
        let (rust_setup, php_setup) = setup(php_app, case)?;
        if !case.http.is_empty() {
            rust_calls.push(format!(
                "{{\n            {rust_setup}let response = laravel::testing::MakesHttpRequests::get(&_app, {}).await;\n            serde_json::json!({{\"status\": response.status().as_u16().to_string(), \"html\": response.text()}})\n        }}",
                rust_string(&case.http)
            ));
            php_calls.push("['status' => '', 'html' => '']".to_owned());
            parts.push(vec!["status".to_owned(), "html".to_owned()]);
            continue;
        }
        if !case.send.is_empty() {
            rust_calls.push(format!(
                "{{\n            {rust_setup}let mail = laravel::mail::fake();\n            {};\n            {SEND_RUST}\n        }}",
                case.rust
            ));
            php_calls.push(format!("(function () {{ {php_setup}\\Illuminate\\Support\\Facades\\Mail::fake(); {}; {SEND_PHP} }})()", case.send));
            parts.push(SEND_PARTS.iter().map(|p| (*p).to_owned()).collect());
            continue;
        }
        let (view, context) = if !case.blade.is_empty() {
            let view = format!("native_check.case_{index}");
            snippet(php_app, rust_app, &view, case, &models, &probe)?;
            let mut data = case.data.clone();
            if !case.settings.is_empty() {
                let settings: serde_json::Map<String, Value> =
                    case.settings.iter().map(|(k, v)| (crate::naming::snake(k), Value::String(v.clone()))).collect();
                data.insert("settings".into(), Value::Object(settings));
            }
            (
                view,
                format!(
                    "{{ let mut v = serde_json::json!({}); v[\"ambient\"] = serde_json::to_value(app::views::context::Ambient::load(None, None, None, String::new(), {url:?}.into(), {url:?}.into(), {url:?}.into()).await?).unwrap(); v }}",
                    Value::Object(data),
                    url = APP_URL
                ),
            )
        } else if !case.view.is_empty() {
            if !converted.contains(&case.view.as_str()) {
                bail!("{} was not converted", case.view);
            }
            let context = if case.ambient.is_empty() {
                case.rust.clone()
            } else {
                format!(
                    "{{ let mut v = {}; for (k, x) in serde_json::json!({}).as_object().unwrap() {{ v[\"ambient\"][k] = x.clone(); }} v }}",
                    case.rust,
                    Value::Object(case.ambient.clone())
                )
            };
            (case.view.clone(), context)
        } else {
            bail!("case {} names no send, view or blade", case.name);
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
    let mut php = run_php(php_app, &php_calls)?;
    let pages: Vec<(usize, &str)> = cases.iter().enumerate().filter(|(_, c)| !c.http.is_empty()).map(|(i, c)| (i, c.http.as_str())).collect();
    if !pages.is_empty() {
        for (i, page) in fetch_php(php_app, &pages)? {
            php[i] = page;
        }
    }
    let mut outcomes = Vec::new();
    for (((case, names), php), rust) in cases.iter().zip(parts).zip(php).zip(rust) {
        for name in names {
            let pick = |v: &Value| match v.get(&name) {
                Some(Value::String(s)) => s.clone(),
                Some(other) => other.to_string(),
                None => format!("(missing) {v}"),
            };
            let (php, rust) = (pick(&php), pick(&rust));
            let (php, rust) = (unsign(&php), unsign(&rust));
            let php = if case.livewire_seams { strip_livewire(&php) } else { php };
            outcomes.push(Outcome { case: case.name.clone(), part: name, same: normalise(&php) == normalise(&rust), exact: php == rust, php, rust });
        }
    }
    Ok(outcomes)
}

fn snippet(php_app: &Path, rust_app: &Path, view: &str, case: &Case, models: &super::super::Report, probe: &crate::probe::Probe) -> Result<()> {
    let found = super::discover(php_app);
    let mut lib = found.lib;
    lib.sources.insert(view.to_owned(), case.blade.clone());
    let roots: BTreeMap<String, T> = case.data.iter().map(|(k, v)| (super::Env::var_name(k), json_type(v))).collect();
    let closure = super::convert_root(&lib, &models.schema, &models.signatures, &[view.to_owned()], &roots, &std::collections::BTreeSet::new(), BTreeMap::new(), false, &super::facts(probe, php_app))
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

const SEND_PARTS: &[&str] = &["count", "to", "cc", "bcc", "subject", "html", "email_logs", "notifications"];

const SEND_RUST: &str = "let queued = mail.queued::<app::views::notify::NotificationMail>();
            let first = queued.first();
            let list = |addresses: &[laravel::mail::Address]| addresses.iter().map(|a| a.email().to_owned()).collect::<Vec<_>>().join(\",\");
            let logs = app::models::EmailLog::query().get().await?;
            let notes = app::models::Notification::query().get().await?;
            serde_json::json!({
                \"count\": queued.len().to_string(),
                \"to\": first.map(|q| list(q.to())).unwrap_or_default(),
                \"cc\": first.map(|q| list(q.cc())).unwrap_or_default(),
                \"bcc\": first.map(|q| list(q.bcc())).unwrap_or_default(),
                \"subject\": first.map(|q| q.subject().to_owned()).unwrap_or_default(),
                \"html\": first.and_then(|q| q.html().map(str::to_owned)).unwrap_or_default(),
                \"email_logs\": logs.iter().map(|l| format!(\"{}|{}|{}|{}\", l.user_id.map(|u| u.to_string()).unwrap_or_default(), l.subject, l.to, l.body)).collect::<Vec<_>>().join(\"\\n---\\n\"),
                \"notifications\": notes.iter().map(|n| format!(\"{}|{}|{}|{}|{}|{}\", n.user_id, n.title, n.body, n.url.clone().unwrap_or_default(), i64::from(n.show_in_app), i64::from(n.show_as_push))).collect::<Vec<_>>().join(\"\\n---\\n\"),
            })";

const SEND_PHP: &str = "$q = \\Illuminate\\Support\\Facades\\Mail::queued(\\App\\Mail\\Mail::class); $m = $q->first(); $list = fn ($a) => implode(',', array_map(fn ($x) => $x['address'], $a)); return ['count' => (string) count($q), 'to' => $m ? $list($m->to) : '', 'cc' => $m ? $list($m->cc) : '', 'bcc' => $m ? $list($m->bcc) : '', 'subject' => $m ? $m->envelope()->subject : '', 'html' => $m ? $m->render() : '', 'email_logs' => \\Illuminate\\Support\\Facades\\DB::table('email_logs')->orderBy('id')->get()->map(fn ($r) => $r->user_id.'|'.$r->subject.'|'.$r->to.'|'.$r->body)->implode(\"\\n---\\n\"), 'notifications' => \\Illuminate\\Support\\Facades\\DB::table('notifications')->orderBy('id')->get()->map(fn ($r) => $r->user_id.'|'.$r->title.'|'.$r->body.'|'.$r->url.'|'.(int) $r->show_in_app.'|'.(int) $r->show_as_push)->implode(\"\\n---\\n\")];";

fn strip_livewire(html: &str) -> String {
    let styles = regex::Regex::new(r"(?s)<!-- Livewire Styles -->\s*<style[^>]*>.*?</style>").expect("pattern");
    let config = regex::Regex::new(r#"(?s)<script\s+data-navigate-once="true">window\.livewireScriptConfig = .*?</script>"#).expect("pattern");
    let mut out = config.replace_all(&styles.replace_all(html, ""), "").into_owned();
    while let Some(at) = out.find(" wire:snapshot=") {
        let Some(open) = out[..at].rfind('<') else { break };
        let tag: String = out[open + 1..].chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
        let mut depth = 0usize;
        let mut cursor = open;
        let mut end = None;
        while let Some(next) = out[cursor..].find(['<']) {
            let pos = cursor + next;
            let rest = &out[pos..];
            if rest.starts_with(&format!("</{tag}>")) {
                depth -= 1;
                if depth == 0 {
                    end = Some(pos + tag.len() + 3);
                    break;
                }
            } else if rest.starts_with(&format!("<{tag}")) && rest[tag.len() + 1..].starts_with([' ', '>']) {
                depth += 1;
            }
            cursor = pos + 1;
        }
        let Some(end) = end else { break };
        out.replace_range(open..end, "");
    }
    out
}

fn unsign(text: &str) -> String {
    let pattern = regex::Regex::new(r"expires=\d+(&amp;|&)signature=[0-9a-f]+").expect("pattern");
    let text = pattern.replace_all(text, "expires=X${1}signature=X");
    let token = regex::Regex::new(r#"(name="csrf-token" content=|name="_token" value=)"[^"]*""#).expect("pattern");
    token.replace_all(&text, "${1}\"X\"").into_owned()
}

fn template_rows(php_app: &Path, overrides: &BTreeMap<String, serde_json::Map<String, Value>>) -> Vec<Row> {
    let Ok(source) = std::fs::read_to_string(php_app.join("database/seeders/EmailTemplateSeeder.php")) else { return Vec::new() };
    let Some(class) = crate::native::ast::parse_class(&source) else { return Vec::new() };
    let Some(Expr::Array(items)) = class.consts.iter().find(|c| c.name == "mapping").map(|c| c.value.clone()) else { return Vec::new() };
    let mut rows = Vec::new();
    for (index, (k, v)) in items.into_iter().enumerate() {
        let (Some(Expr::Str(key)), Expr::Array(fields)) = (k, v) else { continue };
        let mut values = serde_json::Map::new();
        values.insert("id".into(), Value::from(index + 1));
        values.insert("key".into(), Value::String(key.clone()));
        values.insert("enabled".into(), Value::Bool(true));
        for (f, value) in fields {
            if let (Some(Expr::Str(f)), Expr::Str(text)) = (f, value) {
                values.insert(f, Value::String(text));
            }
        }
        if let Some(changes) = overrides.get(&key) {
            values.extend(changes.clone());
        }
        rows.push(Row { table: "notification_templates".into(), values });
    }
    rows
}

fn setup(php_app: &Path, case: &Case) -> Result<(String, String)> {
    let mut rust = String::new();
    let mut php = String::new();
    let mut case_rows = case.rows.clone();
    let mut php_templates = Vec::new();
    if !case.send.is_empty() {
        for table in ["email_logs", "notifications", "notification_preferences"] {
            let _ = writeln!(rust, "laravel::db::table({}).delete().await?;", rust_string(table));
            let _ = write!(php, "\\Illuminate\\Support\\Facades\\DB::table({})->delete(); ", php_string(table));
        }
        let rust_templates = template_rows(php_app, &case.templates);
        php_templates = if case.fallback { template_rows(php_app, &BTreeMap::new()) } else { rust_templates.clone() };
        case_rows.splice(0..0, rust_templates);
    }
    let mut settings: BTreeMap<String, String> = BTreeMap::new();
    for name in ["mail_header", "mail_footer", "mail_css"] {
        if let Ok(text) = std::fs::read_to_string(php_app.join("database/seeders/data").join(name)) {
            settings.insert(name.to_owned(), text);
        }
    }
    settings.extend(case.settings.clone());
    let mut php_settings = Vec::new();
    for (key, value) in &settings {
        if !matches!(key.as_str(), "mail_header" | "mail_footer") || case.settings.contains_key(key) {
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
    if let Some(zone) = case.settings.get("timezone") {
        let _ = writeln!(rust, "app::clock::use_time_zone({});", rust_string(zone));
        let _ = write!(php, "date_default_timezone_set({0}); config(['app.timezone' => {0}]); ", php_string(zone));
    }
    let mut tables: Vec<&str> = Vec::new();
    for row in &case_rows {
        if !tables.contains(&row.table.as_str()) {
            tables.push(&row.table);
        }
    }
    for table in tables.iter().rev() {
        let _ = writeln!(rust, "laravel::db::table({}).delete().await?;", rust_string(table));
        let _ = write!(php, "\\Illuminate\\Support\\Facades\\DB::table({})->delete(); ", php_string(table));
    }
    let mut php_template = php_templates.iter();
    for row in &case_rows {
        let php_row = if row.table == "notification_templates" { php_template.next().unwrap_or(row) } else { row };
        let mut rust_values = Vec::new();
        let mut php_values = Vec::new();
        for (column, value) in &row.values {
            rust_values.push(format!("{}: {}", rust_string(column), cell(value)?.0));
        }
        for (column, value) in &php_row.values {
            php_values.push(format!("{} => {}", php_string(column), cell(value)?.1));
        }
        let _ = writeln!(rust, "laravel::db::table({}).insert(laravel::db::values! {{ {} }}).await?;", rust_string(&row.table), rust_values.join(", "));
        let _ = write!(php, "\\Illuminate\\Support\\Facades\\DB::table({})->insert([{}]); ", php_string(&row.table), php_values.join(", "));
    }
    Ok((format!("app::models::Setting::query().delete().await?;\n            {rust}"), php))
}

fn cell(value: &Value) -> Result<(String, String)> {
    Ok(match value {
        Value::String(v) => (rust_string(v), php_string(v)),
        Value::Bool(b) => (b.to_string(), b.to_string()),
        Value::Number(n) => (n.to_string(), n.to_string()),
        Value::Null => ("None::<String>".to_owned(), "null".to_owned()),
        other => bail!("row value {other} is not supported"),
    })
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
    let mut code = String::from(
        "#[laravel::test]\nasync fn native_views(_app: laravel::Application) -> laravel::Result<()> {\n    let outputs = async {\n        Ok::<_, laravel::Error>(vec![\n",
    );
    for call in calls {
        let _ = writeln!(code, "        {call},");
    }
    code.push_str("        ])\n    }\n    .await;\n    match outputs {\n        Ok(outputs) => println!(\"NATIVE_VIEWS {}\", serde_json::Value::Array(outputs)),\n        Err(error) => println!(\"NATIVE_VIEWS_ERROR {error:#}\"),\n    }\n    Ok(())\n}\n");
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
        .with_context(|| {
            let error = stdout.lines().find_map(|l| l.strip_prefix("NATIVE_VIEWS_ERROR ")).unwrap_or_default().to_owned();
            format!("the Rust side failed: {error}\n{stdout}\n{}", String::from_utf8_lossy(&output.stderr))
        })?;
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

fn fetch_php(php_app: &Path, pages: &[(usize, &str)]) -> Result<Vec<(usize, Value)>> {
    let database = std::env::temp_dir().join(format!("lararust-native-views-http-{}.sqlite", std::process::id()));
    crate::php::fresh_database(php_app, &database, false)?;
    let port = crate::php::free_port()?;
    let mut command = crate::php::command(php_app, &database);
    command
        .env("APP_NAME", APP_NAME)
        .env("APP_URL", APP_URL)
        .current_dir(php_app.join("public"))
        .arg("-S")
        .arg(format!("127.0.0.1:{port}"))
        .arg(php_app.join("vendor/laravel/framework/src/Illuminate/Foundation/resources/server.php"));
    let _server = crate::php::Server::spawn(command, port)?;
    let mut out = Vec::new();
    for (i, path) in pages {
        let (status, html) = match ureq::get(&format!("http://127.0.0.1:{port}{path}")).call() {
            Ok(response) => (response.status(), response.into_string()?),
            Err(ureq::Error::Status(code, response)) => (code, response.into_string()?),
            Err(error) => return Err(error.into()),
        };
        out.push((*i, serde_json::json!({"status": status.to_string(), "html": html})));
    }
    Ok(out)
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
