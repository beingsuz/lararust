use std::path::Path;

use anyhow::Result;

use super::ast::{self, Expr};
use crate::php_time::{env_value, set_env, slug};

const STORE: &str = include_str!("store.rs.in");
const CRATE: &[(&str, &str)] = &[
    ("Cargo.toml", include_str!("../../../crates/php-serial/Cargo.toml")),
    ("src/lib.rs", include_str!("../../../crates/php-serial/src/lib.rs")),
    ("src/crypt.rs", include_str!("../../../crates/php-serial/src/crypt.rs")),
    ("src/de.rs", include_str!("../../../crates/php-serial/src/de.rs")),
    ("src/json.rs", include_str!("../../../crates/php-serial/src/json.rs")),
    ("src/laravel.rs", include_str!("../../../crates/php-serial/src/laravel.rs")),
    ("src/ser.rs", include_str!("../../../crates/php-serial/src/ser.rs")),
    ("src/value.rs", include_str!("../../../crates/php-serial/src/value.rs")),
];
const DEPENDENCIES: &[(&str, &str)] = &[("php-serial", "php-serial = { path = \"crates/php-serial\" }"), ("base64", "base64 = \"0.22\"")];
const SHARED_DRIVERS: &[&str] = &["file", "database", "redis"];

#[derive(Debug, Default)]
pub struct Report {
    pub driver: String,
    pub shared: bool,
    pub cookie: String,
    pub dates: Vec<String>,
    pub notes: Vec<String>,
    pub deploy: Vec<String>,
}

#[derive(Debug)]
struct PhpSession {
    driver: String,
    lifetime: String,
    expire_on_close: String,
    encrypt: bool,
    files: String,
    connection: Option<String>,
    table: String,
    cookie: String,
    path: String,
    domain: Option<String>,
    secure: Option<String>,
    http_only: String,
    same_site: Option<String>,
    serialization: String,
    partitioned: bool,
    prefix: Option<String>,
    store: Option<String>,
}

#[derive(Debug, PartialEq)]
struct RedisTarget {
    url: String,
    prefix: String,
}

pub fn run(php_app: &Path, rust_app: &Path) -> Result<Report> {
    let php_env = std::fs::read_to_string(php_app.join(".env")).unwrap_or_default();
    let config = load(php_app, &php_env);
    let mut report = Report { driver: config.driver.clone(), cookie: config.cookie.clone(), ..Report::default() };
    report.shared = SHARED_DRIVERS.contains(&config.driver.as_str()) && matches!(config.serialization.as_str(), "php" | "json");
    expire_pages_like_php(rust_app)?;
    if !report.shared {
        report.notes.push(format!(
            "PHP keeps sessions with the `{}` driver and `{}` serialization, which the shared session layer doesn't read: the Rust app keeps its own session cookie, so signing in on one side doesn't sign in on the other",
            config.driver, config.serialization
        ));
        separate(rust_app)?;
        return Ok(report);
    }
    if config.partitioned {
        report.notes.push("PHP marks the session cookie partitioned, which Laravel for Rust's session cookie can't be; the Rust app sends it unpartitioned".into());
    }
    if config.secure.is_none() {
        report.notes.push("SESSION_SECURE_COOKIE is unset: PHP sends the session cookie without Secure, the Rust app adds Secure when APP_URL is https".into());
    }
    let redis = config.driver == "redis";
    let target = redis.then(|| redis_target(php_app, &php_env, &config));
    if let Some(None) = target {
        report.shared = false;
        report.notes.push("PHP's Redis session connection couldn't be read from config/database.php: the Rust app keeps its own session cookie".into());
        separate(rust_app)?;
        return Ok(report);
    }
    if config.store.is_some() {
        report.notes.push("SESSION_STORE names a cache store for the redis driver; the Rust app reads the store's Redis connection as PHP's default redis store".into());
    }
    report.dates = super::auth::session_dates(php_app);
    let zone = app_time_zone(php_app, &php_env);
    let php_root = php_app.canonicalize().unwrap_or_else(|_| php_app.to_path_buf());
    write_env(rust_app, &config, &php_env, &php_root, target.as_ref().and_then(Option::as_ref))?;
    ship(rust_app, redis)?;
    let dates: String = report.dates.iter().map(|path| format!("({path:?}, {zone:?}), ")).collect();
    let routes: String = route_names(rust_app).iter().map(|(uri, name)| format!("({uri:?}, {name:?}), ")).collect();
    let store = render(STORE, redis)
        .replacen("const DATES: &[(&str, &str)] = &[];", &format!("const DATES: &[(&str, &str)] = &[{}];", dates.trim_end_matches(", ")), 1)
        .replacen("const ROUTE_NAMES: &[(&str, &str)] = &[];", &format!("const ROUTE_NAMES: &[(&str, &str)] = &[{}];", routes.trim_end_matches(", ")), 1);
    std::fs::write(rust_app.join("src/php_session.rs"), store)?;
    super::add_module(rust_app, "php_session")?;
    wire(rust_app, &mut report)?;
    report.deploy = deployment(&config, &php_root);
    Ok(report)
}

