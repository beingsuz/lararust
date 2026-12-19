use std::future::Future;
use std::marker::PhantomData;
use std::sync::{Arc, OnceLock};

use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;
use laravel::prelude::*;
use laravel::view::minijinja::Value as JinjaValue;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::config::{self, Config};
use crate::cx::{Http, OriginalRoute};
use crate::lifecycle::BoxFuture;
use crate::lifecycle::{Call, Registry, verify};
use crate::{html, php_json};

#[derive(Deserialize)]
struct UpdatePayload {
    #[serde(default)]
    components: Vec<ComponentPayload>,
}

#[derive(Deserialize)]
struct ComponentPayload {
    snapshot: String,
    #[serde(default)]
    updates: Map<String, Value>,
    #[serde(default)]
    calls: Vec<Call>,
}

fn effects_json(effects: &crate::effects::Effects) -> Value {
    match serde_json::to_value(effects).unwrap_or(Value::Null) {
        Value::Object(map) if map.is_empty() => json!([]),
        other => other,
    }
}

fn valid_structure(snapshot: &Map<String, Value>) -> bool {
    let memo = snapshot.get("memo");
    snapshot.get("data").is_some_and(|d| d.is_object() || d.is_array())
        && memo.is_some_and(Value::is_object)
        && snapshot.get("checksum").is_some_and(Value::is_string)
        && memo.and_then(|m| m.get("id")).is_some_and(Value::is_string)
        && memo.and_then(|m| m.get("name")).is_some_and(Value::is_string)
}

type GuardFn = dyn Fn(Request, OriginalRoute) -> BoxFuture<'static, laravel::Result<Option<Response>>> + Send + Sync;

#[derive(Clone)]
struct Guard {
    routes: Option<Vec<String>>,
    run: Arc<GuardFn>,
}

static GUARDS: OnceLock<Vec<Guard>> = OnceLock::new();

fn original_route(memo: &Value) -> Option<OriginalRoute> {
    let uri = match memo.get("route") {
        Some(Value::Object(route)) => Some(route.get("uri")?.as_str()?.to_owned()),
        Some(Value::Null) | None => None,
        Some(_) => return None,
    };
    Some(OriginalRoute {
        path: memo.get("path")?.as_str()?.to_owned(),
        method: memo.get("method")?.as_str()?.to_owned(),
        uri,
    })
}

async fn apply_persistent_middleware(request: &Http, route: &OriginalRoute) -> laravel::Result<Option<Response>> {
    let Some(uri) = &route.uri else {
        return Ok(None);
    };
    for guard in GUARDS.get().into_iter().flatten() {
        if guard.routes.as_ref().is_some_and(|routes| !routes.iter().any(|r| r.trim_matches('/') == uri.trim_matches('/'))) {
            continue;
        }
        if let Some(response) = (guard.run)(request.original(route), route.clone()).await? {
            return Ok(Some(response));
        }
    }
    Ok(None)
}

pub async fn authenticate<U: laravel::auth::Authenticatable>(request: Request, _route: OriginalRoute) -> laravel::Result<Option<Response>> {
    use laravel::axum::extract::FromRequestParts;
    let (mut parts, _) = request.into_http().into_parts();
    laravel::auth::Authenticated::<U>::from_request_parts(&mut parts, &()).await?;
    Ok(None)
}

pub async fn update<R: Registry>(request: Request) -> laravel::Result<Response> {
    let request = Http::new(request);
    let body = request.content().cloned().or_abort(404)?;
    let payload: UpdatePayload = serde_json::from_slice(&body).map_err(|_| laravel::abort(404))?;
    if payload.components.is_empty() {
        return Err(laravel::abort(404));
    }
    let key = request.encrypter()?.key().to_vec();
    let mut components = Vec::with_capacity(payload.components.len());
    let mut last_route = None;
    for component in payload.components {
        let snapshot: Map<String, Value> = serde_json::from_str(&component.snapshot).map_err(|_| laravel::abort(404))?;
        if !valid_structure(&snapshot) {
            return Err(laravel::abort(404));
        }
        let memo = &snapshot["memo"];
        if memo.get("release").and_then(Value::as_str) != Some(config::get().release.as_str()) {
            return Err(laravel::abort(419));
        }
        if !verify(&key, &snapshot) {
            return Err(laravel::abort(419));
        }
        if memo.get("origin").and_then(Value::as_str) != Some(request.origin().as_str()) {
            return Err(laravel::abort(404));
        }
        let route = original_route(memo).ok_or_else(|| laravel::abort(404))?;
        if last_route.as_ref() != Some(&route) {
            if let Some(response) = apply_persistent_middleware(&request, &route).await? {
                return Ok(response);
            }
            last_route = Some(route);
        }
        let (snapshot, effects) = R::update(&request, snapshot, component.updates, component.calls)
            .await?
            .ok_or_else(|| laravel::abort(404))?;
        components.push(json!({
            "snapshot": php_json::encode(&Value::Object(snapshot)),
            "effects": effects_json(&effects),
        }));
    }
    Ok(Json(json!({"components": components, "assets": []})).into_response())
}

