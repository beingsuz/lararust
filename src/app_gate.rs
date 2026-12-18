use std::path::Path;

use anyhow::{Context, Result};
use regex::Regex;
use serde_json::Value;

use crate::php;

const RESPONSES_PHP: &str = include_str!("../assets/app_responses.php");

pub struct Outcome {
    pub matched: usize,
    pub total: usize,
}

fn php_responses(php_app: &Path, uris: &[String]) -> Result<Value> {
    let script = std::env::temp_dir().join(format!("lararust-app-gate-{}.php", std::process::id()));
    std::fs::write(&script, RESPONSES_PHP)?;
    let output = std::process::Command::new(php::php_binary())
        .arg(&script)
        .arg(php_app)
        .arg(serde_json::to_string(uris)?)
        .current_dir(php_app)
        .output()?;
    let _ = std::fs::remove_file(&script);
    let text = String::from_utf8_lossy(&output.stdout);
    let payload = text
        .rsplit_once("__LARARUST__")
        .map(|(_, p)| p.trim())
        .with_context(|| format!("PHP responses unreadable:\n{}", String::from_utf8_lossy(&output.stderr)))?;
    Ok(serde_json::from_str(payload)?)
}

fn rust_response(base: &str, uri: &str, cookie: Option<&str>) -> (Value, String) {
    let parts: Vec<&str> = uri.splitn(3, ' ').collect();
    let (method, path, body) = match parts.as_slice() {
        [method, path, rest @ ..] if method.chars().all(|c| c.is_ascii_uppercase()) => (*method, *path, rest.first().copied().unwrap_or_default()),
        _ => ("GET", uri, ""),
    };
    let agent = ureq::AgentBuilder::new().redirects(0).build();
    let mut request = agent.request(method, &format!("{base}{path}")).set("Host", "localhost");
    if let Some(cookie) = cookie {
        request = request.set("Cookie", cookie);
    }
    let trimmed = body.trim_start();
    let response = if body.is_empty() {
        request.call()
    } else if trimmed.starts_with('{') || trimmed.starts_with('[') {
        request.set("Content-Type", "application/json").set("Accept", "application/json").send_string(body)
    } else {
        request.set("Content-Type", "application/x-www-form-urlencoded").send_string(body)
    };
    match response {
        Ok(r) => (Value::from(r.status()), r.into_string().unwrap_or_default()),
        Err(ureq::Error::Status(code, r)) => (Value::from(code), r.into_string().unwrap_or_default()),
        Err(e) => (Value::from("unreachable"), e.to_string()),
    }
}

fn normalize(body: &str) -> String {
    let mut body = body.to_owned();
    if let Ok(ids) = Regex::new(r#"wire:id="([A-Za-z0-9]{16,})""#) {
        let found: Vec<String> = ids.captures_iter(&body).map(|c| c[1].to_owned()).collect();
        for (index, id) in found.iter().enumerate() {
            body = body.replace(id.as_str(), &format!("LWID{index}"));
        }
    }
    let rules = [
        (r#"(name="_token" value=")[^"]+"#, "${1}T"),
        (r#"(csrf-token" content=")[^"]+"#, "${1}T"),
        (r#"("csrf":")[^"]+"#, "${1}T"),
        (r#"wire:snapshot="[^"]*""#, r#"wire:snapshot="S""#),
        (r#"wire:id="[^"]*""#, r#"wire:id="I""#),
        (r#"\?id=[0-9a-f]+"#, "?id=V"),
        (r#"Livewire\.find\('[^']*'\)"#, "Livewire.find('I')"),
        (r#"wire:key="lw-[^"]*""#, r#"wire:key="K""#),
        (r#""challenge":"[^"]*""#, r#""challenge":"C""#),
        (r#"toggle-[A-Za-z0-9]{8}"#, "toggle-R"),
        (r#"fi-sc-tab-[0-9a-f]{32}"#, "fi-sc-tab-H"),
        (r#"checkbox\.[A-Za-z0-9]{16}"#, "checkbox.R"),
        (r#"[A-Za-z0-9+/=]{200,}"#, "B64"),
        (r#"\d+ (second|minute|hour|day)s? ago"#, "N ago"),
    ];
    rules.iter().fold(body, |text, (pattern, with)| {
        Regex::new(pattern).map(|re| re.replace_all(&text, *with).into_owned()).unwrap_or(text)
    })
}

fn first_difference(a: &str, b: &str) -> usize {
    a.char_indices().zip(b.chars()).find(|((_, x), y)| x != y).map(|((i, _), _)| i).unwrap_or(a.len().min(b.len()))
}

fn excerpt(text: &str, at: usize) -> String {
    let start = text.floor_char_boundary(at.saturating_sub(80));
    let end = text.ceil_char_boundary((at + 160).min(text.len()));
    text[start..end].replace('\n', " ")
}

pub fn run(php_app: &Path, base: &str, uris: &[String]) -> Result<Outcome> {
    let dev = crate::compile_app::dev_packages(php_app);
    let _manifest = crate::compile_app::drop_dev_providers(php_app, &dev);
    let mut matched = 0;
    for uri in uris {
        let recorded = php_responses(php_app, std::slice::from_ref(uri))?;
        let session = &recorded["session"];
        let cookie = session["cookie"].as_str();
        if let (Some(path), Some(payload)) = (session["path"].as_str(), session["payload"].as_str()) {
            std::fs::write(path, payload)?;
        }
        let want = &recorded["responses"][uri];
        let want_body = normalize(want["body"].as_str().unwrap_or_default());
        let (status, body) = rust_response(base, uri, cookie);
        let body = normalize(&body);
        if let Ok(dir) = std::env::var("LARARUST_GATE_DUMP") {
            let name = uri.replace(['/', ' ', '?'], "_");
            std::fs::create_dir_all(&dir)?;
            std::fs::write(format!("{dir}/{name}.php.html"), &want_body)?;
            std::fs::write(format!("{dir}/{name}.rust.html"), &body)?;
        }
        if want["status"] == status && want_body == body {
            matched += 1;
            println!("PASS {uri}");
            continue;
        }
        println!("FAIL {uri}: php {} rust {}", want["status"], status);
        let at = first_difference(&want_body, &body);
        println!("       php:  {}", excerpt(&want_body, at));
        println!("       rust: {}", excerpt(&body, at));
    }
    println!("\n{matched} of {} responses match", uris.len());
    Ok(Outcome { matched, total: uris.len() })
}
