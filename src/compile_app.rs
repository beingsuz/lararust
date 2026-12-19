use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

use crate::{php, phpx};

const TRACE_PHP: &str = r#"<?php
[$script, $app, $uris] = $argv;
define('LARAVEL_START', microtime(true));
require $app . '/vendor/autoload.php';
$application = require $app . '/bootstrap/app.php';
$kernel = $application->make(Illuminate\Contracts\Http\Kernel::class);
foreach (json_decode($uris, true) as $uri) {
    $request = Illuminate\Http\Request::create($uri, 'GET');
    try {
        $response = $kernel->handle($request);
        $kernel->terminate($request, $response);
    } catch (Throwable $e) {
    }
}
echo "\n__LARARUST__" . json_encode(get_included_files());
"#;

const CHUNK_BYTES: usize = 800_000;

fn generated_size(file: &phpx::FileOut) -> usize {
    file.classes.iter().map(|c| c.rust.len()).sum::<usize>() + file.main.as_ref().map_or(0, String::len)
}

fn chunk_by_size(translated: &[(String, phpx::FileOut)]) -> Vec<&[(String, phpx::FileOut)]> {
    let mut chunks = Vec::new();
    let mut start = 0;
    let mut size = 0;
    for (index, (_, file)) in translated.iter().enumerate() {
        let next = generated_size(file);
        if index > start && size + next > CHUNK_BYTES {
            chunks.push(&translated[start..index]);
            start = index;
            size = 0;
        }
        size += next;
    }
    chunks.push(&translated[start..]);
    chunks
}

const MAIN_RS: &str = include_str!("../assets/app_main.rs");

pub struct Built {
    pub files: usize,
    pub packages: usize,
    pub unsupported: usize,
}

fn trace(php_app: &Path, uris: &[String]) -> Result<Vec<PathBuf>> {
    let script = std::env::temp_dir().join(format!("lararust-trace-{}.php", std::process::id()));
    std::fs::write(&script, TRACE_PHP)?;
    let database = std::env::temp_dir().join(format!("lararust-trace-{}.sqlite", std::process::id()));
    php::fresh_database(php_app, &database, true)?;
    let output = php::command(php_app, &database)
        .arg(&script)
        .arg(php_app)
        .arg(serde_json::to_string(uris)?)
        .output()?;
    let _ = std::fs::remove_file(&script);
    let text = String::from_utf8_lossy(&output.stdout);
    let payload = text
        .rsplit_once("__LARARUST__")
        .map(|(_, p)| p.trim())
        .with_context(|| format!("trace failed:\n{}", String::from_utf8_lossy(&output.stderr)))?;
    let files: Vec<String> = serde_json::from_str(payload)?;
    Ok(files.into_iter().map(PathBuf::from).collect())
}

const AUTOLOAD_PHP: &str = r#"<?php
$dir = $argv[1] . '/vendor/composer/';
echo "\n__LARARUST__" . json_encode([
    'psr4' => require $dir . 'autoload_psr4.php',
    'psr0' => require $dir . 'autoload_namespaces.php',
    'classmap' => require $dir . 'autoload_classmap.php',
    'files' => file_exists($dir . 'autoload_files.php') ? array_values(require $dir . 'autoload_files.php') : [],
]);
"#;

struct Autoload {
    files: Vec<PathBuf>,
    psr4: Vec<(String, Vec<PathBuf>)>,
    psr0: Vec<(String, Vec<PathBuf>)>,
    classmap: BTreeMap<String, PathBuf>,
}

