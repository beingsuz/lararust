use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

use super::extensions::{self, Kind, Spec};
use super::lower::method_name;
use super::ty::Ty;
use crate::naming::rust_string;

pub struct Outcome {
    pub extension: String,
    pub label: String,
    pub verdict: Verdict,
    pub differences: Vec<String>,
}

#[derive(PartialEq)]
pub enum Verdict {
    Same,
    BothFailed,
    Different,
    NotEmitted(String),
}

struct Case {
    extension: String,
    kind: Kind,
    class: String,
    label: String,
    spec: Spec,
    call: Value,
    fixtures: Vec<String>,
    config: Value,
}

const PROPERTIES: &str = "SELECT key, value, name, model_type, model_id FROM properties ORDER BY key, model_id";

fn marker(stdout: &[u8]) -> Result<Value> {
    let text = String::from_utf8_lossy(stdout);
    let payload = text.rsplit_once("__LARARUST__").map(|(_, p)| p.trim()).with_context(|| format!("runner printed no result:\n{text}"))?;
    Ok(serde_json::from_str(payload)?)
}

fn trait_block(code: &str, name: &str, kind: Kind) -> Option<String> {
    let head = format!("impl {} for {name} {{", trait_name(kind));
    let start = code.find(&head)?;
    Some(code[start..].to_owned())
}

fn trait_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Gateway => "GatewayExtension",
        Kind::Server => "ServerExtension",
    }
}

fn kind_dir(kind: Kind) -> &'static str {
    match kind {
        Kind::Gateway => "gateways",
        Kind::Server => "servers",
    }
}

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Bool(true) => "1".into(),
        Value::Bool(false) | Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn map_literal(v: &Value) -> String {
    let pairs: Vec<String> = v
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, v)| !v.is_null())
        .map(|(k, v)| format!("({}.to_owned(), {}.to_owned())", rust_string(k), rust_string(&text(v))))
        .collect();
    format!("indexmap::IndexMap::<String, String>::from_iter([{}])", pairs.join(", "))
}

fn rust_call(case: &Case, index: usize) -> Result<String> {
    let mut code = format!("#[laravel::test]\nasync fn call_{index}(_app: laravel::Application) -> laravel::Result<()> {{\n");
    for f in &case.fixtures {
        let _ = writeln!(code, "    laravel::db::query!({}).statement().await?;", rust_string(&f.replace('{', "{{").replace('}', "}}")));
    }
    let mut sequence = String::from("laravel::http::client::sequence()");
    for r in case.call["http"].as_array().into_iter().flatten() {
        let mut response = format!("laravel::http::client::response().status({}u16)", r["status"].as_u64().unwrap_or(200));
        for (k, v) in r["headers"].as_object().into_iter().flatten() {
            let _ = write!(response, ".header({}, {})", rust_string(k), rust_string(&text(v)));
        }
        let _ = write!(response, ".body({}.to_owned())", rust_string(r["body"].as_str().unwrap_or_default()));
        let _ = write!(sequence, ".push({response})");
    }
    let _ = writeln!(code, "    let http = laravel::http::client::fake().with(\"*\", {sequence}).prevent_stray_requests();");
    let _ = writeln!(
        code,
        "    let extension = app::extensions::{0} {{ config: app::extensions::{0}Config::from_map(&{1}) }};",
        case.extension,
        map_literal(&case.config)
    );
    let mut args = vec!["&extension".to_owned()];
    let given: Vec<Value> = case.call["args"].as_array().cloned().unwrap_or_default();
    for (i, (_, ty)) in case.spec.params.iter().enumerate() {
        let arg = given.get(i).cloned().unwrap_or(Value::Null);
        let arg = &arg;
        match ty {
            Ty::Model(m) => {
                let id = arg["id"].as_u64().context("model argument without an id")?;
                let _ = writeln!(code, "    let arg{i} = app::models::{m}::find({id}u64).await?.expect(\"fixture row\");");
                args.push(format!("&arg{i}"));
            }
            Ty::Float => args.push(format!("{}f64", text(arg).parse::<f64>().unwrap_or_default())),
            Ty::Map(..) => args.push(map_literal(arg)),
            Ty::StrRef | Ty::Str => args.push(rust_string(&text(arg))),
            other => bail!("no argument for {other}"),
        }
    }
    let call = format!(
        "<app::extensions::{} as app::extensions::{}>::{}({})",
        case.extension,
        trait_name(case.kind),
        method_name(case.spec.php),
        args.join(", ")
    );
    if case.spec.is_async {
        let _ = writeln!(
            code,
            "    let out = match {call}.await {{\n        Ok(v) => serde_json::json!({{\"result\": v}}),\n        Err(e) => serde_json::json!({{\"exception\": e.to_string()}}),\n    }};"
        );
    } else {
        let _ = writeln!(code, "    let out = serde_json::json!({{\"result\": {call}}});");
    }
    code.push_str(
        "    let requests: Vec<serde_json::Value> = http\n        .sent()\n        .iter()\n        .map(|r| {\n            let headers: serde_json::Map<String, serde_json::Value> = r\n                .headers()\n                .iter()\n                .map(|(k, v)| (k.as_str().to_owned(), serde_json::Value::from(v.to_str().unwrap_or_default())))\n                .collect();\n            serde_json::json!({\"method\": r.method().as_str(), \"url\": r.url(), \"headers\": headers, \"body\": String::from_utf8_lossy(r.body())})\n        })\n        .collect();\n",
    );
    let _ = writeln!(code, "    let mut rows = Vec::new();\n    for row in laravel::db::query!({}).select().await? {{\n        let key: String = row.try_get(\"key\")?;\n        let value: String = row.try_get(\"value\")?;\n        let name: Option<String> = row.try_get(\"name\")?;\n        let model_type: String = row.try_get(\"model_type\")?;\n        let model_id: i64 = row.try_get(\"model_id\")?;\n        rows.push(serde_json::json!([key, value, name, model_type, model_id]));\n    }}", rust_string(PROPERTIES));
    let _ = writeln!(code, "    println!(\"NATIVE_EXT {index} {{}}\", serde_json::json!({{\"out\": out, \"requests\": requests, \"rows\": rows}}));\n    Ok(())\n}}");
    Ok(code)
}

