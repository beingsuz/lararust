use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use indexmap::IndexMap;
use laravel::prelude::*;
use laravel::validation::InvalidInput;
use laravel::view::minijinja::value::{Kwargs, Object, Value as JinjaValue, from_args};
use laravel::view::minijinja::{Error as JinjaError, ErrorKind, State as JinjaState};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::component::{Component, PropertyError};
use crate::config;
use crate::cx::{ChildRequest, Cx, ErrorBag, Http};
use crate::effects::{Effects, UrlEffect};
use crate::{checksum, html, php_json};

const STANDARD_MEMO: &[&str] = &["id", "name", "path", "method", "origin", "route", "release", "children", "parent", "scripts", "assets", "errors", "locale", "islands"];

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[inline(never)]
pub fn boxed<'a, F: Future + Send + 'a>(start: impl FnOnce() -> F) -> BoxFuture<'a, F::Output> {
    Box::pin(start())
}

#[derive(Debug, Clone, Deserialize)]
pub struct Call {
    pub method: String,
    #[serde(default)]
    pub params: Value,
    #[serde(default)]
    pub metadata: Map<String, Value>,
}

#[derive(Debug)]
pub struct Mounted {
    pub html: String,
    pub tag: String,
    pub id: String,
    pub redirect: Option<String>,
    pub layout: Map<String, Value>,
}

pub struct Parent {
    pub id: String,
    pub key: String,
}

pub trait Registry: Send + Sync + 'static {
    fn mount<'a>(
        request: &'a Http,
        name: &'a str,
        params: Map<String, Value>,
        parent: Option<Parent>,
    ) -> BoxFuture<'a, laravel::Result<Option<Mounted>>>;

    fn update<'a>(
        request: &'a Http,
        snapshot: Map<String, Value>,
        updates: Map<String, Value>,
        calls: Vec<Call>,
    ) -> BoxFuture<'a, laravel::Result<Option<(Map<String, Value>, Effects)>>>;

    fn knows(name: &str) -> bool {
        let _ = name;
        true
    }
}

#[derive(Debug)]
struct Children(Arc<std::sync::Mutex<Vec<ChildRequest>>>, String, String, Arc<std::sync::Mutex<Marks>>);

#[derive(Debug, Default)]
struct Marks {
    once: std::collections::HashSet<String>,
    scripts: Vec<(String, String)>,
}

impl Object for Children {
    fn get_value(self: &Arc<Self>, key: &JinjaValue) -> Option<JinjaValue> {
        (key.as_str() == Some("id")).then(|| JinjaValue::from(self.2.clone()))
    }

    fn call(self: &Arc<Self>, _state: &JinjaState<'_, '_>, args: &[JinjaValue]) -> Result<JinjaValue, JinjaError> {
        let (name, kwargs): (String, Kwargs) = from_args(args)?;
        let mut params = Map::new();
        let mut key = None;
        for arg in kwargs.args() {
            let value: JinjaValue = kwargs.get(arg)?;
            match arg {
                "wire_key" | "key" => key = Some(value.to_string()),
                _ => {
                    let value = serde_json::to_value(&value).map_err(|e| JinjaError::new(ErrorKind::BadSerialization, e.to_string()))?;
                    params.insert(camel(arg), value);
                }
            }
        }
        Ok(self.push(name, Value::Object(params), key))
    }

    fn call_method(
        self: &Arc<Self>,
        _state: &JinjaState<'_, '_>,
        method: &str,
        args: &[JinjaValue],
    ) -> Result<JinjaValue, JinjaError> {
        match method {
            "once" => {
                let (key,): (String,) = from_args(args)?;
                return Ok(JinjaValue::from(self.3.lock().expect("render marks lock").once.insert(key)));
            }
            "script" => {
                let (key, html): (String, String) = from_args(args)?;
                self.3.lock().expect("render marks lock").scripts.push((key, html));
                return Ok(JinjaValue::from(""));
            }
            "mount" => {}
            _ => return Err(JinjaError::from(ErrorKind::UnknownMethod)),
        }
        let (name, params, key): (String, Option<JinjaValue>, Option<String>) = from_args(args)?;
        let params = match params {
            Some(params) => serde_json::to_value(&params).map_err(|e| JinjaError::new(ErrorKind::BadSerialization, e.to_string()))?,
            None => Value::Null,
        };
        Ok(self.push(name, params, key))
    }
}