impl Autoload {
    fn load(php_app: &Path) -> Result<Self> {
        let script = std::env::temp_dir().join(format!("lararust-autoload-{}.php", std::process::id()));
        std::fs::write(&script, AUTOLOAD_PHP)?;
        let output = Command::new(php::php_binary()).arg(&script).arg(php_app).current_dir(php_app).output()?;
        let _ = std::fs::remove_file(&script);
        let text = String::from_utf8_lossy(&output.stdout);
        let payload = text.rsplit_once("__LARARUST__").map(|(_, p)| p.trim()).context("autoload maps unreadable")?;
        let maps: serde_json::Value = serde_json::from_str(payload)?;
        let prefixes = |key: &str| -> Vec<(String, Vec<PathBuf>)> {
            let mut out: Vec<(String, Vec<PathBuf>)> = maps[key]
                .as_object()
                .map(|m| {
                    m.iter()
                        .map(|(prefix, dirs)| {
                            let dirs = dirs.as_array().map(|d| d.iter().filter_map(|x| x.as_str()).map(PathBuf::from).collect()).unwrap_or_default();
                            (prefix.to_ascii_lowercase(), dirs)
                        })
                        .collect()
                })
                .unwrap_or_default();
            out.sort_by_key(|(prefix, _)| std::cmp::Reverse(prefix.len()));
            out
        };
        let classmap = maps["classmap"]
            .as_object()
            .map(|m| m.iter().filter_map(|(k, v)| Some((k.to_ascii_lowercase(), PathBuf::from(v.as_str()?)))).collect())
            .unwrap_or_default();
        let files = maps["files"].as_array().into_iter().flatten().filter_map(|f| f.as_str().map(PathBuf::from)).collect();
        Ok(Self { files, psr4: prefixes("psr4"), psr0: prefixes("psr0"), classmap })
    }

    fn locate(&self, class: &str) -> Option<PathBuf> {
        let lower = class.to_ascii_lowercase();
        if let Some(path) = self.classmap.get(&lower) {
            return Some(path.clone());
        }
        for (prefix, dirs) in &self.psr4 {
            if let Some(rest) = class.get(prefix.len()..).filter(|_| lower.starts_with(prefix.as_str())) {
                for dir in dirs {
                    let path = dir.join(format!("{}.php", rest.replace('\\', "/")));
                    if path.is_file() {
                        return Some(path);
                    }
                }
            }
        }
        for (prefix, dirs) in &self.psr0 {
            if lower.starts_with(prefix.as_str()) {
                for dir in dirs {
                    let path = dir.join(format!("{}.php", class.replace(['\\', '_'], "/")));
                    if path.is_file() {
                        return Some(path);
                    }
                }
            }
        }
        None
    }
}