fn render(template: &str, redis: bool) -> String {
    let mut out = String::with_capacity(template.len());
    for line in template.lines() {
        let kept = match (line.strip_prefix("@redis "), line.strip_prefix("@plain ")) {
            (Some(rest), _) => redis.then_some(rest),
            (_, Some(rest)) => (!redis).then_some(rest),
            _ => Some(line),
        };
        if let Some(kept) = kept {
            out.push_str(kept);
            out.push('\n');
        }
    }
    out
}

fn route_names(rust_app: &Path) -> Vec<(String, String)> {
    let Ok(text) = std::fs::read_to_string(rust_app.join(".lararust/probe.json")) else { return Vec::new() };
    let Ok(probe) = serde_json::from_str::<crate::probe::Probe>(&text) else { return Vec::new() };
    let mut names: Vec<(String, String)> = probe
        .routes
        .into_iter()
        .filter(|route| route.methods.iter().any(|m| m == "GET"))
        .filter_map(|route| Some((route.uri.trim_matches('/').to_owned(), route.name?)))
        .collect();
    names.sort();
    names.dedup_by(|a, b| a.0 == b.0);
    names
}

fn deployment(config: &PhpSession, php_root: &Path) -> Vec<String> {
    let mut settings = vec![
        "LARAVEL_PHP_URL: the PHP app the front door forwards to".to_owned(),
        "APP_KEY and APP_PREVIOUS_KEYS: the PHP app's, since both sides encrypt the same cookies and sessions".to_owned(),
        "DATABASE_URL: the PHP app's database".to_owned(),
    ];
    match config.driver.as_str() {
        "file" if Path::new(&config.files).starts_with(php_root) => settings.push(format!(
            "LARAVEL_PHP_PATH: the PHP app's directory on this host (sessions are read from <LARAVEL_PHP_PATH>/{}); `lararust serve` sets it",
            Path::new(&config.files).strip_prefix(php_root).map(|p| p.display().to_string()).unwrap_or_default()
        )),
        "file" => settings.push("PHP_SESSION_FILES: the directory PHP writes session files to".to_owned()),
        "redis" => settings.push("PHP_SESSION_REDIS_URL and PHP_SESSION_REDIS_PREFIX: PHP's session Redis database and key prefix".to_owned()),
        _ => {}
    }
    if config.domain.is_some() || config.secure.is_some() {
        settings.push("SESSION_DOMAIN and SESSION_SECURE_COOKIE: the same values as PHP's".to_owned());
    }
    settings
}

pub fn print(report: &Report) {
    if report.shared {
        println!("Sessions: shared with PHP through its `{}` driver and `{}` cookie", report.driver, report.cookie);
        if !report.dates.is_empty() {
            println!("  dates stored as Carbon: {}", report.dates.join(", "));
        }
    } else {
        println!("Sessions: not shared with PHP's `{}` driver", report.driver);
    }
    for note in &report.notes {
        println!("  - {note}");
    }
    if !report.deploy.is_empty() {
        println!("  A deployment must set:");
        for setting in &report.deploy {
            println!("    {setting}");
        }
    }
}

