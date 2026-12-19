use std::sync::OnceLock;

use hmac::{Hmac, KeyInit, Mac};
use livewire::Cx;
use serde::Serialize;
use serde_json::Value;
use sha2::Sha256;

pub struct Panel {
    pub id: &'static str,
    pub path: &'static str,
    pub brand: &'static str,
    pub theme_css: &'static str,
    pub livewire_version: &'static str,
    pub update_uri: &'static str,
    pub groups: &'static [&'static str],
    pub navigation: &'static [NavItem],
}

pub struct NavItem {
    pub label: &'static str,
    pub group: &'static str,
    pub icon: &'static str,
    pub active_icon: &'static str,
    pub sort: i64,
    pub path: &'static str,
    pub badge_color: &'static str,
}

#[derive(Debug, Clone)]
pub struct NavState {
    pub visible: bool,
    pub badge: Option<String>,
}

#[derive(Serialize)]
pub struct NavGroup {
    pub label: &'static str,
    pub id: String,
    pub active: bool,
    pub items: Vec<NavLink>,
}

#[derive(Serialize)]
pub struct NavLink {
    pub label: &'static str,
    pub url: String,
    pub icon: String,
    pub active: bool,
    pub badge: Option<String>,
    pub badge_color: &'static str,
}

static KEY: OnceLock<String> = OnceLock::new();

pub fn set_key(key: String) {
    let _ = KEY.set(key);
}

pub fn livewire_script(panel: &Panel) -> String {
    let prefix = laravel::url::to(&livewire::endpoint_prefix(KEY.get().map_or("", String::as_str)));
    let csrf = laravel::session::csrf_token().unwrap_or_default();
    format!(
        "<script src=\"{prefix}/livewire.min.js?id={}\"   data-csrf=\"{csrf}\" data-module-url=\"{prefix}\" data-update-uri=\"{}\" data-navigate-once=\"true\"></script>",
        panel.livewire_version,
        laravel::url::to(panel.update_uri)
    )
}

fn segments(parts: &[&str]) -> String {
    parts.iter().map(|part| format!("{}:{part}", part.len())).collect()
}

pub fn context_hash(kind: &str, parts: &[&str]) -> String {
    let mut all = vec!["filament-livewire-context", "v1", kind];
    all.extend_from_slice(parts);
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(KEY.get().map_or(&b""[..], |k| k.as_bytes())).expect("hmac takes any key length");
    mac.update(segments(&all).as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

impl Panel {
    pub fn memo(&self, cx: &mut Cx<'_>) {
        cx.memo("filamentPanel", Value::String(context_hash("panel", &[self.id])));
        cx.memo("filamentTenant", Value::Bool(false));
        cx.memo("filamentConfiguration", Value::String(context_hash("configuration", &["null", "", "null", ""])));
    }

    pub fn url(&self, path: &str) -> String {
        laravel::url::to(path)
    }

    pub fn groups(&self, active: &str, states: &[NavState]) -> Vec<NavGroup> {
        let state = |item: &NavItem| self.navigation.iter().position(|i| std::ptr::eq(i, item)).and_then(|index| states.get(index));
        let visible = |item: &NavItem| state(item).is_none_or(|s| s.visible);
        let mut labels: Vec<&'static str> = vec![""];
        labels.extend(self.groups.iter().copied());
        for item in self.navigation {
            if !labels.contains(&item.group) {
                labels.push(item.group);
            }
        }
        labels
            .into_iter()
            .filter_map(|label| {
                let mut items: Vec<&NavItem> = self.navigation.iter().filter(|i| i.group == label && visible(i)).collect();
                if items.is_empty() {
                    return None;
                }
                items.sort_by_key(|i| i.sort);
                let links: Vec<NavLink> = items
                    .into_iter()
                    .map(|item| {
                        let is_active = active == item.path || active.starts_with(&format!("{}/", item.path)) && item.path != self.path;
                        let svg = if is_active { item.active_icon } else { item.icon };
                        let badge = state(item).and_then(|s| s.badge.clone());
                        NavLink { label: item.label, url: self.url(item.path), icon: icon(svg, "fi-sidebar-item-icon fi-icon fi-size-lg"), active: is_active, badge, badge_color: item.badge_color }
                    })
                    .collect();
                Some(NavGroup {
                    label,
                    id: format!("fi-sidebar-group-items-{}-{}", slug(label), &format!("{:x}", md5::compute(label))[..8]),
                    active: links.iter().any(|l| l.active),
                    items: links,
                })
            })
            .collect()
    }
}

pub fn icon(svg: &str, class: &str) -> String {
    svg.replacen("<svg", &format!("<svg class=\"{class}\""), 1)
}

pub fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_match_filament() {
        set_key("base64:Bnv7QYCLQnFxyVXh7GHbo29iPUhp6CKe/0iHtZdfyJA=".into());
        assert_eq!(context_hash("panel", &["admin"]), "58cbefc668d469d11ecd7bb9ab8547f4355d2c0626b6737d0e13e22c595e85dc");
        assert_eq!(context_hash("configuration", &["null", "", "null", ""]), "38c09fb5382528605d058b4151f892d39793b436947e95c672ebc9b0b8720b90");
        assert_eq!(&format!("{:x}", md5::compute("Administration"))[..8], "7258e725");
    }
}