pub(crate) fn dev_packages(php_app: &Path) -> Vec<PathBuf> {
    let manifest: serde_json::Value = std::fs::read(php_app.join("composer.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let installed: serde_json::Value = std::fs::read(php_app.join("vendor/composer/installed.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let mut names: BTreeSet<String> = manifest["require-dev"]
        .as_object()
        .map(|m| m.keys().filter(|k| k.contains('/')).cloned().collect())
        .unwrap_or_default();
    names.extend(installed["dev-package-names"].as_array().into_iter().flatten().filter_map(|n| n.as_str().map(str::to_owned)));
    names.into_iter().map(|name| php_app.join("vendor").join(name)).collect()
}

const DROP_DEV_PROVIDERS_PHP: &str = r#"<?php
[$script, $manifest, $dev] = $argv;
$packages = require $manifest;
$dropped = [];
foreach (json_decode($dev, true) as $name) {
    foreach ($packages[$name]['providers'] ?? [] as $provider) {
        $dropped[] = ltrim($provider, '\\');
    }
    unset($packages[$name]);
}
file_put_contents($manifest, '<?php return ' . var_export($packages, true) . ';');
$services = dirname($manifest) . '/services.php';
if (file_exists($services) && $dropped) {
    $manifest = require $services;
    $keep = fn ($provider) => !in_array(ltrim($provider, '\\'), $dropped, true);
    foreach (['providers', 'eager'] as $key) {
        $manifest[$key] = array_values(array_filter($manifest[$key] ?? [], $keep));
    }
    $manifest['deferred'] = array_filter($manifest['deferred'] ?? [], $keep);
    $manifest['when'] = array_filter($manifest['when'] ?? [], $keep, ARRAY_FILTER_USE_KEY);
    file_put_contents($services, '<?php return ' . var_export($manifest, true) . ';');
}
"#;

pub(crate) struct ManifestGuard {
    saved: Vec<(PathBuf, Vec<u8>)>,
}

impl Drop for ManifestGuard {
    fn drop(&mut self) {
        for (path, original) in &self.saved {
            let _ = std::fs::write(path, original);
        }
    }
}

pub(crate) fn drop_dev_providers(php_app: &Path, dev: &[PathBuf]) -> ManifestGuard {
    let path = php_app.join("bootstrap/cache/packages.php");
    let original = std::fs::read(&path).ok();
    let services = php_app.join("bootstrap/cache/services.php");
    let saved: Vec<(PathBuf, Vec<u8>)> = [&path, &services]
        .into_iter()
        .filter_map(|p| std::fs::read(p).ok().map(|bytes| (p.clone(), bytes)))
        .collect();
    let names: Vec<String> = dev
        .iter()
        .filter_map(|p| p.strip_prefix(php_app.join("vendor")).ok().map(|n| n.display().to_string()))
        .collect();
    if original.is_some() && !names.is_empty() {
        let script = std::env::temp_dir().join(format!("lararust-manifest-{}.php", std::process::id()));
        if std::fs::write(&script, DROP_DEV_PROVIDERS_PHP).is_ok() {
            let _ = Command::new(php::php_binary())
                .arg(&script)
                .arg(&path)
                .arg(serde_json::to_string(&names).unwrap_or_default())
                .current_dir(php_app)
                .output();
            let _ = std::fs::remove_file(&script);
        }
    }
    ManifestGuard { saved }
}

pub(crate) fn production_file(php_app: &Path, dev: &[PathBuf], path: &Path) -> bool {
    let vendor = php_app.join("vendor");
    if !path.starts_with(&vendor) {
        return true;
    }
    let relative = path.strip_prefix(&vendor).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    !dev.iter().any(|d| path.starts_with(d))
        && !relative.split('/').any(|part| matches!(part, "Testing" | "tests" | "Tests" | "test" | "Test"))
}

fn package_root(php_app: &Path, file: &Path) -> PathBuf {
    let vendor = php_app.join("vendor");
    match file.strip_prefix(&vendor) {
        Ok(rest) => {
            let parts: Vec<_> = rest.components().take(2).collect();
            if parts.len() == 2 { vendor.join(parts[0].as_os_str()).join(parts[1].as_os_str()) } else { vendor }
        }
        Err(_) => php_app.to_path_buf(),
    }
}

fn close_over_references(php_app: &Path, files: &mut BTreeSet<PathBuf>) -> Result<Vec<String>> {
    let autoload = Autoload::load(php_app)?;
    let dev = dev_packages(php_app);
    let stubbed: Vec<String> = autoload
        .files
        .iter()
        .filter_map(|file| {
            let absolute = std::path::absolute(file).ok()?;
            let normalized: PathBuf = absolute.components().fold(PathBuf::new(), |mut path, part| {
                match part {
                    std::path::Component::ParentDir => {
                        path.pop();
                    }
                    other => path.push(other),
                }
                path
            });
            dev.iter().any(|d| normalized.starts_with(d)).then(|| normalized.strip_prefix(php_app).ok().map(|r| r.display().to_string())).flatten()
        })
        .collect();
    let mut seen = BTreeSet::new();
    let mut queue: Vec<PathBuf> = files.iter().cloned().collect();
    while let Some(file) = queue.pop() {
        let source = String::from_utf8_lossy(&std::fs::read(&file).unwrap_or_default()).into_owned();
        let dir = file.parent().map(Path::to_path_buf).unwrap_or_default();
        for prefix in phpx::required_prefixes(&source) {
            let relative = prefix.trim_start_matches("__DIR__").trim_start_matches('/');
            if relative.is_empty() {
                continue;
            }
            let boundary = package_root(php_app, &file);
            let target = dir.join(relative);
            let candidates: Vec<PathBuf> = if relative.ends_with(".php") {
                vec![target]
            } else {
                let folder = if relative.ends_with('/') || target.is_dir() { target } else { target.parent().map(Path::to_path_buf).unwrap_or_default() };
                walk_shallow(&folder)
            };
            for path in candidates {
                let Ok(path) = path.canonicalize() else { continue };
                if path.starts_with(&boundary) && path.is_file() && production_file(php_app, &dev, &path) && files.insert(path.clone()) {
                    queue.push(path);
                }
            }
        }
        for class in phpx::referenced_classes(&source) {
            if !seen.insert(class.to_ascii_lowercase()) {
                continue;
            }
            if let Some(path) = autoload.locate(&class)
                && path.starts_with(php_app)
                && production_file(php_app, &dev, &path)
                && files.insert(path.clone())
            {
                queue.push(path);
            }
        }
    }
    Ok(stubbed)
}

const INLINE_LITERAL_LIMIT: usize = 16_384;

fn externalize_literals(lib: &str, src: &Path) -> Result<String> {
    const OPEN: &str = "php_rt::literal(r";
    let mut out = String::with_capacity(lib.len());
    let mut rest = lib;
    let mut count = 0;
    while let Some(at) = rest.find(OPEN) {
        out.push_str(&rest[..at]);
        let after = &rest[at + OPEN.len()..];
        let hashes = after.bytes().take_while(|b| *b == b'#').count();
        let closing = format!("\"{}", "#".repeat(hashes));
        let body_start = hashes + 1;
        let Some(body_len) = after[body_start..].find(&closing) else {
            out.push_str(&rest[at..]);
            rest = "";
            break;
        };
        let body = &after[body_start..body_start + body_len];
        let consumed = at + OPEN.len() + body_start + body_len + closing.len();
        if body.len() > INLINE_LITERAL_LIMIT {
            std::fs::create_dir_all(src.join("literals"))?;
            let name = format!("literals/{count}.json");
            write_if_changed(src.join(&name), body)?;
            let _ = write!(out, "php_rt::literal(include_str!({name:?})");
            count += 1;
        } else {
            out.push_str(&rest[at..consumed]);
        }
        rest = &rest[consumed..];
    }
    out.push_str(rest);
    Ok(out)
}

fn write_if_changed(path: impl AsRef<Path>, content: impl AsRef<[u8]>) -> Result<()> {
    let path = path.as_ref();
    let content = content.as_ref();
    if std::fs::read(path).is_ok_and(|existing| existing == content) {
        return Ok(());
    }
    std::fs::write(path, content)?;
    Ok(())
}

fn walk_shallow(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| p.is_file() && p.extension().is_some_and(|e| e == "php"))
                .collect()
        })
        .unwrap_or_default()
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    walkdir::WalkDir::new(dir)
        .into_iter()
        .filter_map(Result::ok)
        .map(|e| e.into_path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e == "php"))
        .collect()
}

