use std::path::Path;

use anyhow::Result;

const CLOCK_RS: &str = "use laravel::time::ZonedDateTime;
use laravel::time::tz::TimeZone;

pub fn time_zone() -> TimeZone {
    laravel_database::db::storage_time_zone()
}

pub fn time_zone_name() -> String {
    time_zone().iana_name().unwrap_or(\"UTC\").to_owned()
}

pub fn now() -> ZonedDateTime {
    laravel::now().with_time_zone(time_zone())
}

pub fn use_time_zone(name: &str) {
    if let Ok(zone) = TimeZone::get(name) {
        laravel_database::db::set_storage_time_zone(zone);
    }
}

#[laravel::http::middleware]
pub async fn use_app_time_zone(request: laravel::http::Request, next: laravel::http::Next) -> laravel::Result<laravel::http::Response> {
    let name = SETTING.or_else(|| std::env::var(\"APP_TIMEZONE\").ok()).unwrap_or_else(|| \"UTC\".to_owned());
    use_time_zone(&name);
    Ok(next.run(request).await)
}
";

pub fn time_zone_setting(php_app: &Path) -> Option<String> {
    let code = std::fs::read_to_string(php_app.join("app/Classes/Settings.php")).ok()?;
    let setting = regex::Regex::new(r"'name'\s*=>\s*'([^']+)'[^\[\]]*?'override'\s*=>\s*'app\.timezone'").ok()?;
    setting.captures(&code).map(|c| c[1].to_owned())
}

pub fn write(php_app: &Path, rust_app: &Path, has_settings: bool) -> Result<()> {
    let setting = match time_zone_setting(php_app).filter(|_| has_settings) {
        Some(key) => format!("crate::settings::text({}).await?", crate::naming::rust_string(&key)),
        None => "None::<String>".to_owned(),
    };
    std::fs::write(rust_app.join("src/clock.rs"), CLOCK_RS.replace("SETTING", &setting))?;
    super::add_module(rust_app, "clock")?;
    let app = rust_app.join("src/app.rs");
    let code = std::fs::read_to_string(&app)?;
    let anchor = ".with_middleware(|middleware, _| {\n";
    if !code.contains("crate::clock::use_app_time_zone") && code.contains(anchor) {
        let line = format!("{anchor}            middleware.prepend(crate::clock::use_app_time_zone);\n");
        std::fs::write(&app, code.replacen(anchor, &line, 1))?;
    }
    Ok(())
}