pub fn endpoint_prefix(app_key: &str) -> String {
    let digest = Sha256::digest(format!("{app_key}livewire-endpoint").as_bytes());
    format!("/livewire-{}", &hex::encode(digest)[..8])
}

const STYLES: &str = concat!(
    "<!-- Livewire Styles --><style >",
    "[wire\\:loading][wire\\:loading], [wire\\:loading\\.delay][wire\\:loading\\.delay], [wire\\:loading\\.list-item][wire\\:loading\\.list-item], [wire\\:loading\\.inline-block][wire\\:loading\\.inline-block], [wire\\:loading\\.inline][wire\\:loading\\.inline], [wire\\:loading\\.block][wire\\:loading\\.block], [wire\\:loading\\.flex][wire\\:loading\\.flex], [wire\\:loading\\.table][wire\\:loading\\.table], [wire\\:loading\\.grid][wire\\:loading\\.grid], [wire\\:loading\\.inline-flex][wire\\:loading\\.inline-flex] {display: none;}",
    "[wire\\:loading\\.delay\\.none][wire\\:loading\\.delay\\.none], [wire\\:loading\\.delay\\.shortest][wire\\:loading\\.delay\\.shortest], [wire\\:loading\\.delay\\.shorter][wire\\:loading\\.delay\\.shorter], [wire\\:loading\\.delay\\.short][wire\\:loading\\.delay\\.short], [wire\\:loading\\.delay\\.default][wire\\:loading\\.delay\\.default], [wire\\:loading\\.delay\\.long][wire\\:loading\\.delay\\.long], [wire\\:loading\\.delay\\.longer][wire\\:loading\\.delay\\.longer], [wire\\:loading\\.delay\\.longest][wire\\:loading\\.delay\\.longest] {display: none;}",
    "[wire\\:offline][wire\\:offline] {display: none;}[wire\\:dirty]:not(textarea):not(input):not(select) {display: none;}",
    ":root {--livewire-progress-bar-color: PROGRESS_COLOR;}",
    "[x-cloak=\"x-cloak\"],[x-cloak=\"\"] {display: none !important;}[wire\\:cloak=\"wire:cloak\"],[wire\\:cloak=\"\"] {display: none !important;}",
    "dialog#livewire-error::backdrop {background-color: rgba(0, 0, 0, .6);}</style>",
);

fn styles(color: &str) -> JinjaValue {
    JinjaValue::from_safe_string(STYLES.replace("PROGRESS_COLOR", color))
}

fn script_config() -> Result<JinjaValue, laravel::view::minijinja::Error> {
    let config = config::get();
    let csrf = laravel::session::csrf_token().unwrap_or_default();
    let module = config.update_uri.rsplit_once('/').map_or("", |(prefix, _)| prefix).to_owned();
    let attributes = json!({
        "csrf": csrf,
        "uri": laravel::url::to(&config.update_uri),
        "moduleUrl": laravel::url::to(&module),
        "progressBar": if config.progress_bar { "" } else { "data-no-progress-bar" },
        "nonce": "",
    });
    Ok(JinjaValue::from_safe_string(format!(
        "<script  data-navigate-once=\"true\">window.livewireScriptConfig = {};</script>",
        php_json::encode(&attributes)
    )))
}

