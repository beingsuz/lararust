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

type FallbackFn = dyn Fn(laravel::axum::extract::Request) -> BoxFuture<'static, laravel::Result<Response>> + Send + Sync;

static FALLBACK: OnceLock<Arc<FallbackFn>> = OnceLock::new();

fn component_name(snapshot: &str) -> Option<String> {
    let snapshot: Value = serde_json::from_str(snapshot).ok()?;
    Some(snapshot.get("memo")?.get("name")?.as_str()?.to_owned())
}

fn rebuilt(request: &Http, body: Vec<u8>) -> laravel::axum::extract::Request {
    let mut parts = request.parts().clone();
    parts.headers.remove(laravel::axum::http::header::CONTENT_LENGTH);
    laravel::axum::http::Request::from_parts(parts, laravel::axum::body::Body::from(body))
}

async fn forward_unknown<R: Registry>(request: &Http, body: &[u8], payload: &UpdatePayload) -> laravel::Result<Result<Vec<Option<Value>>, Response>> {
    let Some(fallback) = FALLBACK.get() else { return Ok(Ok(vec![None; payload.components.len()])) };
    let unknown: Vec<bool> = payload.components.iter().map(|c| component_name(&c.snapshot).is_some_and(|name| !R::knows(&name))).collect();
    if !unknown.contains(&true) {
        return Ok(Ok(vec![None; payload.components.len()]));
    }
    if !unknown.contains(&false) {
        return Ok(Err(fallback(rebuilt(request, body.to_vec())).await?));
    }
    let mut raw: Map<String, Value> = serde_json::from_slice(body).map_err(|_| laravel::abort(404))?;
    let components = match raw.remove("components") {
        Some(Value::Array(items)) => items,
        _ => return Err(laravel::abort(404)),
    };
    let picked: Vec<Value> = components.into_iter().zip(&unknown).filter(|(_, u)| **u).map(|(c, _)| c).collect();
    raw.insert("components".into(), Value::Array(picked));
    let response = fallback(rebuilt(request, serde_json::to_vec(&raw).unwrap_or_default())).await?;
    if response.status() != StatusCode::OK {
        return Ok(Err(response));
    }
    let bytes = laravel::axum::body::to_bytes(response.into_http().into_body(), usize::MAX).await.map_err(|_| laravel::abort(502))?;
    let answered: Value = serde_json::from_slice(&bytes).map_err(|_| laravel::abort(502))?;
    let mut answers = answered.get("components").and_then(Value::as_array).cloned().unwrap_or_default().into_iter();
    Ok(Ok(unknown.iter().map(|u| if *u { answers.next() } else { None }).collect()))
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
    let forwarded = match forward_unknown::<R>(&request, &body, &payload).await? {
        Ok(forwarded) => forwarded,
        Err(response) => return Ok(response),
    };
    let key = request.encrypter()?.key().to_vec();
    let mut components = Vec::with_capacity(payload.components.len());
    let mut last_route = None;
    for (component, forwarded) in payload.components.into_iter().zip(forwarded) {
        if let Some(answer) = forwarded {
            components.push(answer);
            continue;
        }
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

const FOREIGN_UPDATE_LIMIT: usize = 16 * 1024 * 1024;

pub async fn forward_foreign_updates<R: Registry>(request: Request, next: laravel::http::Next) -> laravel::Result<Response> {
    let Some(fallback) = FALLBACK.get() else { return Ok(next.run(request).await) };
    if *request.method() != laravel::axum::http::Method::POST || request.uri().path() != config::get().update_uri {
        return Ok(Box::pin(next.run(request)).await);
    }
    Box::pin(route_batch::<R>(fallback, request, next)).await
}

async fn route_batch<R: Registry>(fallback: &Arc<FallbackFn>, request: Request, next: laravel::http::Next) -> laravel::Result<Response> {
    let (parts, body) = request.into_http().into_parts();
    let body = laravel::axum::body::to_bytes(body, FOREIGN_UPDATE_LIMIT).await.map_err(|_| laravel::abort(413))?;
    let foreign: Vec<bool> = serde_json::from_slice::<UpdatePayload>(&body)
        .map(|payload| payload.components.iter().map(|c| component_name(&c.snapshot).is_some_and(|name| !R::knows(&name))).collect())
        .unwrap_or_default();
    if !foreign.contains(&true) {
        return Ok(next.run(Request::from_http(laravel::axum::http::Request::from_parts(parts, laravel::axum::body::Body::from(body)))).await);
    }
    if !foreign.contains(&false) {
        return fallback(laravel::axum::http::Request::from_parts(parts, laravel::axum::body::Body::from(body))).await;
    }
    split_batch(fallback, parts, &body, &foreign, next).await
}

async fn split_batch(fallback: &Arc<FallbackFn>, parts: laravel::axum::http::request::Parts, body: &[u8], foreign: &[bool], next: laravel::http::Next) -> laravel::Result<Response> {
    use laravel::axum::http::header::{CONTENT_LENGTH, COOKIE, SET_COOKIE};
    let mut raw: Map<String, Value> = serde_json::from_slice(body).map_err(|_| laravel::abort(404))?;
    let Some(Value::Array(components)) = raw.remove("components") else { return Err(laravel::abort(404)) };
    let mut parts = parts;
    parts.headers.remove(CONTENT_LENGTH);
    let mut next = Some(next);
    let mut cookies = Vec::new();
    let mut answers: [Option<Value>; 2] = [None, None];
    let php_first = foreign.first().copied().unwrap_or(true);
    for php in [php_first, !php_first] {
        let mut part = raw.clone();
        let picked = components.iter().zip(foreign).filter(|(_, f)| **f == php).map(|(c, _)| c.clone()).collect();
        part.insert("components".into(), Value::Array(picked));
        let request = laravel::axum::http::Request::from_parts(parts.clone(), laravel::axum::body::Body::from(serde_json::to_vec(&part).unwrap_or_default()));
        let response = match (php, next.take()) {
            (true, taken) => {
                next = taken;
                fallback(request).await?
            }
            (false, Some(next)) => next.run(Request::from_http(request)).await,
            (false, None) => return Err(laravel::abort(500)),
        };
        let response = response.into_http();
        let set: Vec<_> = response.headers().get_all(SET_COOKIE).iter().cloned().collect();
        if response.status() != StatusCode::OK {
            let (mut head, body) = response.into_parts();
            let own: Vec<_> = head.headers.get_all(SET_COOKIE).iter().cloned().collect();
            head.headers.remove(SET_COOKIE);
            for cookie in cookies.into_iter().chain(own) {
                head.headers.append(SET_COOKIE, cookie);
            }
            return Ok(Response::from_http(laravel::axum::http::Response::from_parts(head, body)));
        }
        let bytes = laravel::axum::body::to_bytes(response.into_body(), usize::MAX).await.map_err(|_| laravel::abort(502))?;
        answers[usize::from(!php)] = Some(serde_json::from_slice(&bytes).map_err(|_| laravel::abort(502))?);
        let jar = parts.headers.get_all(COOKIE).iter().filter_map(|v| v.to_str().ok()).collect::<Vec<_>>().join("; ");
        let (jar, xsrf) = relay_cookies(&jar, set.iter().filter_map(|v| v.to_str().ok()));
        parts.headers.remove(COOKIE);
        if let Ok(value) = jar.parse() {
            parts.headers.insert(COOKIE, value);
        }
        if let Some(token) = xsrf.and_then(|t| t.parse().ok()) {
            raw.remove("_token");
            parts.headers.remove("x-csrf-token");
            parts.headers.insert("x-xsrf-token", token);
        }
        cookies.extend(set);
    }
    let list = |answer: &Option<Value>, key: &str| answer.as_ref().and_then(|a| a.get(key)).and_then(Value::as_array).cloned().unwrap_or_default();
    let (mut php_components, mut rust_components) = (list(&answers[0], "components").into_iter(), list(&answers[1], "components").into_iter());
    let merged: Vec<Value> = foreign.iter().filter_map(|f| if *f { php_components.next() } else { rust_components.next() }).collect();
    let mut assets = list(&answers[0], "assets");
    assets.extend(list(&answers[1], "assets"));
    let mut response = Json(json!({"components": merged, "assets": assets})).into_response();
    for cookie in cookies {
        response.headers_mut().append(SET_COOKIE, cookie);
    }
    Ok(response)
}

fn relay_cookies<'a>(jar: &str, set: impl Iterator<Item = &'a str>) -> (String, Option<String>) {
    let mut pairs: Vec<(String, String)> = jar
        .split(';')
        .filter_map(|pair| pair.trim().split_once('='))
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect();
    let mut xsrf = None;
    for cookie in set {
        let mut attributes = cookie.split(';');
        let Some((name, value)) = attributes.next().and_then(|pair| pair.trim().split_once('=')) else { continue };
        let expired = attributes.any(|a| a.trim().split_once('=').is_some_and(|(k, v)| k.eq_ignore_ascii_case("max-age") && v.trim().parse::<i64>().is_ok_and(|age| age <= 0)));
        pairs.retain(|(existing, _)| existing != name);
        if expired {
            continue;
        }
        if name == "XSRF-TOKEN" {
            xsrf = Some(form_urlencoded::parse(format!("v={value}").as_bytes()).next().map(|(_, v)| v.into_owned()).unwrap_or_default());
        }
        pairs.push((name.to_owned(), value.to_owned()));
    }
    (pairs.iter().map(|(n, v)| format!("{n}={v}")).collect::<Vec<_>>().join("; "), xsrf)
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

    pub fn fallback<F, Fut>(self, forward: F) -> Self
    where
        F: Fn(laravel::axum::extract::Request) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<Response>> + Send + 'static,
    {
        let _ = FALLBACK.set(Arc::new(move |request| Box::pin(forward(request))));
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

#[cfg(test)]
mod relay_tests {
    use super::relay_cookies;

    #[test]
    fn replaces_rotated_cookies_and_drops_forgotten_ones() {
        let (jar, xsrf) = relay_cookies(
            "paymenter_session=old; XSRF-TOKEN=a; theme=dark; remember=x",
            ["paymenter_session=new; expires=Sat, 19 Dec 2026 16:03:37 GMT; Max-Age=7200; path=/; httponly", "XSRF-TOKEN=b%3D; Max-Age=7200; path=/", "remember=deleted; Max-Age=0; path=/"].into_iter(),
        );
        assert_eq!(jar, "theme=dark; paymenter_session=new; XSRF-TOKEN=b%3D");
        assert_eq!(xsrf.as_deref(), Some("b="));
    }
}