fn camel(name: &str) -> String {
    let mut out = String::new();
    let mut upper = false;
    for c in name.chars() {
        if c == '_' {
            upper = true;
        } else if upper {
            out.extend(c.to_uppercase());
            upper = false;
        } else {
            out.push(c);
        }
    }
    out
}

impl Children {
    fn push(&self, name: String, params: Value, key: Option<String>) -> JinjaValue {
        let mut pending = self.0.lock().expect("child list lock");
        let index = pending.len();
        let key = key.unwrap_or_else(|| format!("lw-{}-{index}", crc32(&format!("{}{name}", self.1))));
        pending.push(ChildRequest {
            name,
            params: match params {
                Value::Object(map) => map,
                _ => Map::new(),
            },
            key,
        });
        JinjaValue::from_safe_string(format!("<!--livewire-child:{index}-->"))
    }
}

fn crc32(input: &str) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for byte in input.bytes() {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

fn handle<T: Component>(component: &mut T, cx: &mut Cx<'_>, result: laravel::Result<()>) -> laravel::Result<()> {
    match result {
        Ok(()) => Ok(()),
        Err(error) => {
            if let Some(invalid) = error.downcast_ref::<InvalidInput>() {
                cx.errors = invalid.errors().clone();
                Ok(())
            } else if component.on_exception(cx, &error) {
                Ok(())
            } else {
                Err(error)
            }
        }
    }
}

fn property_error(error: PropertyError) -> laravel::Error {
    laravel::Error::new(419, error)
}

fn query_value(raw: &str) -> Value {
    serde_json::from_str::<Value>(raw).ok().filter(|v| !v.is_string()).unwrap_or_else(|| Value::String(raw.to_owned()))
}

fn apply_url_properties<T: Component>(component: &mut T, query: &str) {
    for url in T::URLS {
        let name = url.alias.unwrap_or(url.property);
        let Some((_, raw)) = form_urlencoded::parse(query.as_bytes()).find(|(k, _)| k == name) else {
            continue;
        };
        let decoded = match raw.as_ref() {
            "" if url.nullable => Value::Null,
            "" => Value::String(String::new()),
            other => query_value(other),
        };
        if component.state_assign(url.property, decoded).is_err() {
            let _ = component.state_assign(url.property, Value::String(raw.into_owned()));
        }
    }
}

fn route_context(request: &Request) -> (String, Value) {
    let path = request.path().trim_start_matches('/');
    let path = if path.is_empty() { "/".to_owned() } else { path.to_owned() };
    let uri = request
        .extension::<laravel::axum::extract::MatchedPath>()
        .map(|m| m.as_str().trim_start_matches('/').to_owned())
        .map(|u| if u.is_empty() { "/".to_owned() } else { u })
        .unwrap_or_else(|| path.clone());
    (path, json!({"uri": uri, "domain": null}))
}

fn errors_value(errors: &ErrorBag) -> Value {
    serde_json::to_value(errors).unwrap_or(Value::Null)
}

fn memo(cx: &Cx<'_>, base: &Map<String, Value>) -> Map<String, Value> {
    let mut memo = Map::new();
    memo.insert("id".into(), Value::String(cx.id().to_owned()));
    memo.insert("name".into(), Value::String(cx.name().to_owned()));
    for (key, value) in &cx.memo {
        memo.insert(key.clone(), value.clone());
    }
    for key in ["path", "method", "origin", "route"] {
        memo.insert(key.into(), base.get(key).cloned().unwrap_or(Value::Null));
    }
    memo.insert("release".into(), Value::String(config::get().release.clone()));
    let children: Map<String, Value> = cx.children.iter().map(|(k, (tag, id))| (k.clone(), json!([tag, id]))).collect();
    memo.insert("children".into(), Value::Object(children));
    if let Some((id, key)) = &cx.parent {
        memo.insert("parent".into(), json!([id, key]));
    }
    memo.insert("scripts".into(), json!(cx.scripts));
    memo.insert("assets".into(), json!([]));
    memo.insert("errors".into(), errors_value(&cx.errors));
    memo.insert("locale".into(), Value::String(laravel::context::get_hidden::<String>("locale").unwrap_or_else(|| config::get().locale.clone())));
    memo.insert("islands".into(), json!([]));
    memo
}

fn snapshot<T: Component>(component: &T, cx: &Cx<'_>, base: &Map<String, Value>, key: &[u8]) -> Map<String, Value> {
    let mut snapshot = Map::new();
    snapshot.insert("data".into(), Value::Object(component.state_dehydrate()));
    snapshot.insert("memo".into(), Value::Object(memo(cx, base)));
    let checksum = checksum::generate(key, &snapshot);
    snapshot.insert("checksum".into(), Value::String(checksum));
    snapshot
}

async fn render<T: Component, R: Registry>(component: &mut T, cx: &mut Cx<'_>) -> laravel::Result<String> {
    cx.pending.lock().expect("child list lock").clear();
    let view = boxed(|| component.on_render(cx)).await?;
    let marks = Arc::new(std::sync::Mutex::new(Marks::default()));
    let children = Children(cx.pending.clone(), T::NAME.to_owned(), cx.id().to_owned(), marks.clone());
    let view = view
        .with_value("errors", JinjaValue::from_serialize(&cx.errors))
        .with_value("livewire", JinjaValue::from_object(children));
    let mut out = view.render()?.into_string();
    for (key, html) in std::mem::take(&mut marks.lock().expect("render marks lock").scripts) {
        cx.script(key, html);
    }
    let requests = std::mem::take(&mut *cx.pending.lock().expect("child list lock"));
    for (index, child) in requests.into_iter().enumerate() {
        let marker = format!("<!--livewire-child:{index}-->");
        let markup = match cx.previous_children.get(&child.key).cloned() {
            Some((tag, id)) if !cx.is_mounting() => {
                cx.children.insert(child.key.clone(), (tag.clone(), id.clone()));
                format!("<{tag} wire:id=\"{id}\" wire:name=\"{}\" wire:key=\"{}\"></{tag}>", child.name, child.key)
            }
            _ => {
                let parent = Parent { id: cx.id().to_owned(), key: child.key.clone() };
                let mounted = R::mount(cx.http(), &child.name, child.params, Some(parent))
                    .await?
                    .ok_or_else(|| laravel::abort_with(500, format!("Unable to find component: [{}]", child.name)))?;
                cx.children.insert(child.key.clone(), (mounted.tag.clone(), mounted.id.clone()));
                mounted.html
            }
        };
        out = out.replacen(&marker, &markup, 1);
    }
    boxed(|| component.on_rendered(cx, &out)).await?;
    Ok(html::insert_root_attributes(&out, &[("wire:id", cx.id()), ("wire:name", T::NAME)]))
}

pub async fn render_view<R: Registry>(http: &Http, view: laravel::view::View) -> laravel::Result<String> {
    let pending = Arc::new(std::sync::Mutex::new(Vec::new()));
    let children = Children(pending.clone(), String::new(), String::new(), Default::default());
    let mut out = view.with_value("livewire", JinjaValue::from_object(children)).render()?.into_string();
    let requests = std::mem::take(&mut *pending.lock().expect("child list lock"));
    for (index, child) in requests.into_iter().enumerate() {
        let markup = match R::mount(http, &child.name, child.params, None).await? {
            Some(mounted) => html::insert_root_attributes(&mounted.html, &[("wire:key", &child.key)]),
            None => String::new(),
        };
        out = out.replacen(&format!("<!--livewire-child:{index}-->"), &markup, 1);
    }
    Ok(out)
}

fn skipped_html<T: Component>(cx: &Cx<'_>) -> String {
    html::insert_root_attributes("<div></div>", &[("wire:id", cx.id()), ("wire:name", T::NAME)])
}

fn url_effects<T: Component>() -> indexmap::IndexMap<String, UrlEffect> {
    T::URLS
        .iter()
        .map(|url| {
            let effect = UrlEffect {
                alias: url.alias.map(str::to_owned),
                mode: if url.history { "push" } else { "replace" },
                always_show: url.keep,
                except: url.except.and_then(|e| serde_json::from_str(e).ok()).unwrap_or(Value::Null),
            };
            (url.property.to_owned(), effect)
        })
        .collect()
}

fn effects_value(effects: &Effects) -> Value {
    let value = serde_json::to_value(effects).unwrap_or(Value::Null);
    match value {
        Value::Object(map) if map.is_empty() => json!([]),
        other => other,
    }
}

pub async fn mount<T: Component, R: Registry>(
    request: &Http,
    mut component: T,
    params: Map<String, Value>,
    parent: Option<Parent>,
) -> laravel::Result<Mounted> {
    let key = request.encrypter()?.key().to_vec();
    let mut cx = Cx::new(request, html::random_id(), T::NAME, true);
    let wire_key = parent.as_ref().map(|p| p.key.clone());
    cx.parent = parent.map(|p| (p.id, p.key));
    for (name, value) in &params {
        if let Err(e) = component.state_assign(name, value.clone())
            && !T::mount_params().contains(&name.as_str())
        {
            return Err(laravel::abort_with(500, format!("{name}: {e}")));
        }
    }
    apply_url_properties(&mut component, request.uri().query().unwrap_or_default());
    let result = boxed(|| component.on_boot(&mut cx)).await;
    handle(&mut component, &mut cx, result)?;
    let result = boxed(|| component.on_mount(&mut cx, &params)).await;
    handle(&mut component, &mut cx, result)?;
    let html = if cx.skip_render { skipped_html::<T>(&cx) } else { boxed(|| render::<T, R>(&mut component, &mut cx)).await? };
    let result = boxed(|| component.on_dehydrate(&mut cx)).await;
    handle(&mut component, &mut cx, result)?;
    cx.effects.listeners = T::listeners().iter().map(|(event, _)| *event).collect();
    cx.effects.url = url_effects::<T>();
    let (path, route) = route_context(request);
    let base: Map<String, Value> = [
        ("path".to_owned(), Value::String(path)),
        ("method".to_owned(), Value::String(request.method().to_string())),
        ("origin".to_owned(), Value::String(request.origin())),
        ("route".to_owned(), route),
    ]
    .into_iter()
    .collect();
    let snapshot = snapshot(&component, &cx, &base, &key);
    let snapshot_json = php_json::encode(&Value::Object(snapshot));
    let effects_json = php_json::encode(&effects_value(&cx.effects));
    let mut html = html::insert_root_attributes(&html, &[("wire:snapshot", &snapshot_json), ("wire:effects", &effects_json)]);
    if let Some(wire_key) = &wire_key {
        html = html::insert_root_attributes(&html, &[("wire:key", wire_key)]);
    }
    let tag = html::root_tag(&html).map(|(_, tag)| tag.to_owned()).unwrap_or_else(|| "div".into());
    Ok(Mounted { html, tag, id: cx.id().to_owned(), redirect: cx.effects.redirect.clone(), layout: std::mem::take(&mut cx.layout) })
}

pub async fn update<T: Component, R: Registry>(
    request: &Http,
    snapshot_in: Map<String, Value>,
    updates: Map<String, Value>,
    calls: Vec<Call>,
) -> laravel::Result<(Map<String, Value>, Effects)> {
    let key = request.encrypter()?.key().to_vec();
    let memo = snapshot_in.get("memo").and_then(Value::as_object).cloned().unwrap_or_default();
    let id = memo.get("id").and_then(Value::as_str).unwrap_or_default().to_owned();
    let mut cx = Cx::new(request, id, T::NAME, false);
    if let Some(Value::Object(errors)) = memo.get("errors") {
        cx.errors = errors
            .iter()
            .map(|(k, v)| (k.clone(), v.as_array().into_iter().flatten().filter_map(|m| m.as_str().map(str::to_owned)).collect()))
            .collect::<IndexMap<_, _>>();
    }
    if let Some(Value::Object(children)) = memo.get("children") {
        cx.previous_children = children
            .iter()
            .filter_map(|(k, v)| Some((k.clone(), (v.get(0)?.as_str()?.to_owned(), v.get(1)?.as_str()?.to_owned()))))
            .collect();
    }
    if let Some(Value::Array(scripts)) = memo.get("scripts") {
        cx.scripts = scripts.iter().filter_map(|s| s.as_str().map(str::to_owned)).collect();
    }
    for (key, value) in &memo {
        if !STANDARD_MEMO.contains(&key.as_str()) {
            cx.memo.insert(key.clone(), value.clone());
        }
    }
    if let Some(Value::Array(parent)) = memo.get("parent") {
        if let [Value::String(id), Value::String(key)] = parent.as_slice() {
            cx.parent = Some((id.clone(), key.clone()));
        }
    }
    let data = snapshot_in.get("data").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut component = T::default();
    component.state_hydrate(data).map_err(|e| laravel::abort_with(419, e.to_string()))?;
    component.state_load().await?;
    let result = boxed(|| component.on_boot(&mut cx)).await;
    handle(&mut component, &mut cx, result)?;
    let result = boxed(|| component.on_hydrate(&mut cx)).await;
    handle(&mut component, &mut cx, result)?;

    let mut applied = Vec::new();
    for (path, value) in updates {
        let result = boxed(|| component.on_updating(&mut cx, &path, &value)).await;
        handle(&mut component, &mut cx, result)?;
        let segments: Vec<&str> = path.split('.').collect();
        component.state_update(segments[0], &segments[1..], value.clone()).map_err(property_error)?;
        applied.push((path, value));
    }
    if !applied.is_empty() {
        component.state_load().await?;
    }
    for (path, value) in &applied {
        let result = boxed(|| component.on_updated(&mut cx, path, value)).await;
        handle(&mut component, &mut cx, result)?;
    }

    let renderless = !calls.is_empty()
        && calls.iter().all(|call| {
            call.metadata.get("renderless").and_then(Value::as_bool).unwrap_or(false)
                || call.method == "_startUpload"
                || T::renderless(&listener_method::<T>(call))
        });
    let mut returns = Vec::with_capacity(calls.len());
    for call in calls {
        let (method, params) = match call.method.as_str() {
            "__dispatch" => {
                let event = call.params.get(0).and_then(Value::as_str).unwrap_or_default();
                let method = T::listeners()
                    .iter()
                    .find(|(name, _)| *name == event)
                    .map(|(_, method)| *method)
                    .ok_or_else(|| laravel::abort_with(419, format!("Event handler does not exist: [{event}]")))?;
                (method.to_owned(), call.params.get(1).cloned().unwrap_or(Value::Array(Vec::new())))
            }
            _ => (call.method.clone(), call.params.clone()),
        };
        if method.starts_with('$') {
            returns.push(Value::Null);
            continue;
        }
        let params = match params {
            Value::Array(items) => items,
            Value::Object(map) => map.into_iter().map(|(_, v)| v).collect(),
            Value::Null => Vec::new(),
            other => vec![other],
        };
        if let Some(result) = crate::upload::call(&mut component, &mut cx, &method, &params).await {
            match result {
                Ok(value) => returns.push(value),
                Err(error) => {
                    handle(&mut component, &mut cx, Err(error))?;
                    returns.push(Value::Null);
                }
            }
            continue;
        }
        if let Some(paginators) = component.paginators()
            && paginators.call(&method, &params).is_some()
        {
            returns.push(Value::Null);
            continue;
        }
        match boxed(|| component.on_call(&mut cx, &method, params)).await {
            Ok(Some(value)) => returns.push(value),
            Ok(None) => return Err(laravel::abort_with(419, format!("Unable to call component method. Public method [{method}] not found on component"))),
            Err(error) => {
                handle(&mut component, &mut cx, Err(error))?;
                returns.push(Value::Null);
            }
        }
    }
    if renderless {
        cx.skip_render = true;
    }
    if !cx.skip_render {
        let html = boxed(|| render::<T, R>(&mut component, &mut cx)).await?;
        cx.effects.html = Some(html);
    } else {
        cx.children = cx.previous_children.clone();
    }
    let result = boxed(|| component.on_dehydrate(&mut cx)).await;
    handle(&mut component, &mut cx, result)?;
    cx.effects.returns = Some(returns);
    let snapshot = snapshot(&component, &cx, &memo, &key);
    Ok((snapshot, cx.effects))
}

fn listener_method<T: Component>(call: &Call) -> String {
    if call.method != "__dispatch" {
        return call.method.clone();
    }
    let event = call.params.get(0).and_then(Value::as_str).unwrap_or_default();
    T::listeners()
        .iter()
        .find(|(name, _)| *name == event)
        .map_or_else(|| call.method.clone(), |(_, method)| (*method).to_owned())
}

pub fn verify(key: &[u8], snapshot: &Map<String, Value>) -> bool {
    snapshot
        .get("checksum")
        .and_then(Value::as_str)
        .is_some_and(|checksum| checksum::verify(key, snapshot, checksum))
}
