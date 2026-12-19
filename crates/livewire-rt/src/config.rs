use std::sync::OnceLock;

#[derive(Debug, Clone)]
pub struct Config {
    pub update_uri: String,
    pub script_uri: String,
    pub release: String,
    pub locale: String,
    pub progress_bar: bool,
    pub script_version: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            update_uri: "/livewire/update".into(),
            script_uri: "/vendor/livewire/livewire.min.js".into(),
            release: "a--".into(),
            locale: "en".into(),
            progress_bar: true,
            script_version: "5b639a71".into(),
        }
    }
}

static CONFIG: OnceLock<Config> = OnceLock::new();

pub(crate) fn set(config: Config) {
    let _ = CONFIG.set(config);
}

pub fn get() -> &'static Config {
    CONFIG.get_or_init(Config::default)
}
