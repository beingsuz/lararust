use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

const MAX_FILES: usize = 5_000;
const MAX_BYTES: u64 = 200 * 1024 * 1024;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ExtensionStatus {
    pub kind: String,
    pub crate_name: String,
    pub runs: String,
    pub unsupported: usize,
    pub gate: Option<String>,
}

pub type Registry = BTreeMap<String, ExtensionStatus>;

fn extract(zip_path: &Path, into: &Path) -> Result<()> {
    if zip_path.extension().is_none_or(|e| e != "zip") {
        bail!("Invalid file type. Only zip files are allowed.");
    }
    let mut archive = zip::ZipArchive::new(std::fs::File::open(zip_path)?).context("reading the zip")?;
    if archive.len() > MAX_FILES {
        bail!("the zip holds more than {MAX_FILES} files");
    }
    let mut total = 0u64;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let Some(relative) = entry.enclosed_name() else {
            bail!("the zip contains an unsafe path: {}", entry.name());
        };
        let target = into.join(relative);
        if entry.is_dir() {
            std::fs::create_dir_all(&target)?;
            continue;
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut bytes = Vec::new();
        let read = entry.by_ref().take(MAX_BYTES - total + 1).read_to_end(&mut bytes)? as u64;
        total += read;
        if total > MAX_BYTES {
            bail!("the zip unpacks to more than {} MiB", MAX_BYTES / 1024 / 1024);
        }
        std::fs::write(&target, bytes)?;
    }
    Ok(())
}

fn extension_root(dir: &Path) -> Result<(PathBuf, String, String)> {
    let pattern = regex::Regex::new(r"class\s+(\w+)\s+extends\s+\\?(?:App\\Classes\\Extension\\)?(Server|Gateway|Extension)\b")?;
    for entry in walkdir::WalkDir::new(dir).max_depth(3).into_iter().filter_map(Result::ok) {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "php") {
            continue;
        }
        let source = std::fs::read_to_string(path).unwrap_or_default();
        if let Some(captures) = pattern.captures(&source) {
            let class = captures[1].to_owned();
            if path.file_stem().is_some_and(|s| s == class.as_str()) {
                let kind = match &captures[2] {
                    "Server" => "Server",
                    "Gateway" => "Gateway",
                    _ => "Other",
                };
                let root = path.parent().unwrap_or(dir).to_path_buf();
                return Ok((root, class, kind.to_owned()));
            }
        }
    }
    bail!("Extension class not found: no PHP file declares a class extending Server, Gateway or Extension")
}

fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    if to.exists() {
        std::fs::remove_dir_all(to)?;
    }
    for entry in walkdir::WalkDir::new(from).into_iter().filter_map(Result::ok) {
        let relative = entry.path().strip_prefix(from)?;
        let target = to.join(relative);
        if entry.file_type().is_dir() {
            std::fs::create_dir_all(&target)?;
        } else if entry.file_type().is_file() {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

fn folder(kind: &str) -> &'static str {
    match kind {
        "Server" => "Servers",
        "Gateway" => "Gateways",
        _ => "Others",
    }
}

pub fn load(rust_app: &Path) -> Result<Registry> {
    let path = rust_app.join(".lararust/extensions.json");
    if !path.exists() {
        return Ok(Registry::new());
    }
    Ok(serde_json::from_str(&std::fs::read_to_string(path)?)?)
}

fn save(rust_app: &Path, registry: &Registry) -> Result<()> {
    std::fs::create_dir_all(rust_app.join(".lararust"))?;
    std::fs::write(rust_app.join(".lararust/extensions.json"), serde_json::to_string_pretty(registry)?)?;
    Ok(())
}

fn write_registry_crate(rust_app: &Path, registry: &Registry, runtime_crates: &Path) -> Result<()> {
    let dir = rust_app.join("extensions/registry");
    std::fs::create_dir_all(dir.join("src"))?;
    let mut dependencies = format!(
        "paymenter-ext = {{ path = {:?} }}\n",
        std::path::absolute(runtime_crates.join("paymenter-ext"))?.display().to_string()
    );
    let mut body = String::from("pub fn register_all() {\n");
    let mut natives = Vec::new();
    for (name, status) in registry.iter().filter(|(_, s)| s.runs != "failed") {
        let path = std::path::absolute(rust_app.join("extensions").join(folder(&status.kind)).join(name))?;
        let _ = writeln!(dependencies, "{} = {{ path = {:?} }}", status.crate_name, path.display().to_string());
        let _ = writeln!(body, "    {}::register();", status.crate_name.replace('-', "_"));
        natives.push(format!("({:?}, {:?}, {:?})", name, status.kind, status.runs));
    }
    body.push_str("}\n\n");
    let _ = writeln!(body, "pub const EXTENSIONS: &[(&str, &str, &str)] = &[{}];", natives.join(", "));
    std::fs::write(
        dir.join("Cargo.toml"),
        format!("[package]\nname = \"extension-registry\"\nversion = \"0.1.0\"\nedition = \"2024\"\npublish = false\n\n[workspace]\n\n[dependencies]\n{dependencies}"),
    )?;
    std::fs::write(dir.join("src/lib.rs"), body)?;
    Ok(())
}

pub fn store(rust_app: &Path, registry: &Registry, runtime_crates: &Path) -> Result<()> {
    save(rust_app, registry)?;
    write_registry_crate(rust_app, registry, runtime_crates)
}

pub struct Install {
    pub name: String,
    pub status: ExtensionStatus,
}

pub fn install(zip_path: &Path, php_app: &Path, rust_app: &Path, runtime_crates: &Path) -> Result<Install> {
    let scratch = std::env::temp_dir().join(format!("lararust-upload-{}", std::process::id()));
    if scratch.exists() {
        std::fs::remove_dir_all(&scratch)?;
    }
    std::fs::create_dir_all(&scratch)?;
    let result = install_from(&scratch, zip_path, php_app, rust_app, runtime_crates);
    let _ = std::fs::remove_dir_all(&scratch);
    result
}

fn install_from(scratch: &Path, zip_path: &Path, php_app: &Path, rust_app: &Path, runtime_crates: &Path) -> Result<Install> {
    extract(zip_path, scratch)?;
    let (root, name, kind) = extension_root(scratch)?;
    let php_target = php_app.join("extensions").join(folder(&kind)).join(&name);
    copy_tree(&root, &php_target)?;
    println!("Installed the PHP original at {}", php_target.display());
    let crate_dir = rust_app.join("extensions").join(folder(&kind)).join(&name);
    let report = crate::ext::convert(&php_target, &crate_dir, runtime_crates)?;
    let mut status = ExtensionStatus {
        kind: kind.clone(),
        crate_name: report.crate_name.clone(),
        runs: "php".into(),
        unsupported: report.unsupported.len(),
        gate: None,
    };
    println!("Converted to {} ({} unsupported constructs)", crate_dir.display(), status.unsupported);
    let check = Command::new("cargo")
        .args(["check", "--quiet"])
        .current_dir(&crate_dir)
        .output()
        .context("running cargo check on the converted extension")?;
    if !check.status.success() {
        status.runs = "failed".into();
        status.gate = Some(format!("does not compile:\n{}", String::from_utf8_lossy(&check.stderr)));
    } else if let Some(scenario) = [php_target.join("lararust.scenario.json"), crate_dir.join("lararust.scenario.json")]
        .into_iter()
        .find(|p| p.exists())
    {
        match crate::ext_gate::run(php_app, &crate_dir, &scenario, runtime_crates) {
            Ok(outcome) if outcome.failed == 0 => {
                status.runs = "native".into();
                status.gate = Some(format!("{} of {} calls match", outcome.passed, outcome.passed));
            }
            Ok(outcome) => {
                status.gate = Some(format!("{} of {} calls differ", outcome.failed, outcome.passed + outcome.failed));
            }
            Err(error) => status.gate = Some(format!("gate error: {error:#}")),
        }
    } else {
        let gated = crate::ext_scenario::generate(php_app, &crate_dir, &kind, &report.class, &report.methods)
            .and_then(|scenario| crate::ext_gate::run(php_app, &crate_dir, &scenario, runtime_crates));
        match gated {
            Ok(outcome) if outcome.failed == 0 && outcome.passed > 0 => {
                status.runs = "php-shadow".into();
                status.gate = Some(format!(
                    "auto scenario: {} of {} calls match; runs in PHP recording production calls until `lararust ext-shadow {} --php-app {} --promote-after N` passes",
                    outcome.passed,
                    outcome.passed,
                    crate_dir.display(),
                    php_app.display()
                ));
                if let Err(error) = crate::ext_shadow::watch(php_app, &name) {
                    status.gate = Some(format!("{}; recorder not installed: {error:#}", status.gate.unwrap_or_default()));
                }
            }
            Ok(outcome) => {
                status.gate = Some(format!(
                    "auto scenario: {} of {} calls differ; runs in PHP",
                    outcome.failed,
                    outcome.passed + outcome.failed
                ));
            }
            Err(error) => status.gate = Some(format!("auto scenario failed to run: {error:#}")),
        }
    }
    let mut registry = load(rust_app)?;
    registry.insert(name.clone(), status.clone());
    store(rust_app, &registry, runtime_crates)?;
    integrate(rust_app, runtime_crates)?;
    Ok(Install { name, status })
}

const RUNTIME_RS: &str = include_str!("../assets/extension_runtime.rs");

pub fn integrate(rust_app: &Path, runtime_crates: &Path) -> Result<()> {
    let lararust = rust_app.join(".lararust");
    let models = lararust.join("models.json");
    if !models.exists() {
        let probe: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(lararust.join("probe.json"))?)?;
        std::fs::write(&models, serde_json::to_string(&probe["models"])?)?;
    }
    std::fs::write(rust_app.join("src/extension_runtime.rs"), RUNTIME_RS)?;
    let crates = std::path::absolute(runtime_crates)?;
    let cargo_path = rust_app.join("Cargo.toml");
    let mut cargo = std::fs::read_to_string(&cargo_path)?;
    let wanted = [
        ("paymenter-ext", crates.join("paymenter-ext")),
        ("extension-registry", std::path::absolute(rust_app.join("extensions/registry"))?),
    ];
    for (name, path) in wanted {
        if !cargo.contains(&format!("\n{name} = ")) {
            cargo = cargo.replacen(
                "[dependencies]\n",
                &format!("[dependencies]\n{name} = {{ path = {:?} }}\n", path.display().to_string()),
                1,
            );
        }
    }
    if !cargo.contains("\nserde_json = ") {
        cargo = cargo.replacen("[dependencies]\n", "[dependencies]\nserde_json = \"1\"\n", 1);
    }
    std::fs::write(&cargo_path, cargo)?;
    let lib_path = rust_app.join("src/lib.rs");
    let lib = std::fs::read_to_string(&lib_path)?;
    if !lib.contains("mod extension_runtime;") {
        std::fs::write(&lib_path, format!("pub mod extension_runtime;\n{lib}"))?;
    }
    let app_path = rust_app.join("src/app.rs");
    let app = std::fs::read_to_string(&app_path)?;
    if !app.contains("extension_runtime::boot()") {
        let patched = app.replacen(
            "pub fn configure() -> ApplicationBuilder {\n",
            "pub fn configure() -> ApplicationBuilder {\n    crate::extension_runtime::boot();\n",
            1,
        );
        std::fs::write(&app_path, patched)?;
    }
    Ok(())
}