fn load(php_app: &Path, php_env: &str) -> PhpSession {
    let items = match std::fs::read_to_string(php_app.join("config/session.php")).ok().and_then(|s| ast::parse_return(&s)) {
        Some(Expr::Array(items)) => items,
        _ => Vec::new(),
    };
    let value = |key: &str| -> Option<String> {
        let expr = items.iter().find_map(|(k, v)| matches!(k, Some(Expr::Str(k)) if k == key).then_some(v))?;
        evaluate(expr, php_app, php_env)
    };
    let name = env_value(php_env, "APP_NAME").unwrap_or_else(|| "Laravel".into());
    PhpSession {
        driver: value("driver").unwrap_or_else(|| "database".into()),
        lifetime: value("lifetime").unwrap_or_else(|| "120".into()),
        expire_on_close: value("expire_on_close").unwrap_or_else(|| "false".into()),
        encrypt: value("encrypt").is_some_and(|v| truthy(&v)),
        files: value("files").unwrap_or_else(|| php_app.join("storage/framework/sessions").display().to_string()),
        connection: value("connection"),
        table: value("table").unwrap_or_else(|| "sessions".into()),
        cookie: value("cookie").unwrap_or_else(|| format!("{}_session", slug(&name))),
        path: value("path").unwrap_or_else(|| "/".into()),
        domain: value("domain"),
        secure: value("secure"),
        http_only: value("http_only").unwrap_or_else(|| "true".into()),
        same_site: value("same_site"),
        serialization: value("serialization").unwrap_or_else(|| "php".into()),
        partitioned: value("partitioned").is_some_and(|v| truthy(&v)),
        prefix: value("prefix"),
        store: value("store"),
    }
}

fn config_items(php_app: &Path, name: &str) -> Vec<(Option<Expr>, Expr)> {
    match std::fs::read_to_string(php_app.join("config").join(name)).ok().and_then(|s| ast::parse_return(&s)) {
        Some(Expr::Array(items)) => items,
        _ => Vec::new(),
    }
}

fn entry<'a>(items: &'a [(Option<Expr>, Expr)], key: &str) -> Option<&'a Expr> {
    items.iter().find_map(|(k, v)| matches!(k, Some(Expr::Str(k)) if k == key).then_some(v))
}

fn nested<'a>(items: &'a [(Option<Expr>, Expr)], path: &[&str]) -> Option<&'a Expr> {
    let (first, rest) = path.split_first()?;
    let found = entry(items, first)?;
    match (rest.is_empty(), found) {
        (true, found) => Some(found),
        (false, Expr::Array(inner)) => nested(inner, rest),
        _ => None,
    }
}

fn redis_target(php_app: &Path, php_env: &str, config: &PhpSession) -> Option<RedisTarget> {
    let database = config_items(php_app, "database.php");
    let cache = config_items(php_app, "cache.php");
    let value = |items: &[(Option<Expr>, Expr)], path: &[&str]| nested(items, path).and_then(|e| evaluate(e, php_app, php_env));
    let connection = config.connection.clone().unwrap_or_else(|| "default".to_owned());
    let Expr::Array(_) = nested(&database, &["redis", &connection])? else { return None };
    let field = |name: &str| value(&database, &["redis", &connection, name]);
    let db = field("database").unwrap_or_else(|| "0".to_owned());
    let url = match field("url") {
        Some(url) if url.trim_start_matches("redis://").trim_start_matches("rediss://").contains('/') => url,
        Some(url) => format!("{}/{db}", url.trim_end_matches('/')),
        None => {
            let auth = match (field("username"), field("password")) {
                (Some(user), Some(password)) => format!("{}:{}@", encode(&user), encode(&password)),
                (None, Some(password)) => format!(":{}@", encode(&password)),
                _ => String::new(),
            };
            let scheme = if field("scheme").is_some_and(|s| s == "tls") { "rediss" } else { "redis" };
            format!("{scheme}://{auth}{}:{}/{db}", field("host").unwrap_or_else(|| "127.0.0.1".into()), field("port").unwrap_or_else(|| "6379".into()))
        }
    };
    let store = config.store.clone().unwrap_or_else(|| "redis".to_owned());
    let store_prefix = config.prefix.clone().or_else(|| value(&cache, &["stores", &store, "prefix"])).or_else(|| value(&cache, &["prefix"])).unwrap_or_default();
    let client_prefix = value(&database, &["redis", "options", "prefix"]).unwrap_or_default();
    Some(RedisTarget { url, prefix: format!("{client_prefix}{store_prefix}") })
}

fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

fn truthy(value: &str) -> bool {
    matches!(value.to_ascii_lowercase().as_str(), "true" | "1" | "(true)" | "on" | "yes")
}

fn evaluate(expr: &Expr, php_app: &Path, php_env: &str) -> Option<String> {
    match expr {
        Expr::Str(s) => Some(s.clone()),
        Expr::Int(i) => Some(i.to_string()),
        Expr::Bool(b) => Some(b.to_string()),
        Expr::Null => None,
        Expr::Call(name, args) if name == "env" => {
            let key = match args.first().map(|a| &a.value) {
                Some(Expr::Str(key)) => key,
                _ => return None,
            };
            match env_value(php_env, key) {
                Some(value) if value == "null" || value == "(null)" || value.is_empty() => None,
                Some(value) => Some(value),
                None => evaluate(&args.get(1)?.value, php_app, php_env),
            }
        }
        Expr::Call(name, args) if name == "storage_path" => {
            let relative = match args.first().map(|a| &a.value) {
                Some(Expr::Str(relative)) => relative.as_str(),
                None => "",
                _ => return None,
            };
            Some(php_app.join("storage").join(relative).display().to_string())
        }
        Expr::Static(class, method, args) if class.ends_with("Str") && method == "slug" => Some(slug(&evaluate(&args.first()?.value, php_app, php_env)?)),
        Expr::Binary(op, left, right) if op == "." => Some(format!("{}{}", evaluate(left, php_app, php_env)?, evaluate(right, php_app, php_env)?)),
        _ => None,
    }
}

fn app_time_zone(php_app: &Path, php_env: &str) -> String {
    let items = match std::fs::read_to_string(php_app.join("config/app.php")).ok().and_then(|s| ast::parse_return(&s)) {
        Some(Expr::Array(items)) => items,
        _ => Vec::new(),
    };
    items
        .iter()
        .find_map(|(k, v)| matches!(k, Some(Expr::Str(k)) if k == "timezone").then(|| evaluate(v, php_app, php_env)).flatten())
        .unwrap_or_else(|| "UTC".into())
}

fn write_env(rust_app: &Path, config: &PhpSession, php_env: &str, php_root: &Path, redis: Option<&RedisTarget>) -> Result<()> {
    let files = match Path::new(&config.files).strip_prefix(php_root) {
        Ok(relative) => relative.display().to_string(),
        Err(_) => config.files.clone(),
    };
    let mut settings = vec![
        ("SESSION_DRIVER", "php".to_owned()),
        ("PHP_SESSION_DRIVER", config.driver.clone()),
        ("PHP_SESSION_ENCRYPT", config.encrypt.to_string()),
        ("PHP_SESSION_SERIALIZATION", config.serialization.clone()),
        ("SESSION_ENCRYPT", "false".to_owned()),
        ("SESSION_COOKIE", config.cookie.clone()),
        ("SESSION_LIFETIME", config.lifetime.clone()),
        ("SESSION_EXPIRE_ON_CLOSE", config.expire_on_close.clone()),
        ("SESSION_TABLE", config.table.clone()),
        ("SESSION_CONNECTION", config.connection.clone().unwrap_or_default()),
        ("SESSION_PATH", config.path.clone()),
        ("SESSION_HTTP_ONLY", config.http_only.clone()),
    ];
    if let Some(same_site) = &config.same_site {
        settings.push(("SESSION_SAME_SITE", same_site.clone()));
    }
    if let Some(domain) = &config.domain {
        settings.push(("SESSION_DOMAIN", domain.clone()));
    }
    if let Some(secure) = &config.secure {
        settings.push(("SESSION_SECURE_COOKIE", secure.clone()));
    }
    if config.driver == "file" {
        settings.push(("PHP_SESSION_FILES", files));
        settings.push(("LARAVEL_PHP_PATH", php_root.display().to_string()));
    }
    if let Some(redis) = redis {
        settings.push(("PHP_SESSION_REDIS_URL", redis.url.clone()));
        settings.push(("PHP_SESSION_REDIS_PREFIX", redis.prefix.clone()));
    }
    for file in [".env", ".env.example"] {
        let path = rust_app.join(file);
        let Ok(mut env) = std::fs::read_to_string(&path) else { continue };
        for (key, value) in &settings {
            set_env(&mut env, key, value);
        }
        if file == ".env" {
            for key in ["APP_KEY", "APP_PREVIOUS_KEYS"] {
                if let Some(value) = env_value(php_env, key).filter(|v| !v.is_empty()) {
                    set_env(&mut env, key, &value);
                }
            }
        }
        std::fs::write(&path, env)?;
    }
    Ok(())
}