fn package_of(relative: &str) -> String {
    let parts: Vec<&str> = relative.split('/').collect();
    match parts.as_slice() {
        ["vendor", vendor, package, ..] => format!("{vendor}/{package}"),
        _ => "app".to_owned(),
    }
}

const SNAPSHOT_PATCHES: &[(&str, &str, &str)] = &[
    (
        "vendor/symfony/html-sanitizer/HtmlSanitizer.php",
        "(\\PHP_VERSION_ID < 80400 ? new MastermindsParser() : new NativeParser())",
        "new MastermindsParser()",
    ),
    (
        "vendor/laravel/framework/src/Illuminate/View/Compilers/Compiler.php",
        "if (! $this->shouldCheckTimestamps) {",
        "if (true) {",
    ),
];

fn crate_name(package: &str) -> String {
    format!("phpapp-{}", package.replace(['/', '.', '_'], "-").to_ascii_lowercase())
}

pub fn run(php_app: &Path, out: &Path, uris: &[String], runtime_crates: &Path) -> Result<Built> {
    let php_app = php_app.canonicalize()?;
    println!("Generating Laravel's caches in PHP");
    for command in ["config:clear", "package:discover", "view:cache", "icons:cache"] {
        let _ = Command::new(php::php_binary()).arg("artisan").arg(command).current_dir(&php_app).output();
    }
    let dev = dev_packages(&php_app);
    let _manifest = drop_dev_providers(&php_app, &dev);
    println!("Tracing the files real requests load");
    let traced = trace(&php_app, uris);
    let _ = Command::new(php::php_binary()).arg("artisan").arg("config:clear").current_dir(&php_app).output();
    let traced = traced?;
    let mut files: BTreeSet<PathBuf> = traced.into_iter().filter(|p| p.starts_with(&php_app) && !dev.iter().any(|d| p.starts_with(d))).collect();
    for dir in ["app", "config", "routes", "bootstrap", "lang", "extensions", "storage/framework/views", "themes"] {
        let root = php_app.join(dir);
        files.extend(walk(&root).into_iter().filter(|p| !p.to_string_lossy().ends_with(".blade.php")));
    }
    files.insert(php_app.join("public/index.php"));
    files.insert(php_app.join("artisan"));
    files.retain(|p| p.exists());
    let before = files.len();
    let unused_maps = ["autoload_classmap.php", "autoload_namespaces.php", "autoload_psr4.php", "autoload_files.php"];
    let stubbed = close_over_references(&php_app, &mut files)?;
    files.retain(|p| !(p.parent().is_some_and(|d| d.ends_with("vendor/composer")) && p.file_name().is_some_and(|n| unused_maps.iter().any(|m| n == *m))));
    println!("Added {} files reachable through class references", files.len() - before);
    let mut traits = phpx::Traits::new();
    let mut ref_methods = BTreeSet::new();
    for file in &files {
        let source = String::from_utf8_lossy(&std::fs::read(file).unwrap_or_default()).into_owned();
        let relative = file.strip_prefix(&php_app).map(|p| p.display().to_string()).unwrap_or_default();
        phpx::collect_traits_from(&source, &relative, &mut traits);
        phpx::collect_ref_methods(&source, &mut ref_methods);
    }
    let ref_methods = std::sync::Arc::new(ref_methods);
    let mut packages: BTreeMap<String, Vec<(String, phpx::FileOut)>> = BTreeMap::new();
    let mut unsupported = 0;
    for file in &files {
        let relative = file.strip_prefix(&php_app)?.display().to_string();
        let mut source = String::from_utf8_lossy(&std::fs::read(file)?).into_owned();
        if source.starts_with("#!") {
            let end = source.find('\n').unwrap_or(source.len());
            source.replace_range(..end, "");
        }
        for (path, from, to) in SNAPSHOT_PATCHES {
            if relative == *path {
                if !source.contains(from) {
                    eprintln!("{relative}: snapshot patch no longer applies");
                }
                source = source.replacen(from, to, 1);
            }
        }
        let options = phpx::Options {
            host: "__host".into(),
            file_id: relative.clone(),
            traits: traits.clone(),
            runtime_requires: true,
            ref_methods: ref_methods.clone(),
        };
        let translated = phpx::translate(&source, &options);
        unsupported += translated.unsupported.len();
        for item in &translated.unsupported {
            eprintln!("{relative}: {item}");
        }
        packages.entry(package_of(&relative)).or_default().push((relative, translated));
    }
    if packages.is_empty() {
        bail!("no PHP files found");
    }
    let out = std::path::absolute(out)?;
    let crates = std::path::absolute(runtime_crates)?;
    std::fs::create_dir_all(out.join("packages"))?;
    let mut members = Vec::new();
    let mut dependencies = String::new();
    let mut registrations = String::new();
    for path in &stubbed {
        let _ = writeln!(registrations, "    paymenter_ext::classes::register_file({path:?}, paymenter_ext::classes::declarations_only);");
    }
    for (package, translated) in &packages {
        let chunks = chunk_by_size(translated);
        for (index, chunk) in chunks.iter().enumerate() {
            let base = crate_name(package);
            let name = if chunks.len() == 1 { base } else { format!("{base}-part{index}") };
            write_package(&out.join("packages").join(&name), &name, chunk, &crates)?;
            members.push(format!("\"packages/{name}\""));
            let _ = writeln!(dependencies, "{name} = {{ path = \"packages/{name}\" }}");
            let _ = writeln!(registrations, "    {}::register();", name.replace('-', "_"));
        }
    }
    std::fs::create_dir_all(out.join("src"))?;
    write_if_changed(
        out.join("Cargo.toml"),
        format!(
            "[package]\nname = \"php-app\"\nversion = \"0.1.0\"\nedition = \"2024\"\npublish = false\n\n[workspace]\nmembers = [\".\", {}]\n\n[dependencies]\nphp-rt = {{ path = {:?} }}\npaymenter-ext = {{ path = {:?} }}\nphp-pdo = {{ path = {:?} }}\ntiny_http = \"0.12\"\ntokio = {{ version = \"1\", features = [\"rt\"] }}\n{dependencies}\n[profile.dev]\ndebug = 0\n\n[profile.release]\nopt-level = \"s\"\nlto = \"thin\"\ncodegen-units = 16\nstrip = true\ndebug = 0\nincremental = false\n\n[profile.profiling]\ninherits = \"release\"\nstrip = false\ndebug = \"line-tables-only\"\n",
            members.join(", "),
            crates.join("php-rt").display().to_string(),
            crates.join("paymenter-ext").display().to_string(),
            crates.join("php-pdo").display().to_string()
        ),
    )?;
    write_if_changed(
        out.join("src/main.rs"),
        MAIN_RS.replace("__REGISTER__", &registrations).replace("__ROOT__", &php_app.display().to_string()),
    )?;
    Ok(Built { files: files.len(), packages: packages.len(), unsupported })
}

