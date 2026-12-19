use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};

const CRATE: &str = "laravel-rust-database";
const VENDORED: &str = "crates/laravel-rust-database";
const TEMPORAL: &str = "src/db/temporal.rs";

const EDITS: &[(&str, &str)] = &[
    (
        "        write_date(&mut text, value);\n        text\n",
        "        write_date(&mut text, value);\n        text.push_str(\" 00:00:00\");\n        text\n",
    ),
    (
        "        text.push('T');\n        write_time(&mut text, value.time(), 9);\n        text.push_str(\"+00:00\");\n",
        "        text.push(' ');\n        write_time(&mut text, value.time(), 9);\n",
    ),
    (
        "            .filter(|_| parser.0.is_empty())\n            .ok_or_else(|| invalid(\"date\", text))",
        "            .filter(|_| parser.0.is_empty() || (parser.byte(b\" T\").is_some() && parser.time().is_some() && parser.offset().is_some()))\n            .ok_or_else(|| invalid(\"date\", text))",
    ),
];

pub fn apply(rust_app: &Path) -> Result<()> {
    precision_zero(rust_app)?;
    let Some(source) = registry_source(rust_app)? else {
        return Ok(());
    };
    let target = rust_app.join(VENDORED);
    if target.exists() {
        std::fs::remove_dir_all(&target)?;
    }
    copy(&source, &target)?;
    let temporal = target.join(TEMPORAL);
    let mut code = std::fs::read_to_string(&temporal)?;
    for (from, to) in EDITS {
        if code.matches(from).count() != 1 {
            bail!("{} changed upstream; the PHP time format edit no longer applies", temporal.display());
        }
        code = code.replacen(from, to, 1);
    }
    std::fs::write(&temporal, code)?;
    let manifest = rust_app.join("Cargo.toml");
    let mut cargo = std::fs::read_to_string(&manifest)?;
    if !cargo.contains(&format!("{CRATE} = {{ path = \"{VENDORED}\" }}")) {
        if !cargo.contains("[patch.crates-io]") {
            cargo.push_str("\n[patch.crates-io]\n");
        }
        cargo = cargo.replacen("[patch.crates-io]\n", &format!("[patch.crates-io]\n{CRATE} = {{ path = \"{VENDORED}\" }}\n"), 1);
        std::fs::write(&manifest, cargo)?;
    }
    Ok(())
}

fn precision_zero(rust_app: &Path) -> Result<()> {
    for file in [".env", ".env.example"] {
        let path = rust_app.join(file);
        let Ok(env) = std::fs::read_to_string(&path) else { continue };
        if env.lines().any(|line| line.starts_with("DB_TIME_PRECISION=")) {
            continue;
        }
        let separator = if env.ends_with('\n') || env.is_empty() { "" } else { "\n" };
        std::fs::write(&path, format!("{env}{separator}DB_TIME_PRECISION=0\n"))?;
    }
    Ok(())
}

fn registry_source(rust_app: &Path) -> Result<Option<std::path::PathBuf>> {
    let output = Command::new("cargo")
        .args(["metadata", "--format-version", "1"])
        .current_dir(rust_app)
        .output()
        .context("running cargo metadata")?;
    if !output.status.success() {
        bail!("cargo metadata failed:\n{}", String::from_utf8_lossy(&output.stderr));
    }
    let metadata: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    let package = metadata["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| p["name"] == CRATE)
        .with_context(|| format!("the app doesn't depend on {CRATE}"))?;
    if !package["source"].as_str().is_some_and(|s| s.starts_with("registry+")) {
        return Ok(None);
    }
    let manifest = package["manifest_path"].as_str().context("no manifest_path")?;
    Ok(Path::new(manifest).parent().map(Path::to_path_buf))
}

fn copy(from: &Path, to: &Path) -> Result<()> {
    for entry in walkdir::WalkDir::new(from) {
        let entry = entry?;
        let target = to.join(entry.path().strip_prefix(from)?);
        if entry.file_type().is_dir() {
            std::fs::create_dir_all(&target)?;
        } else {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}