fn expire_pages_like_php(rust_app: &Path) -> Result<()> {
    let path = rust_app.join("src/app.rs");
    let code = std::fs::read_to_string(&path)?;
    if code.contains("TokenMismatch") {
        return Ok(());
    }
    let errors = "Application::configure()\n        .with_errors(|errors, _| {\n            errors.status::<laravel::http::middleware::TokenMismatch>(419);\n        })\n";
    std::fs::write(path, code.replacen("Application::configure()\n", errors, 1))?;
    Ok(())
}

fn separate(rust_app: &Path) -> Result<()> {
    for file in [".env", ".env.example"] {
        let path = rust_app.join(file);
        let Ok(mut env) = std::fs::read_to_string(&path) else { continue };
        let name = slug(&env_value(&env, "APP_NAME").unwrap_or_else(|| "laravel".to_owned()));
        let shares_table = env_value(&env, "SESSION_DRIVER").as_deref() == Some("database")
            && env_value(&env, "SESSION_TABLE").is_none_or(|t| t.is_empty() || t == "sessions");
        if shares_table {
            set_env(&mut env, "SESSION_DRIVER", "cookie");
        }
        if env_value(&env, "SESSION_COOKIE").is_none_or(|c| c.is_empty()) {
            set_env(&mut env, "SESSION_COOKIE", &format!("{name}_rs_session"));
        }
        std::fs::write(&path, env)?;
    }
    Ok(())
}

fn ship(rust_app: &Path, redis: bool) -> Result<()> {
    let dir = rust_app.join("crates/php-serial");
    for (name, text) in CRATE {
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = if *name == "Cargo.toml" { manifest(text) } else { (*text).to_owned() };
        std::fs::write(path, text)?;
    }
    let path = rust_app.join("Cargo.toml");
    let mut manifest = std::fs::read_to_string(&path)?;
    for (name, line) in DEPENDENCIES {
        if !manifest.lines().any(|l| l.starts_with(&format!("{name} ="))) {
            manifest = manifest.replacen("[dependencies]\n", &format!("[dependencies]\n{line}\n"), 1);
        }
    }
    if redis {
        manifest = with_redis_feature(&manifest);
    }
    std::fs::write(path, manifest)?;
    Ok(())
}

fn with_redis_feature(manifest: &str) -> String {
    let lines: Vec<String> = manifest
        .lines()
        .map(|line| match line.strip_prefix("laravel-rust = ") {
            Some(spec) if spec.contains("features = [") && !spec.contains("\"redis\"") => line.replacen("features = [", "features = [\"redis\", ", 1),
            Some(spec) if spec.starts_with('"') => format!("laravel-rust = {{ version = {spec}, features = [\"redis\"] }}"),
            _ => line.to_owned(),
        })
        .collect();
    format!("{}\n", lines.join("\n"))
}

fn manifest(text: &str) -> String {
    let kept: Vec<&str> = text.split("\n[dev-dependencies]").next().unwrap_or(text).split("\n[workspace]").next().unwrap_or(text).lines().collect();
    format!("{}\n", kept.join("\n").trim_end())
}

