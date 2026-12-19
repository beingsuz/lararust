const FILES: &[(&str, &str)] = &[
    ("Cargo.toml", include_str!("../../../crates/filament-rt/Cargo.toml")),
    ("src/chrome.rs", include_str!("../../../crates/filament-rt/src/chrome.rs")),
    ("src/form/mod.rs", include_str!("../../../crates/filament-rt/src/form/mod.rs")),
    ("src/form/date_picker.rs", include_str!("../../../crates/filament-rt/src/form/date_picker.rs")),
    ("src/form/markdown_editor.rs", include_str!("../../../crates/filament-rt/src/form/markdown_editor.rs")),
    ("src/form/number.rs", include_str!("../../../crates/filament-rt/src/form/number.rs")),
    ("src/form/rules.rs", include_str!("../../../crates/filament-rt/src/form/rules.rs")),
    ("src/form/section.rs", include_str!("../../../crates/filament-rt/src/form/section.rs")),
    ("src/form/select.rs", include_str!("../../../crates/filament-rt/src/form/select.rs")),
    ("src/form/tags_input.rs", include_str!("../../../crates/filament-rt/src/form/tags_input.rs")),
    ("src/form/text_input.rs", include_str!("../../../crates/filament-rt/src/form/text_input.rs")),
    ("src/form/textarea.rs", include_str!("../../../crates/filament-rt/src/form/textarea.rs")),
    ("src/form/toggle.rs", include_str!("../../../crates/filament-rt/src/form/toggle.rs")),
    ("src/js.rs", include_str!("../../../crates/filament-rt/src/js.rs")),
    ("src/lib.rs", include_str!("../../../crates/filament-rt/src/lib.rs")),
    ("src/notify.rs", include_str!("../../../crates/filament-rt/src/notify.rs")),
    ("src/pages/list.rs", include_str!("../../../crates/filament-rt/src/pages/list.rs")),
    ("src/pages/mod.rs", include_str!("../../../crates/filament-rt/src/pages/mod.rs")),
    ("src/pages/record.rs", include_str!("../../../crates/filament-rt/src/pages/record.rs")),
    ("src/panel.rs", include_str!("../../../crates/filament-rt/src/panel.rs")),
    ("src/resource.rs", include_str!("../../../crates/filament-rt/src/resource.rs")),
    ("src/rich.rs", include_str!("../../../crates/filament-rt/src/rich.rs")),
    ("src/table.rs", include_str!("../../../crates/filament-rt/src/table.rs")),
    ("src/wire.rs", include_str!("../../../crates/filament-rt/src/wire.rs")),
];

