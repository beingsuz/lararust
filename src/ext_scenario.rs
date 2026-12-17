use std::path::Path;

use anyhow::{Context, Result};
use serde_json::{Value, json};

use crate::php;

const STAMP: &str = "'2026-01-01 00:00:00'";

const SERVER_METHODS: &[&str] = &[
    "createServer",
    "suspendServer",
    "unsuspendServer",
    "terminateServer",
    "upgradeServer",
    "getActions",
];

const GATEWAY_METHODS: &[&str] = &["pay", "supportsBillingAgreements", "supportsRefunds"];

fn fixtures() -> Vec<String> {
    [
        format!("INSERT INTO users (id, first_name, last_name, email, password, created_at, updated_at) VALUES (1, 'Ada', 'Lovelace', 'ada@example.com', 'x', {STAMP}, {STAMP})"),
        format!("INSERT INTO categories (id, slug, name, full_slug, sort, created_at, updated_at) VALUES (1, 'hosting', 'Hosting', 'hosting', 0, {STAMP}, {STAMP})"),
        format!("INSERT INTO products (id, category_id, name, slug, sort, allow_quantity, created_at, updated_at, hidden) VALUES (1, 1, 'Plan', 'plan', 0, 'disabled', {STAMP}, {STAMP}, 0)"),
        "INSERT INTO plans (id, name, priceable_type, priceable_id, type, billing_period, billing_unit, sort) VALUES (1, 'Monthly', 'App\\Models\\Product', 1, 'recurring', 1, 'month', 0)".into(),
        format!("INSERT INTO orders (id, user_id, currency_code, created_at, updated_at) VALUES (1, 1, 'USD', {STAMP}, {STAMP})"),
        format!("INSERT INTO services (id, status, order_id, product_id, user_id, currency_code, quantity, price, plan_id, created_at, updated_at) VALUES (1, 'active', 1, 1, 1, 'USD', 1, 10, 1, {STAMP}, {STAMP})"),
        format!("INSERT INTO properties (id, name, key, value, model_type, model_id, created_at, updated_at) VALUES (1, 'Server ID', 'server_id', '101', 'App\\Models\\Service', 1, {STAMP}, {STAMP})"),
        format!("INSERT INTO invoices (id, status, due_at, currency_code, user_id, created_at, updated_at, number) VALUES (1, 'pending', {STAMP}, 'USD', 1, {STAMP}, {STAMP}, 'INV-1')"),
        format!("INSERT INTO invoice_items (id, invoice_id, price, quantity, description, reference_type, reference_id, created_at, updated_at) VALUES (1, 1, 10, 1, 'Plan', 'App\\Models\\Service', 1, {STAMP}, {STAMP})"),
    ]
    .into_iter()
    .collect()
}

fn profiles() -> Vec<(&'static str, Value)> {
    let repeat = |status: u16, body: &str| -> Value {
        Value::Array((0..8).map(|_| json!({"status": status, "body": body})).collect())
    };
    vec![
        ("empty", repeat(200, "{}")),
        ("server error", repeat(500, "{\"error\": \"lararust\", \"message\": \"lararust\"}")),
        ("success", repeat(200, "{\"success\": true, \"status\": \"ok\", \"data\": {\"id\": 1}, \"id\": 1}")),
    ]
}

fn sample(field: &Value) -> Value {
    if let Some(default) = field.get("default").filter(|d| !d.is_null()) {
        return default.clone();
    }
    match field.get("type").and_then(Value::as_str).unwrap_or("text") {
        "checkbox" | "toggle" => json!(true),
        "number" => json!("1"),
        "select" => field
            .get("options")
            .and_then(|o| match o {
                Value::Object(map) => map.keys().next().map(|k| json!(k)),
                Value::Array(items) => items.first().cloned(),
                _ => None,
            })
            .unwrap_or(json!("1")),
        _ => json!(format!("lararust-{}", field.get("name").and_then(Value::as_str).unwrap_or("value"))),
    }
}

fn discover_config(php_app: &Path, dir: &Path, class: &str, database: &Path) -> Result<Value> {
    let script = dir.join("ext_runner.php");
    std::fs::write(&script, include_str!("../assets/ext_runner.php"))?;
    let call = dir.join("discover.json");
    std::fs::write(&call, json!({"class": class, "method": "getConfig", "args": [], "config": {}}).to_string())?;
    let output = php::command(php_app, database).arg(&script).arg(php_app).arg(&call).output()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let payload = text.rsplit_once("__LARARUST__").map(|(_, p)| p.trim()).context("getConfig produced no output")?;
    let result: Value = serde_json::from_str(payload)?;
    let mut config = serde_json::Map::new();
    for field in result["result"].as_array().into_iter().flatten() {
        if let Some(name) = field.get("name").and_then(Value::as_str) {
            config.insert(name.to_owned(), sample(field));
        }
    }
    Ok(Value::Object(config))
}

pub fn generate(php_app: &Path, crate_dir: &Path, kind: &str, class: &str, methods: &[String]) -> Result<std::path::PathBuf> {
    let dir = std::path::absolute(crate_dir.join(".gate"))?;
    std::fs::create_dir_all(&dir)?;
    let seed = dir.join("discover.sqlite");
    if !seed.exists() {
        php::fresh_database(php_app, &seed, true)?;
    }
    let config = discover_config(php_app, &dir, class, &seed).unwrap_or_else(|_| json!({}));
    let has = |name: &str| methods.iter().any(|m| m.eq_ignore_ascii_case(name));
    let service = json!({"__model": "App\\Models\\Service", "id": 1});
    let invoice = json!({"__model": "App\\Models\\Invoice", "id": 1});
    let mut calls = Vec::new();
    for (profile, http) in profiles() {
        if has("testConfig") {
            calls.push(json!({"label": format!("testConfig ({profile})"), "method": "testConfig", "args": [], "http": http}));
        }
        if has("getProductConfig") {
            calls.push(json!({"label": format!("getProductConfig ({profile})"), "method": "getProductConfig", "args": [], "http": http}));
        }
        let targets: &[&str] = match kind {
            "Server" => SERVER_METHODS,
            "Gateway" => GATEWAY_METHODS,
            _ => &[],
        };
        for method in targets.iter().filter(|m| has(m)) {
            let args = match *method {
                "pay" => json!([invoice, "10.00"]),
                "supportsBillingAgreements" | "supportsRefunds" => json!([]),
                _ => json!([service, {}, {"server_id": "101"}]),
            };
            calls.push(json!({"label": format!("{method} ({profile})"), "method": method, "args": args, "http": http}));
        }
    }
    let scenario = json!({
        "class": class,
        "config": config,
        "now": "2026-12-17 12:00:00",
        "fixtures": fixtures(),
        "calls": calls,
        "generated": true,
    });
    let path = crate_dir.join("lararust.auto-scenario.json");
    std::fs::write(&path, serde_json::to_string_pretty(&scenario)?)?;
    Ok(path)
}
