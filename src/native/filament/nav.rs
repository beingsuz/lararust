use std::path::{Path, PathBuf};

use super::super::ast::{self, Class};
use super::chain;
use super::resource::{model_label, plural};
use crate::naming::snake;

pub enum Gate {
    Page(super::meta::Meta),
    Resource(String, super::meta::Meta),
    Cluster(super::meta::Meta, Vec<(Option<String>, super::meta::Meta)>),
}

pub struct Item {
    pub gate: Gate,
    pub badge_color: String,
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

fn item(php_app: &Path, class: &Class, label: String, path: String, gate: Gate, nav: &mut Navigation) -> Option<Item> {
    if chain::prop(class, "cluster").is_some() {
        return None;
    }
    if class.methods.iter().any(|m| matches!(m.name.as_str(), "getNavigationLabel" | "getNavigationGroup")) {
        nav.notes.push(format!("{} computes its navigation label or group at run time; the native sidebar shows its static entry", class.name));
    }
    let badge_color = match &gate {
        Gate::Page(meta) | Gate::Resource(_, meta) | Gate::Cluster(meta, _) => meta.badge_color.clone().unwrap_or_else(|| "primary".into()),
    };
    let icon_name = chain::prop_str(class, "navigationIcon").unwrap_or_default();
    let active_name = chain::prop_str(class, "activeNavigationIcon").unwrap_or_else(|| icon_name.clone());
    let icon = svg(php_app, &icon_name).unwrap_or_default();
    let active_icon = svg(php_app, &active_name).unwrap_or_else(|| icon.clone());
    Some(Item {
        gate,
        badge_color,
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
            Some("BaseDashboard" | "Dashboard") if class.name == "Dashboard" => ("Dashboard".to_owned(), String::new()),
            _ => (
                chain::prop_str(&class, "title").unwrap_or_else(|| headline(&class.name)),
                format!("/{}", chain::prop_str(&class, "slug").unwrap_or_else(|| snake(&class.name).replace('_', "-"))),
            ),
        };
        pages.push((class, label, path));
    }
    for class in classes(&admin.join("Clusters")) {
        let base = class.name.strip_suffix("Cluster").unwrap_or(&class.name).to_owned();
        let label = headline(&class.name);
        let path = format!("/{}", chain::prop_str(&class, "slug").unwrap_or_else(|| snake(&base).replace('_', "-")));
        pages.push((class, label, path));
    }
    let meta_of = |class: &Class, model: &str, nav: &mut Navigation| match super::meta::navigation(class, model) {
        Ok(meta) => Some(meta),
        Err(gap) => {
            nav.notes.push(format!("{}: {}; its navigation entry is left out of the native sidebar", class.name, gap.detail()));
            None
        }
    };
    for (class, label, path) in &pages {
        let gate = if class.extends.as_deref().map(chain::short) == Some("Cluster") {
            let mut members = Vec::new();
            for (_, member, _) in resources {
                if chain::prop_class(member, "cluster").as_deref() == Some(class.name.as_str())
                    && let Some(model) = chain::prop_class(member, "model")
                    && let Some(meta) = meta_of(member, &model, &mut nav)
                {
                    members.push((Some(model), meta));
                }
            }
            for (page, _, _) in &pages {
                if chain::prop_class(page, "cluster").as_deref() == Some(class.name.as_str())
                    && let Some(meta) = meta_of(page, "", &mut nav)
                {
                    members.push((None, meta));
                }
            }
            let Some(meta) = meta_of(class, "", &mut nav) else { continue };
            Gate::Cluster(meta, members)
        } else {
            let Some(meta) = meta_of(class, "", &mut nav) else { continue };
            Gate::Page(meta)
        };
        if let Some(item) = item(php_app, class, label.clone(), path.clone(), gate, &mut nav) {
            nav.items.push(item);
        }
    }
    let mut sorted: Vec<&(PathBuf, Class, usize)> = resources.iter().collect();
    sorted.sort_by(|a, b| a.1.name.cmp(&b.1.name));
    for (_, class, _) in sorted {
        let Some(model) = chain::prop_class(class, "model") else { continue };
        let label = resource_label(class, &model);
        let slug = resource_slug(class);
        let Some(meta) = meta_of(class, &model, &mut nav) else { continue };
        let title = plural(&label).split(' ').map(chain::ucfirst).collect::<Vec<_>>().join(" ");
        if let Some(item) = item(php_app, class, title, format!("/{slug}"), Gate::Resource(model, meta), &mut nav) {
            nav.items.push(item);
        }
    }
    nav
}

pub fn resource_label(class: &Class, model: &str) -> String {
    chain::prop_str(class, "label").or_else(|| chain::prop_str(class, "modelLabel")).unwrap_or_else(|| model_label(model))
}

pub fn resource_slug(class: &Class) -> String {
    chain::prop_str(class, "slug").unwrap_or_else(|| plural(&snake(class.name.strip_suffix("Resource").unwrap_or(&class.name)).replace('_', "-")))
}

pub fn models(resources: &[(PathBuf, Class, usize)]) -> Vec<String> {
    let mut out: Vec<String> = resources.iter().filter_map(|(_, class, _)| chain::prop_class(class, "model")).collect();
    out.sort();
    out.dedup();
    out
}