fn cases(php_app: &Path, rust_app: &Path, scenarios: &Path, skipped: &mut Vec<Outcome>) -> Result<Vec<Case>> {
    let mut out = Vec::new();
    for ext in extensions::load(php_app) {
        let path = scenarios.join(format!("{}.json", ext.php));
        let Ok(source) = std::fs::read_to_string(&path) else { continue };
        let scenario: Value = serde_json::from_str(&source).with_context(|| path.display().to_string())?;
        let file = rust_app.join("src/extensions").join(kind_dir(ext.kind)).join(format!("{}.rs", ext.module));
        let code = std::fs::read_to_string(&file).unwrap_or_default();
        let block = trait_block(&code, &ext.name, ext.kind).unwrap_or_default();
        let fixtures: Vec<String> = scenario["fixtures"].as_array().into_iter().flatten().filter_map(|f| f.as_str().map(str::to_owned)).collect();
        for call in scenario["calls"].as_array().into_iter().flatten() {
            let method = call["method"].as_str().unwrap_or_default();
            let label = call["label"].as_str().unwrap_or(method).to_owned();
            let Some(spec) = extensions::specs(ext.kind).into_iter().find(|s| s.php == method) else {
                let reason = if method == "getConfig" { "config struct, not a callable method" } else { "not a trait method" };
                skipped.push(Outcome { extension: ext.name.clone(), label, verdict: Verdict::NotEmitted(reason.into()), differences: Vec::new() });
                continue;
            };
            let defined = ext.class.methods.iter().any(|m| m.name == spec.php);
            if defined && !block.contains(&format!("fn {}(", method_name(spec.php))) {
                skipped.push(Outcome {
                    extension: ext.name.clone(),
                    label,
                    verdict: Verdict::NotEmitted("the extension's method was skipped by the generator".into()),
                    differences: Vec::new(),
                });
                continue;
            }
            if !defined && !spec.base {
                skipped.push(Outcome { extension: ext.name.clone(), label, verdict: Verdict::NotEmitted("the extension does not define it".into()), differences: Vec::new() });
                continue;
            }
            out.push(Case {
                extension: ext.name.clone(),
                kind: ext.kind,
                class: format!("{}\\{}", ext.class.namespace, ext.class.name),
                label,
                spec,
                call: call.clone(),
                fixtures: fixtures.clone(),
                config: call.get("config").cloned().unwrap_or_else(|| scenario["config"].clone()),
            });
        }
    }
    Ok(out)
}