fn wire(rust_app: &Path, report: &mut Report) -> Result<()> {
    let path = rust_app.join("src/app.rs");
    let mut code = std::fs::read_to_string(&path)?;
    if !code.contains("crate::php_session::register") {
        code = code.replacen("Application::configure()\n", "Application::configure()\n        .with_services(crate::php_session::register)\n", 1);
    }
    let anchor = ".with_middleware(|middleware, _| {\n";
    if !code.contains("crate::php_session::laravel_cookies") {
        code = code.replacen(anchor, &format!("{anchor}            middleware.prepend(crate::php_session::laravel_cookies);\n"), 1);
    }
    if !code.contains("crate::php_session::track_reads") {
        code = code.replacen(anchor, &format!("{anchor}            middleware.web(|session| {{\n                session.prepend(crate::php_session::track_reads);\n            }});\n"), 1);
    }
    let registry = regex::Regex::new(r"crate::livewire::provider::<(.+?)>\(\)")?.captures(&code).map(|c| c[1].to_owned());
    match registry {
        Some(registry) => {
            if !code.contains("crate::php_session::forward_php_updates") {
                code = code.replacen(anchor, &format!("{anchor}            middleware.prepend(crate::php_session::forward_php_updates);\n"), 1);
            }
            let store = rust_app.join("src/php_session.rs");
            let mut text = std::fs::read_to_string(&store)?;
            if !text.contains("pub async fn forward_php_updates") {
                text.push_str(&format!(
                    "\n#[laravel::http::middleware]\npub async fn forward_php_updates(request: Request, next: Next) -> laravel::Result<Response> {{\n    livewire::forward_foreign_updates::<{registry}>(request, next).await\n}}\n"
                ));
                std::fs::write(store, text)?;
            }
        }
        None => report.notes.push("no Livewire provider in src/app.rs: Livewire updates for PHP components aren't sent straight to PHP".into()),
    }
    std::fs::write(path, code)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn php_app(config: &str, env: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("lararust-session-{}-{}", std::process::id(), env.len()));
        std::fs::create_dir_all(dir.join("config")).expect("dir");
        std::fs::write(dir.join("config/session.php"), config).expect("config");
        std::fs::write(dir.join(".env"), env).expect("env");
        dir
    }

    #[test]
    fn reads_paymenters_session_config_with_its_defaults() {
        let config = "<?php\nuse Illuminate\\Support\\Str;\nreturn [\n    'driver' => env('SESSION_DRIVER', 'redis'),\n    'lifetime' => env('SESSION_LIFETIME', 120),\n    'encrypt' => env('SESSION_ENCRYPT', true),\n    'files' => storage_path('framework/sessions'),\n    'connection' => env('SESSION_CONNECTION'),\n    'table' => env('SESSION_TABLE', 'sessions'),\n    'cookie' => 'paymenter_session',\n    'same_site' => env('SESSION_SAME_SITE', 'lax'),\n    'secure' => env('SESSION_SECURE_COOKIE'),\n];\n";
        let dir = php_app(config, "APP_NAME=Paymenter\nSESSION_DRIVER=file\nSESSION_LIFETIME=30\n");
        let env = std::fs::read_to_string(dir.join(".env")).expect("env");
        let session = load(&dir, &env);
        assert_eq!((session.driver.as_str(), session.lifetime.as_str(), session.encrypt), ("file", "30", true));
        assert_eq!(session.cookie, "paymenter_session");
        assert_eq!(session.files, dir.join("storage/framework/sessions").display().to_string());
        assert_eq!((session.connection, session.secure, session.same_site.as_deref()), (None, None, Some("lax")));
        assert_eq!(session.serialization, "php");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn renders_driver_specific_template_lines() {
        let template = "a\n@redis b\n@plain c\n";
        assert_eq!(render(template, true), "a\nb\n");
        assert_eq!(render(template, false), "a\nc\n");
    }

    #[test]
    fn enables_laravels_redis_feature_once() {
        let listed = "[dependencies]\nlaravel-rust = { version = \"0.4\", features = [\"database-sqlite\"] }\n";
        let enabled = with_redis_feature(listed);
        assert!(enabled.contains("features = [\"redis\", \"database-sqlite\"]"));
        assert_eq!(with_redis_feature(&enabled), enabled);
        assert!(with_redis_feature("laravel-rust = \"0.4\"\n").contains("laravel-rust = { version = \"0.4\", features = [\"redis\"] }"));
    }

    #[test]
    fn finds_laravels_redis_session_key_prefix_and_database() {
        let session = "<?php\nreturn [\n    'driver' => env('SESSION_DRIVER', 'redis'),\n    'connection' => env('SESSION_CONNECTION'),\n];\n";
        let dir = php_app(session, "APP_NAME=Paymenter\nREDIS_HOST=10.0.0.5\nREDIS_PASSWORD=p@ss\nREDIS_DB=3\n");
        std::fs::write(
            dir.join("config/database.php"),
            "<?php\nuse Illuminate\\Support\\Str;\nreturn [\n    'redis' => [\n        'options' => ['prefix' => env('REDIS_PREFIX', Str::slug(env('APP_NAME', 'laravel'), '_').'_database_')],\n        'default' => ['url' => env('REDIS_URL'), 'host' => env('REDIS_HOST', '127.0.0.1'), 'password' => env('REDIS_PASSWORD'), 'port' => env('REDIS_PORT', '6379'), 'database' => env('REDIS_DB', '0')],\n    ],\n];\n",
        )
        .expect("database");
        std::fs::write(dir.join("config/cache.php"), "<?php\nreturn ['prefix' => env('CACHE_PREFIX', 'shop_cache_')];\n").expect("cache");
        let env = std::fs::read_to_string(dir.join(".env")).expect("env");
        let target = redis_target(&dir, &env, &load(&dir, &env)).expect("target");
        assert_eq!(target, RedisTarget { url: "redis://:p%40ss@10.0.0.5:6379/3".into(), prefix: "paymenter_database_shop_cache_".into() });
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn falls_back_to_laravels_cookie_name_and_unshared_drivers() {
        let config = "<?php\nuse Illuminate\\Support\\Str;\nreturn [\n    'driver' => env('SESSION_DRIVER', 'database'),\n    'encrypt' => env('SESSION_ENCRYPT', false),\n    'cookie' => env('SESSION_COOKIE', Str::slug(env('APP_NAME', 'laravel'), '_').'_session'),\n];\n";
        let dir = php_app(config, "APP_NAME=\"My Shop\"\nSESSION_DRIVER=redis\nSESSION_ENCRYPT=null\n");
        let env = std::fs::read_to_string(dir.join(".env")).expect("env");
        let session = load(&dir, &env);
        assert_eq!(session.cookie, "my_shop_session");
        assert_eq!(session.driver, "redis");
        assert!(!session.encrypt);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn rewiring_a_generated_app_keeps_the_forwarding_middleware_defined() {
        let dir = std::env::temp_dir().join(format!("lararust-session-wire-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("src")).expect("dir");
        let app = "Application::configure()\n        .with_middleware(|middleware, _| {\n            providers.add(crate::livewire::provider::<crate::admin::Registry>());\n        })\n";
        std::fs::write(dir.join("src/app.rs"), app).expect("app");
        for _ in 0..2 {
            std::fs::write(dir.join("src/php_session.rs"), "pub fn register() {}\n").expect("store");
            wire(&dir, &mut Report::default()).expect("wire");
            let app = std::fs::read_to_string(dir.join("src/app.rs")).expect("app");
            let store = std::fs::read_to_string(dir.join("src/php_session.rs")).expect("store");
            assert_eq!(app.matches("middleware.prepend(crate::php_session::forward_php_updates);").count(), 1);
            assert_eq!(store.matches("pub async fn forward_php_updates(").count(), 1);
            assert!(store.contains("livewire::forward_foreign_updates::<crate::admin::Registry>"));
        }
        std::fs::remove_dir_all(&dir).ok();
    }
}
