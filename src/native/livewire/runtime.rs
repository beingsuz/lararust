const FILES: &[(&str, &str)] = &[
    ("Cargo.toml", include_str!("../../../crates/livewire-rt/Cargo.toml")),
    ("src/carbon.rs", include_str!("../../../crates/livewire-rt/src/carbon.rs")),
    ("macros/Cargo.toml", include_str!("../../../crates/livewire-rt/macros/Cargo.toml")),
    ("src/checksum.rs", include_str!("../../../crates/livewire-rt/src/checksum.rs")),
    ("src/component.rs", include_str!("../../../crates/livewire-rt/src/component.rs")),
    ("macros/src/component.rs", include_str!("../../../crates/livewire-rt/macros/src/component.rs")),
    ("src/config.rs", include_str!("../../../crates/livewire-rt/src/config.rs")),
    ("src/cx.rs", include_str!("../../../crates/livewire-rt/src/cx.rs")),
    ("src/effects.rs", include_str!("../../../crates/livewire-rt/src/effects.rs")),
    ("src/html.rs", include_str!("../../../crates/livewire-rt/src/html.rs")),
    ("src/http.rs", include_str!("../../../crates/livewire-rt/src/http.rs")),
    ("src/lib.rs", include_str!("../../../crates/livewire-rt/src/lib.rs")),
    ("macros/src/lib.rs", include_str!("../../../crates/livewire-rt/macros/src/lib.rs")),
    ("src/lifecycle.rs", include_str!("../../../crates/livewire-rt/src/lifecycle.rs")),
    ("src/pagination.rs", include_str!("../../../crates/livewire-rt/src/pagination.rs")),
    ("src/php_json.rs", include_str!("../../../crates/livewire-rt/src/php_json.rs")),
    ("src/record.rs", include_str!("../../../crates/livewire-rt/src/record.rs")),
    ("macros/src/state.rs", include_str!("../../../crates/livewire-rt/macros/src/state.rs")),
    ("src/synth.rs", include_str!("../../../crates/livewire-rt/src/synth.rs")),
    ("src/upload.rs", include_str!("../../../crates/livewire-rt/src/upload.rs")),
    ("src/wire.rs", include_str!("../../../crates/livewire-rt/src/wire.rs")),
];

pub fn ship(rust_app: &std::path::Path) -> anyhow::Result<()> {
    let dir = rust_app.join("crates/livewire-rt");
    for (name, text) in FILES {
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = if *name == "Cargo.toml" { text.split("\n[workspace]").next().unwrap_or(text).to_owned() + "\n" } else { (*text).to_owned() };
        std::fs::write(path, text)?;
    }
    let path = rust_app.join("Cargo.toml");
    let manifest = std::fs::read_to_string(&path)?;
    let line = "livewire-rt = { path = \"crates/livewire-rt\" }";
    let kept: Vec<&str> = manifest.lines().filter(|l| !l.starts_with("livewire-rt =")).collect();
    let manifest = format!("{}\n", kept.join("\n")).replacen("[dependencies]\n", &format!("[dependencies]\n{line}\n"), 1);
    std::fs::write(path, manifest)?;
    Ok(())
}