fn php_side(php_app: &Path, work: &Path, cases: &[Case]) -> Result<(Vec<Value>, String)> {
    let script = crate::ext_gate::write_php_runner(work)?;
    let seed = work.join("seed.sqlite");
    if !seed.exists() {
        crate::php::fresh_database(php_app, &seed, true)?;
    }
    let mut url = String::new();
    let mut out = Vec::new();
    for (i, case) in cases.iter().enumerate() {
        let database = work.join("php.sqlite");
        std::fs::copy(&seed, &database)?;
        let connection = rusqlite::Connection::open(&database)?;
        for f in &case.fixtures {
            connection.execute_batch(f).with_context(|| format!("fixture failed: {f}"))?;
        }
        drop(connection);
        if url.is_empty() {
            let config = crate::php::command(php_app, &database).arg(&script).arg(php_app).arg("--config").arg(&case.class).output()?;
            url = marker(&config.stdout)?["app"]["url"].as_str().unwrap_or_default().to_owned();
        }
        let mut call = case.call.clone();
        call["class"] = json!(case.class);
        call["config"] = case.config.clone();
        if call.get("now").is_none() {
            call["now"] = json!("2026-01-01 00:00:00");
        }
        let path = work.join(format!("call-{i}.json"));
        std::fs::write(&path, serde_json::to_string(&call)?)?;
        let output = crate::php::command(php_app, &database).arg(&script).arg(php_app).arg(&path).output()?;
        let mut result = marker(&output.stdout).with_context(|| String::from_utf8_lossy(&output.stderr).into_owned())?;
        let connection = rusqlite::Connection::open(&database)?;
        let mut statement = connection.prepare(PROPERTIES)?;
        let rows: Vec<Value> = statement
            .query_map([], |r| {
                Ok(json!([r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, String>(3)?, r.get::<_, i64>(4)?]))
            })?
            .collect::<Result<_, _>>()?;
        result["rows"] = json!(rows);
        out.push(result);
    }
    Ok((out, url))
}

fn rust_side(rust_app: &Path, cases: &[Case], url: &str) -> Result<Vec<Value>> {
    let mut code = String::new();
    for (i, case) in cases.iter().enumerate() {
        match rust_call(case, i) {
            Ok(call) => code.push_str(&call),
            Err(e) => eprintln!("{}: {}: {e}", case.extension, case.label),
        }
        code.push('\n');
    }
    std::fs::create_dir_all(rust_app.join("tests"))?;
    std::fs::write(rust_app.join("tests/native_ext.rs"), code)?;
    let output = Command::new("cargo")
        .args(["test", "--test", "native_ext", "--", "--nocapture", "--test-threads=1"])
        .env("APP_URL", url)
        .current_dir(rust_app)
        .output()
        .context("running cargo test")?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut values = vec![Value::Null; cases.len()];
    for line in stdout.lines() {
        let Some(rest) = line.find("NATIVE_EXT ").map(|i| &line[i + "NATIVE_EXT ".len()..]) else { continue };
        let Some((index, payload)) = rest.split_once(' ') else { continue };
        if let (Ok(index), Ok(value)) = (index.parse::<usize>(), serde_json::from_str::<Value>(payload)) {
            values[index] = value;
        }
    }
    if values.iter().all(Value::is_null) {
        bail!("the Rust side produced no results:\n{}{}", stdout, String::from_utf8_lossy(&output.stderr));
    }
    Ok(values)
}

fn body(raw: &str, headers: &Value) -> Value {
    if raw.is_empty() {
        return Value::Null;
    }
    if let Ok(v) = serde_json::from_str::<Value>(raw) {
        return v;
    }
    let form = headers["content-type"].as_str().is_some_and(|c| c.contains("x-www-form-urlencoded"));
    if form || raw.contains('=') {
        let mut pairs: Vec<(String, String)> = form_urlencoded::parse(raw.as_bytes()).into_owned().collect();
        pairs.sort();
        return json!({"form": pairs});
    }
    json!(raw)
}

fn request(r: &Value) -> Value {
    let headers = &r["headers"];
    let mut kept = serde_json::Map::new();
    for name in ["authorization", "accept", "content-type"] {
        if let Some(v) = headers.get(name).and_then(Value::as_str) {
            kept.insert(name.into(), json!(v.split(';').next().unwrap_or(v).trim()));
        }
    }
    let raw = r["body"].as_str().unwrap_or_default();
    if raw.is_empty() {
        kept.remove("content-type");
    }
    json!({"method": r["method"], "url": r["url"], "headers": kept, "body": body(raw, headers)})
}