fn write_package(dir: &Path, name: &str, translated: &[(String, phpx::FileOut)], crates: &Path) -> Result<()> {
    std::fs::create_dir_all(dir.join("src"))?;
    write_if_changed(
        dir.join("Cargo.toml"),
        format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\npublish = false\n\n[dependencies]\nphp-rt = {{ path = {:?} }}\npaymenter-ext = {{ path = {:?} }}\n",
            crates.join("php-rt").display().to_string(),
            crates.join("paymenter-ext").display().to_string()
        ),
    )?;
    let mut lib = String::from(
        "#![allow(unused_mut, unused_variables, unused_assignments, unreachable_code, unused_braces, unused_parens, non_snake_case, non_camel_case_types, non_upper_case_globals, unused_labels, text_direction_codepoint_in_literal, dead_code, unused_imports, clippy::all)]\nuse paymenter_ext::host as __host;\n\n",
    );
    let mut register = String::from("pub fn register() {\n");
    for (relative, file) in translated {
        let module = format!("f_{}", phpx::rust_ident(relative));
        let _ = writeln!(lib, "pub mod {module} {{\nuse super::__host;\n");
        for class in &file.classes {
            lib.push_str(&class.rust);
            let _ = writeln!(register, "    {module}::{}::register();", class.rust_name.clone());
        }
        if let Some(main) = &file.main {
            lib.push_str(main);
            let _ = writeln!(
                register,
                "    paymenter_ext::classes::register_file({relative:?}, {module}::file_{});",
                phpx::rust_ident(relative)
            );
        } else {
            let _ = writeln!(register, "    paymenter_ext::classes::register_file({relative:?}, paymenter_ext::classes::declarations_only);");
        }
        for (qualified, ident, mask) in &file.ref_functions {
            let _ = writeln!(register, "    paymenter_ext::classes::register_function_refs({qualified:?}, {module}::{ident}, &[{mask}]);");
        }
        for (qualified, ident) in &file.functions {
            let _ = writeln!(register, "    paymenter_ext::classes::register_function({qualified:?}, {module}::{ident});");
            let _ = writeln!(register, "    {module}::{ident}_meta();");
        }
        lib.push_str("}\n\n");
    }
    register.push_str("}\n");
    lib.push_str(&register);
    let lib = externalize_literals(&lib, &dir.join("src"))?;
    write_if_changed(dir.join("src/lib.rs"), lib)?;
    Ok(())
}

pub fn build(out: &Path) -> Result<()> {
    let status = Command::new("cargo")
        .args(["build", "--release", "--jobs", "4"])
        .current_dir(out)
        .status()?;
    if !status.success() {
        bail!("the compiled app does not build");
    }
    Ok(())
}
