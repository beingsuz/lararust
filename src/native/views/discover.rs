use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use super::super::ast::{self, Arg, Expr};
use super::component::Library;
use super::{convert, mail};

pub struct Discovered {
    pub lib: Library,
    pub kinds: BTreeMap<String, String>,
}

pub fn discover(php_app: &Path) -> Discovered {
    let mut lib = Library::default();
    let mut kinds = BTreeMap::new();
    let livewire = livewire_views(php_app);
    for base in [php_app.join("resources/views"), php_app.join("themes/default/views")] {
        let mut files = Vec::new();
        collect(&base, &mut files);
        for file in files {
            let rel = file.strip_prefix(&base).unwrap_or(&file).to_string_lossy().replace('\\', "/");
            let view = rel.trim_end_matches(".blade.php").replace('/', ".");
            let kind = if livewire.contains(&view) {
                "Livewire view"
            } else if view.starts_with("admin.") || view == "components.admin-footer" || view == "components.extension-card" {
                "Filament view"
            } else if view.starts_with("components.mail.") {
                "mail"
            } else if view.starts_with("layouts.") {
                "layout"
            } else if view.starts_with("components.") {
                "anonymous component"
            } else {
                "page"
            };
            kinds.insert(view.clone(), kind.to_owned());
            lib.files.insert(view, file);
        }
    }
    let mut ext = Vec::new();
    collect(&php_app.join("extensions"), &mut ext);
    for file in ext {
        let path = file.to_string_lossy().replace('\\', "/");
        let Some((ext_dir, rel)) = path.split_once("/resources/views/") else { continue };
        let name = ext_dir.rsplit('/').next().unwrap_or_default().to_lowercase();
        let view = format!("{name}::{}", rel.trim_end_matches(".blade.php").replace('/', "."));
        let kind = if ext_dir.contains("/Gateways/") { "extension view" } else { "extension Livewire view" };
        kinds.insert(view.clone(), kind.to_owned());
        lib.files.insert(view, file);
    }
    for (view, source) in mail::stored_settings(php_app) {
        kinds.insert(view.clone(), "stored mail template".into());
        lib.sources.insert(view, source);
    }
    lib.classes = class_components(php_app);
    lib.jinja = icons(php_app, &lib);
    Discovered { lib, kinds }
}

fn icons(php_app: &Path, lib: &Library) -> BTreeMap<String, String> {
    let dir = php_app.join("vendor/andreiio/blade-remix-icon/resources/svg");
    let mut out = BTreeMap::new();
    let navigation_source = std::fs::read_to_string(php_app.join("app/Classes/Navigation.php")).unwrap_or_default();
    let mut navigation = String::new();
    for (i, _) in navigation_source.match_indices("'ri-") {
        let name: String = navigation_source[i + 4..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
        for suffix in ["", "-fill", "-line"] {
            navigation.push_str(&format!("<x-ri-{name}{suffix} "));
        }
    }
    let sources = lib.files.keys().chain(lib.sources.keys()).filter_map(|view| lib.source(view)).chain(std::iter::once(navigation));
    for source in sources {
        for (i, _) in source.match_indices("<x-ri-") {
            let name: String = source[i + 6..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
            let key = format!("icons.ri.{name}");
            if out.contains_key(&key) {
                continue;
            }
            if let Ok(svg) = std::fs::read_to_string(dir.join(format!("{name}.svg"))) {
                let svg = convert::raw_text(svg.trim_end());
                out.insert(key, svg.replacen("<svg", "<svg{% if attrs %} {{ attrs|attributes_html }}{% endif %}", 1));
            }
        }
    }
    out
}

fn livewire_views(php_app: &Path) -> BTreeSet<String> {
    let mut files = Vec::new();
    mail::collect_php(&php_app.join("app/Livewire"), &mut files);
    let mut out = BTreeSet::new();
    for file in files {
        let Ok(source) = std::fs::read_to_string(&file) else { continue };
        for (i, _) in source.match_indices("view('") {
            if let Some(end) = source[i + 6..].find('\'') {
                out.insert(source[i + 6..i + 6 + end].to_owned());
            }
        }
    }
    out
}

fn class_components(php_app: &Path) -> BTreeMap<String, (String, Vec<(String, Option<Expr>)>)> {
    let mut out = BTreeMap::new();
    let mut files = Vec::new();
    mail::collect_php(&php_app.join("app/View/Components"), &mut files);
    for file in files {
        let Ok(source) = std::fs::read_to_string(&file) else { continue };
        let Some(class) = ast::parse_class(&source) else { continue };
        let Some(view) = class.methods.iter().find(|m| m.name == "render").and_then(|m| {
            m.body.iter().find_map(|s| match s {
                ast::Stmt::Return(Some(Expr::Call(f, args))) if f == "view" => match args.first() {
                    Some(Arg { value: Expr::Str(v), .. }) => Some(v.clone()),
                    _ => None,
                },
                _ => None,
            })
        }) else {
            continue;
        };
        let props = class
            .methods
            .iter()
            .find(|m| m.name == "__construct")
            .map(|m| m.params.iter().map(|p| (p.name.clone(), p.default.clone())).collect())
            .unwrap_or_default();
        let tag = crate::naming::snake(&class.name).replace('_', "-");
        out.insert(tag, (view, props));
    }
    out
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            collect(&path, out);
        } else if path.to_string_lossy().ends_with(".blade.php") {
            out.push(path);
        }
    }
}