fn compare(case: &Case, php: &Value, rust: &Value) -> (Verdict, Vec<String>) {
    let mut diffs = Vec::new();
    let php_requests: Vec<Value> = php["requests"].as_array().into_iter().flatten().map(request).collect();
    let rust_requests: Vec<Value> = rust["requests"].as_array().into_iter().flatten().map(request).collect();
    crate::ext_gate::diff("requests", &json!(php_requests), &json!(rust_requests), &mut diffs);
    crate::ext_gate::diff("properties", &php["rows"], &rust["rows"], &mut diffs);
    let php_failed = php.get("exception").is_some();
    let rust_failed = rust["out"].get("exception").is_some();
    let mut both_failed = false;
    match (php_failed, rust_failed) {
        (true, true) => {
            let (a, b) = (php["exception"]["message"].as_str().unwrap_or_default(), rust["out"]["exception"].as_str().unwrap_or_default());
            if a != b {
                both_failed = true;
                diffs.push(format!("exception message: php={a:?} rust={b:?}"));
            }
        }
        (false, false) => {
            let mut expected = php["result"].clone();
            if case.spec.php == "testConfig" && expected == json!(true) {
                expected = Value::Null;
            }
            if matches!(case.spec.ret, Ty::Bool) && expected.is_null() {
                expected = json!(false);
            }
            crate::ext_gate::diff("result", &expected, &rust["out"]["result"], &mut diffs);
        }
        (true, false) => diffs.push(format!("php threw {} but rust returned {}", php["exception"], rust["out"]["result"])),
        (false, true) => diffs.push(format!("php returned {} but rust failed: {}", php["result"], rust["out"]["exception"])),
    }
    let verdict = if diffs.is_empty() {
        Verdict::Same
    } else if both_failed && diffs.len() == 1 {
        Verdict::BothFailed
    } else {
        Verdict::Different
    };
    (verdict, diffs)
}

pub fn run(php_app: &Path, rust_app: &Path, scenarios: &Path) -> Result<Vec<Outcome>> {
    let report = super::run(php_app, rust_app)?;
    super::print(&report);
    let work: PathBuf = std::path::absolute(rust_app.join(".lararust/native-ext"))?;
    std::fs::create_dir_all(&work)?;
    let mut outcomes = Vec::new();
    let cases = cases(php_app, rust_app, scenarios, &mut outcomes)?;
    if cases.is_empty() {
        return Ok(outcomes);
    }
    let (php, url) = php_side(php_app, &work, &cases)?;
    let rust = rust_side(rust_app, &cases, &url)?;
    for ((case, php), rust) in cases.iter().zip(&php).zip(&rust) {
        let (verdict, differences) = if rust.is_null() {
            (Verdict::Different, vec!["the Rust test did not finish".to_owned()])
        } else {
            compare(case, php, rust)
        };
        outcomes.push(Outcome { extension: case.extension.clone(), label: case.label.clone(), verdict, differences });
    }
    Ok(outcomes)
}

pub fn print(outcomes: &[Outcome]) {
    let count = |f: &dyn Fn(&Verdict) -> bool| outcomes.iter().filter(|o| f(&o.verdict)).count();
    println!(
        "\nExtension calls: {}, same: {}, both failed with other messages: {}, different: {}, not emitted: {}",
        outcomes.len(),
        count(&|v| *v == Verdict::Same),
        count(&|v| *v == Verdict::BothFailed),
        count(&|v| *v == Verdict::Different),
        count(&|v| matches!(v, Verdict::NotEmitted(_)))
    );
    let mut skipped: std::collections::BTreeMap<(String, String), usize> = std::collections::BTreeMap::new();
    for o in outcomes {
        let mark = match &o.verdict {
            Verdict::Same => "same",
            Verdict::BothFailed => "fail",
            Verdict::Different => "DIFF",
            Verdict::NotEmitted(reason) => {
                *skipped.entry((o.extension.clone(), reason.clone())).or_default() += 1;
                continue;
            }
        };
        println!("  {mark}  {}: {}", o.extension, o.label);
        for d in o.differences.iter().take(8) {
            println!("        {d}");
        }
    }
    println!("\nNot replayed:");
    for ((extension, reason), n) in skipped {
        println!("  {n:>3}  {extension}: {reason}");
    }
}