fn scripts() -> Result<JinjaValue, laravel::view::minijinja::Error> {
    let config = config::get();
    let csrf = laravel::session::csrf_token().unwrap_or_default();
    let module = config.update_uri.rsplit_once('/').map_or("", |(prefix, _)| prefix).to_owned();
    Ok(JinjaValue::from_safe_string(format!(
        "<script src=\"{}?id={}\"   data-csrf=\"{}\" data-module-url=\"{}\" data-update-uri=\"{}\" data-navigate-once=\"true\"></script>",
        html::escape(&laravel::url::to(&config.script_uri)),
        config.script_version,
        html::escape(&csrf),
        html::escape(&laravel::url::to(&module)),
        html::escape(&laravel::url::to(&config.update_uri)),
    )))
}

fn unsupported(feature: &str) -> Result<JinjaValue, laravel::view::minijinja::Error> {
    Err(laravel::view::minijinja::Error::new(
        laravel::view::minijinja::ErrorKind::InvalidOperation,
        format!("{feature} is not supported by the Livewire runtime"),
    ))
}

pub struct LivewireServiceProvider<R> {
    config: Config,
    guards: Vec<Guard>,
    progress_color: String,
    registry: PhantomData<fn() -> R>,
}

impl<R: Registry> LivewireServiceProvider<R> {
    pub fn new() -> Self {
        Self { config: Config::default(), guards: Vec::new(), progress_color: "#2299dd".into(), registry: PhantomData }
    }

    pub fn update_uri(mut self, uri: impl Into<String>) -> Self {
        self.config.update_uri = uri.into();
        self
    }

    pub fn script_uri(mut self, uri: impl Into<String>) -> Self {
        self.config.script_uri = uri.into();
        self
    }

    pub fn release(mut self, release: impl Into<String>) -> Self {
        self.config.release = release.into();
        self
    }

    pub fn locale(mut self, locale: impl Into<String>) -> Self {
        self.config.locale = locale.into();
        self
    }

    pub fn progress_color(mut self, color: impl Into<String>) -> Self {
        self.progress_color = color.into();
        self
    }

    pub fn persistent_middleware<F, Fut>(self, routes: &[&str], guard: F) -> Self
    where
        F: Fn(Request, OriginalRoute) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<Option<Response>>> + Send + 'static,
    {
        self.guard(Some(routes.iter().map(|route| (*route).to_owned()).collect()), guard)
    }

    pub fn persistent_middleware_everywhere<F, Fut>(self, guard: F) -> Self
    where
        F: Fn(Request, OriginalRoute) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<Option<Response>>> + Send + 'static,
    {
        self.guard(None, guard)
    }

    fn guard<F, Fut>(mut self, routes: Option<Vec<String>>, guard: F) -> Self
    where
        F: Fn(Request, OriginalRoute) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<Option<Response>>> + Send + 'static,
    {
        self.guards.push(Guard { routes, run: Arc::new(move |request, route| Box::pin(guard(request, route))) });
        self
    }
}

impl<R: Registry> Default for LivewireServiceProvider<R> {
    fn default() -> Self {
        Self::new()
    }
}

impl<R: Registry> ServiceProvider for LivewireServiceProvider<R> {
    fn register(&self, app: &mut Registrar) {
        let mut config = self.config.clone();
        if config.update_uri == Config::default().update_uri {
            let key = app.config().app.key.clone().unwrap_or_default();
            config.update_uri = format!("{}/update", endpoint_prefix(&key));
        }
        let uri = config.update_uri.clone();
        let prefix = endpoint_prefix(&app.config().app.key.clone().unwrap_or_default());
        if let Ok(encrypter) = laravel::crypt::Encrypter::from_config(&app.config().app) {
            crate::upload::set_key(encrypter.key().to_vec());
        }
        config::set(config);
        let _ = GUARDS.set(self.guards.clone());
        app.routing().web(move |route| {
            route.post(&uri, update::<R>);
            route.post(&format!("{prefix}/upload-file"), crate::upload::upload_file);
            route.get(&format!("{prefix}/preview-file/{{filename}}"), crate::upload::preview_file);
        });
        let color = self.progress_color.clone();
        app.views().minijinja(move |environment| {
            let color = color.clone();
            environment.add_function("livewire_styles", move || styles(&color));
            environment.add_function("livewire_script_config", script_config);
            environment.add_function("livewire_scripts", scripts);
            environment.add_function("livewire_unsupported", unsupported);
        });
    }
}
