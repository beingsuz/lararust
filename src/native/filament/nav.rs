use std::path::{Path, PathBuf};

use super::super::ast::{self, Class};
use super::chain;
use super::resource::{model_label, plural};
use crate::naming::snake;

pub struct Item {
    pub label: String,
    pub group: String,
    pub icon: String,
    pub active_icon: String,
    pub sort: i64,
    pub path: String,
}

#[derive(Default)]
pub struct Navigation {
    pub items: Vec<Item>,
    pub notes: Vec<String>,
}

pub fn svg(php_app: &Path, name: &str) -> Option<String> {
    let vendor = php_app.join("vendor");
    let path = if let Some(icon) = name.strip_prefix("ri-") {
        vendor.join(format!("andreiio/blade-remix-icon/resources/svg/{icon}.svg"))
    } else if let Some(icon) = name.strip_prefix("heroicon-") {
        vendor.join(format!("blade-ui-kit/blade-heroicons/resources/svg/{icon}.svg"))
    } else {
        return None;
    };
    std::fs::read_to_string(path).ok().map(|s| s.trim().to_owned())
}

fn headline(name: &str) -> String {
    snake(name).split('_').map(chain::ucfirst).collect::<Vec<_>>().join(" ")
}

fn classes(dir: &Path) -> Vec<Class> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "php")).collect();
    files.sort();
    files.iter().filter_map(|p| ast::parse_class(&std::fs::read_to_string(p).ok()?)).collect()
}

fn item(php_app: &Path, class: &Class, label: String, path: String, nav: &mut Navigation) -> Option<Item> {
    if chain::prop(class, "cluster").is_some() {
        return None;
    }
    if class.methods.iter().any(|m| m.name == "shouldRegisterNavigation") {
        nav.notes.push(format!("{} decides its navigation entry at run time and is left out of the native sidebar", class.name));
        return None;
    }
    if class.methods.iter().any(|m| matches!(m.name.as_str(), "getNavigationBadge" | "getNavigationLabel" | "getNavigationGroup")) {
        nav.notes.push(format!("{} computes navigation label, group or badge at run time; the native sidebar shows its static entry without a badge", class.name));
    }
    let icon_name = chain::prop_str(class, "navigationIcon").unwrap_or_default();
    let active_name = chain::prop_str(class, "activeNavigationIcon").unwrap_or_else(|| icon_name.clone());
    let icon = svg(php_app, &icon_name).unwrap_or_default();
    let active_icon = svg(php_app, &active_name).unwrap_or_else(|| icon.clone());
    Some(Item {
        label: chain::prop_str(class, "navigationLabel").unwrap_or(label),
        group: chain::prop_str(class, "navigationGroup").unwrap_or_default(),
        icon,
        active_icon,
        sort: chain::prop_int(class, "navigationSort").unwrap_or(-1),
        path,
    })
}

pub fn collect(php_app: &Path, resources: &[(PathBuf, Class, usize)]) -> Navigation {
    let mut nav = Navigation::default();
    let admin = php_app.join("app/Admin");
    let mut pages = Vec::new();
    for class in classes(&admin.join("Pages")) {
        let (label, path) = match class.extends.as_deref().map(chain::short) {
            Some("BaseDashboard" | "Dashboard") => ("Dashboard".to_owned(), String::new()),
            _ => (
                chain::prop_str(&class, "title").unwrap_or_else(|| headline(&class.name)),
                format!("/{}", chain::prop_str(&class, "slug").unwrap_or_else(|| snake(&class.name).replace('_', "-"))),
            ),
        };
        if class.methods.iter().any(|m| m.name == "canAccess") {
            nav.notes.push(format!("page {} has canAccess(); the native sidebar shows it to every panel user", class.name));
        }
        pages.push((class, label, path));
    }
    for class in classes(&admin.join("Clusters")) {
        let base = class.name.strip_suffix("Cluster").unwrap_or(&class.name).to_owned();
        let label = headline(&class.name);
        let path = format!("/{}", chain::prop_str(&class, "slug").unwrap_or_else(|| snake(&base).replace('_', "-")));
        pages.push((class, label, path));
    }
    for (class, label, path) in &pages {
        if let Some(item) = item(php_app, class, label.clone(), path.clone(), &mut nav) {
            nav.items.push(item);
        }
    }
    let mut sorted: Vec<&(PathBuf, Class, usize)> = resources.iter().collect();
    sorted.sort_by(|a, b| a.1.name.cmp(&b.1.name));
    for (_, class, _) in sorted {
        let Some(model) = chain::prop_class(class, "model") else { continue };
        let label = model_label(&model);
        let slug = chain::prop_str(class, "slug").unwrap_or_else(|| plural(&snake(&model).replace('_', "-")));
        if let Some(item) = item(php_app, class, chain::ucfirst(&plural(&label)), format!("/{slug}"), &mut nav) {
            nav.items.push(item);
        }
    }
    nav.notes.push("navigation entries of resources are shown without evaluating their viewAny policy; PHP still enforces it on the forwarded pages".into());
    nav
}