const TEMPLATES: &[(&str, &str)] = &[
    ("action_modals.html", include_str!("../../../crates/filament-rt/templates/action_modals.html")),
    ("bulk_actions.html", include_str!("../../../crates/filament-rt/templates/bulk_actions.html")),
    ("cell.html", include_str!("../../../crates/filament-rt/templates/cell.html")),
    ("fields/helper.html", include_str!("../../../crates/filament-rt/templates/fields/helper.html")),
    ("fields/date_picker.html", include_str!("../../../crates/filament-rt/templates/fields/date_picker.html")),
    ("fields/hint.html", include_str!("../../../crates/filament-rt/templates/fields/hint.html")),
    ("fields/label.html", include_str!("../../../crates/filament-rt/templates/fields/label.html")),
    ("fields/markdown_editor.html", include_str!("../../../crates/filament-rt/templates/fields/markdown_editor.html")),
    ("fields/section.html", include_str!("../../../crates/filament-rt/templates/fields/section.html")),
    ("fields/tags_input.html", include_str!("../../../crates/filament-rt/templates/fields/tags_input.html")),
    ("fields/toggle.html", include_str!("../../../crates/filament-rt/templates/fields/toggle.html")),
    ("fields/native_select.html", include_str!("../../../crates/filament-rt/templates/fields/native_select.html")),
    ("fields/file_upload.html", include_str!("../../../crates/filament-rt/templates/fields/file_upload.html")),
    ("fields/rich_editor.html", include_str!("../../../crates/filament-rt/templates/fields/rich_editor.html")),
    ("fields/select.html", include_str!("../../../crates/filament-rt/templates/fields/select.html")),
    ("fields/placeholder.html", include_str!("../../../crates/filament-rt/templates/fields/placeholder.html")),
    ("fields/textarea.html", include_str!("../../../crates/filament-rt/templates/fields/textarea.html")),
    ("fields/text_input.html", include_str!("../../../crates/filament-rt/templates/fields/text_input.html")),
    ("form_actions.html", include_str!("../../../crates/filament-rt/templates/form_actions.html")),
    ("form_page.html", include_str!("../../../crates/filament-rt/templates/form_page.html")),
    ("global_search.html", include_str!("../../../crates/filament-rt/templates/global_search.html")),
    ("header_actions.html", include_str!("../../../crates/filament-rt/templates/header_actions.html")),
    ("icons/breadcrumb_separators.html", include_str!("../../../crates/filament-rt/templates/icons/breadcrumb_separators.html")),
    ("icons/chevron_down.html", include_str!("../../../crates/filament-rt/templates/icons/chevron_down.html")),
    ("icons/chevron_left.html", include_str!("../../../crates/filament-rt/templates/icons/chevron_left.html")),
    ("icons/chevron_right.html", include_str!("../../../crates/filament-rt/templates/icons/chevron_right.html")),
    ("icons/chevron_up.html", include_str!("../../../crates/filament-rt/templates/icons/chevron_up.html")),
    ("icons/loading.html", include_str!("../../../crates/filament-rt/templates/icons/loading.html")),
    ("icons/pencil_square.html", include_str!("../../../crates/filament-rt/templates/icons/pencil_square.html")),
    ("icons/search.html", include_str!("../../../crates/filament-rt/templates/icons/search.html")),
    ("layout.html", include_str!("../../../crates/filament-rt/templates/layout.html")),
    ("list_page.html", include_str!("../../../crates/filament-rt/templates/list_page.html")),
    ("modal.html", include_str!("../../../crates/filament-rt/templates/modal.html")),
    ("notification.html", include_str!("../../../crates/filament-rt/templates/notification.html")),
    ("notifications.html", include_str!("../../../crates/filament-rt/templates/notifications.html")),
    ("pagination.html", include_str!("../../../crates/filament-rt/templates/pagination.html")),
    ("sidebar.html", include_str!("../../../crates/filament-rt/templates/sidebar.html")),
    ("table_empty.html", include_str!("../../../crates/filament-rt/templates/table_empty.html")),
    ("topbar.html", include_str!("../../../crates/filament-rt/templates/topbar.html")),
];

const DEPENDENCY: &str = "filament-rt = { path = \"crates/filament-rt\" }";

pub fn ship(rust_app: &std::path::Path) -> anyhow::Result<()> {
    let dir = rust_app.join("crates/filament-rt");
    if dir.join("src").exists() {
        std::fs::remove_dir_all(dir.join("src"))?;
    }
    for (name, text) in FILES {
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = if *name == "Cargo.toml" { text.split("\n[workspace]").next().unwrap_or(text).to_owned() + "\n" } else { (*text).to_owned() };
        std::fs::write(path, text)?;
    }
    let views = rust_app.join("resources/views/filament");
    if views.exists() {
        std::fs::remove_dir_all(&views)?;
    }
    for (name, text) in TEMPLATES {
        let path = views.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, text)?;
    }
    let path = rust_app.join("Cargo.toml");
    let manifest = std::fs::read_to_string(&path)?;
    let kept: Vec<&str> = manifest.lines().filter(|l| !l.starts_with("filament-rt =")).collect();
    std::fs::write(path, format!("{}\n", kept.join("\n")).replacen("[dependencies]\n", &format!("[dependencies]\n{DEPENDENCY}\n"), 1))?;
    Ok(())
}

pub fn unship(rust_app: &std::path::Path) -> anyhow::Result<()> {
    let path = rust_app.join("Cargo.toml");
    let manifest = std::fs::read_to_string(&path)?;
    let kept: Vec<&str> = manifest.lines().filter(|l| !l.starts_with("filament-rt =")).collect();
    std::fs::write(path, format!("{}\n", kept.join("\n")))?;
    Ok(())
}
