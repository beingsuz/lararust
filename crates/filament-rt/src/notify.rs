use std::collections::HashMap;
use std::sync::OnceLock;

use indexmap::IndexMap;
use laravel::http::{Next, Request, Response};
use laravel::view::View;
use livewire::{Cx, PropertyError, UrlProperty, WireError};
use rand::RngExt;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::wire;

const MAILBOX: &str = "filament.notifications.native";
const BATCH: &str = "filament.notifications.batch";
const COLLECTION: &str = "Filament\\Notifications\\Collection";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Notification {
    pub id: String,
    pub actions: Vec<Value>,
    pub body: Option<String>,
    pub color: Option<String>,
    pub duration: i64,
    pub icon: Option<String>,
    #[serde(rename = "iconColor")]
    pub icon_color: Option<String>,
    #[serde(rename = "iconSize")]
    pub icon_size: Option<String>,
    pub status: Option<String>,
    pub title: Option<String>,
    pub view: Option<String>,
    #[serde(rename = "viewData")]
    pub view_data: Vec<Value>,
}

static ICONS: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();

pub fn register_icons(icons: &[(&'static str, &'static str)]) {
    let mut all: HashMap<&'static str, &'static str> = STATUS_ICONS.iter().copied().collect();
    all.extend(icons.iter().copied());
    let _ = ICONS.set(all);
}

const STATUS_ICONS: &[(&str, &str)] = &[
    ("heroicon-o-check-circle", "<svg xmlns=\"http://www.w3.org/2000/svg\" fill=\"none\" viewBox=\"0 0 24 24\" stroke-width=\"1.5\" stroke=\"currentColor\" aria-hidden=\"true\" data-slot=\"icon\">\n<path stroke-linecap=\"round\" stroke-linejoin=\"round\" d=\"M9 12.75 11.25 15 15 9.75M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0Z\"/>\n</svg>"),
    ("heroicon-o-x-circle", "<svg xmlns=\"http://www.w3.org/2000/svg\" fill=\"none\" viewBox=\"0 0 24 24\" stroke-width=\"1.5\" stroke=\"currentColor\" aria-hidden=\"true\" data-slot=\"icon\">\n<path stroke-linecap=\"round\" stroke-linejoin=\"round\" d=\"m9.75 9.75 4.5 4.5m0-4.5-4.5 4.5M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0Z\"/>\n</svg>"),
];

fn icon_svg(name: &str) -> &'static str {
    ICONS.get().and_then(|icons| icons.get(name).copied()).or_else(|| STATUS_ICONS.iter().find(|(n, _)| *n == name).map(|(_, s)| *s)).unwrap_or("<svg></svg>")
}

fn uuid() -> String {
    let bytes: [u8; 16] = rand::rng().random();
    let h = hex::encode(bytes);
    format!("{}-{}-4{}-a{}-{}", &h[..8], &h[8..12], &h[13..16], &h[17..20], &h[20..32])
}

impl Notification {
    pub fn make(title: impl Into<String>) -> Self {
        Notification {
            id: uuid(),
            actions: Vec::new(),
            body: None,
            color: None,
            duration: 6000,
            icon: None,
            icon_color: None,
            icon_size: None,
            status: None,
            title: Some(title.into()),
            view: None,
            view_data: Vec::new(),
        }
    }

    pub fn success(mut self) -> Self {
        self.status = Some("success".into());
        self.icon.get_or_insert_with(|| "heroicon-o-check-circle".into());
        self.icon_color = Some("success".into());
        self
    }

    pub fn danger(mut self) -> Self {
        self.status = Some("danger".into());
        self.icon.get_or_insert_with(|| "heroicon-o-x-circle".into());
        self.icon_color = Some("danger".into());
        self
    }

    pub fn body(mut self, body: impl Into<String>) -> Self {
        self.body = Some(body.into());
        self
    }

    pub fn icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    pub fn duration(mut self, duration: i64) -> Self {
        self.duration = duration;
        self
    }

    pub fn send(self, cx: &Cx<'_>) -> laravel::Result<()> {
        let session = cx.request().session()?;
        let batch = laravel::context::get_hidden::<String>(BATCH).unwrap_or_else(|| {
            let bytes: [u8; 20] = rand::rng().random();
            let batch = hex::encode(bytes);
            laravel::context::add_hidden(BATCH, &batch);
            batch
        });
        let mut entries: Vec<(Option<String>, Notification)> = session.get(MAILBOX).unwrap_or_default();
        entries.push((Some(batch), self));
        let start = entries.len().saturating_sub(50);
        session.put(MAILBOX, &entries[start..]);
        Ok(())
    }

    fn view(&self) -> Value {
        let status = self.status.clone().unwrap_or_else(|| "success".into());
        let class = format!("fi-color fi-color-{} fi-no-notification-icon fi-icon fi-size-md", self.icon_color.clone().unwrap_or_else(|| status.clone()));
        json!({
            "id": self.id,
            "duration": self.duration,
            "status": status,
            "title": self.title,
            "body": self.body,
            "icon": crate::panel::icon(icon_svg(self.icon.as_deref().unwrap_or("heroicon-o-check-circle")), &class),
        })
    }
}

fn pull(cx: &Cx<'_>, batches: Option<&[String]>) -> laravel::Result<Vec<Notification>> {
    let session = cx.request().session()?;
    let entries: Vec<(Option<String>, Notification)> = session.get(MAILBOX).unwrap_or_default();
    let (taken, kept): (Vec<_>, Vec<_>) = entries.into_iter().partition(|(batch, _)| match (batches, batch) {
        (None, _) | (_, None) => true,
        (Some(wanted), Some(batch)) => wanted.contains(batch),
    });
    if !taken.is_empty() {
        if kept.is_empty() {
            session.forget(MAILBOX);
        } else {
            session.put(MAILBOX, &kept);
        }
    }
    Ok(taken.into_iter().map(|(_, n)| n).collect())
}

#[laravel::http::middleware]
pub async fn publish(request: Request, next: Next) -> laravel::Result<Response> {
    let response = next.run(request).await;
    let Some(batch) = laravel::context::get_hidden::<String>(BATCH) else { return Ok(response) };
    let is_json = response.headers().get("content-type").and_then(|v| v.to_str().ok()).is_some_and(|v| v.starts_with("application/json"));
    if !is_json {
        return Ok(response);
    }
    let (mut parts, body) = response.into_http().into_parts();
    let bytes = laravel::axum::body::to_bytes(body, usize::MAX).await.map_err(|e| laravel::abort_with(500, e.to_string()))?;
    let mut payload: Map<String, Value> = match serde_json::from_slice(&bytes) {
        Ok(Value::Object(map)) if map.contains_key("components") => map,
        _ => return Ok(Response::new(laravel::axum::http::Response::from_parts(parts, laravel::axum::body::Body::from(bytes)))),
    };
    let redirects = payload["components"].as_array().into_iter().flatten().any(|c| c.get("effects").and_then(|e| e.get("redirect")).is_some_and(|r| !r.is_null()));
    payload.insert("filamentNotificationBatch".into(), Value::String(batch.clone()));
    payload.insert("filamentNotifications".into(), Value::Bool(true));
    parts.headers.insert("x-filament-notifications", batch.parse().map_err(|_| laravel::abort(500))?);
    if redirects {
        parts.headers.insert("x-filament-notifications-redirect", laravel::axum::http::HeaderValue::from_static("true"));
    }
    parts.headers.remove("content-length");
    let body = serde_json::to_vec(&payload).unwrap_or_default();
    Ok(Response::new(laravel::axum::http::Response::from_parts(parts, laravel::axum::body::Body::from(body))))
}

#[derive(Default)]
pub struct Notifications {
    notifications: IndexMap<String, Notification>,
    pulled: bool,
}

impl Notifications {
    fn push(&mut self, notification: Notification) {
        self.notifications.shift_remove(&notification.id);
        self.notifications.insert(notification.id.clone(), notification);
    }
}

impl livewire::State for Notifications {
    const NAME: &'static str = "Filament\\Livewire\\Notifications";
    const URLS: &'static [UrlProperty] = &[];

    fn state_dehydrate(&self) -> Map<String, Value> {
        let items: Map<String, Value> = self.notifications.iter().map(|(id, n)| (id.clone(), wire::dehydrate(n))).collect();
        let collection = if items.is_empty() { Value::Array(Vec::new()) } else { Value::Object(items) };
        let mut data = Map::new();
        data.insert("isFilamentNotificationsComponent".into(), Value::Bool(true));
        data.insert("notifications".into(), json!([collection, {"class": COLLECTION, "s": "wrbl"}]));
        data.insert("hasPulledNotificationsOnMount".into(), Value::Bool(self.pulled));
        data
    }

    fn state_hydrate(&mut self, mut data: Map<String, Value>) -> Result<(), WireError> {
        if let Some(Value::Array(mut tuple)) = data.remove("notifications")
            && !tuple.is_empty()
            && let Value::Object(items) = tuple.swap_remove(0)
        {
            for (id, item) in items {
                self.notifications.insert(id, wire::hydrate(item)?);
            }
        }
        self.pulled = data.remove("hasPulledNotificationsOnMount").and_then(|v| v.as_bool()).unwrap_or(false);
        Ok(())
    }

    async fn state_load(&mut self) -> laravel::Result<()> {
        Ok(())
    }

    fn state_update(&mut self, property: &str, _path: &[&str], _value: Value) -> Result<(), PropertyError> {
        Err(PropertyError::Locked(property.to_owned()))
    }

    fn state_assign(&mut self, _property: &str, _value: Value) -> Result<bool, WireError> {
        Ok(false)
    }

    fn field_name(_property: &str) -> Option<&'static str> {
        None
    }

    fn paginators(&mut self) -> Option<&mut livewire::Paginators> {
        None
    }
}

fn is_document(request: &Request) -> bool {
    let header = |name: &str| request.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_owned);
    header("sec-fetch-dest").as_deref() == Some("document") && header("x-livewire-navigate").is_none() && header("x-livewire").is_none()
}

impl livewire::Component for Notifications {
    async fn on_mount(&mut self, cx: &mut Cx<'_>, _params: &Map<String, Value>) -> laravel::Result<()> {
        if is_document(cx.request()) {
            for notification in pull(cx, None)? {
                self.push(notification);
            }
            self.pulled = true;
        }
        Ok(())
    }

    async fn on_boot(&mut self, _cx: &mut Cx<'_>) -> laravel::Result<()> {
        Ok(())
    }

    async fn on_hydrate(&mut self, _cx: &mut Cx<'_>) -> laravel::Result<()> {
        Ok(())
    }

    async fn on_dehydrate(&mut self, _cx: &mut Cx<'_>) -> laravel::Result<()> {
        Ok(())
    }

    async fn on_updating(&mut self, _cx: &mut Cx<'_>, _path: &str, _value: &Value) -> laravel::Result<()> {
        Ok(())
    }

    async fn on_updated(&mut self, _cx: &mut Cx<'_>, _path: &str, _value: &Value) -> laravel::Result<()> {
        Ok(())
    }

    async fn on_call(&mut self, cx: &mut Cx<'_>, method: &str, params: Vec<Value>) -> laravel::Result<Option<Value>> {
        let strings = |value: Option<&Value>| -> Vec<String> { value.and_then(Value::as_array).into_iter().flatten().filter_map(|v| v.as_str().map(str::to_owned)).collect() };
        match method {
            "pullNotifications" | "pullNotificationsFromSession" => {
                let batches = strings(params.first());
                if batches.len() > 50 || batches.iter().any(|b| b.len() != 40 || !b.bytes().all(|c| c.is_ascii_hexdigit())) {
                    return Err(laravel::abort(419));
                }
                for notification in pull(cx, Some(&batches))? {
                    self.push(notification);
                }
            }
            "pushNotificationFromEvent" => {
                let notification = params.first().cloned().map(wire::hydrate::<Notification>).transpose().map_err(|_| laravel::abort(419))?.ok_or_else(|| laravel::abort(419))?;
                self.push(notification);
            }
            "removeNotification" => {
                if let Some(id) = params.first().and_then(Value::as_str) {
                    self.notifications.shift_remove(id);
                }
            }
            "removeNotifications" => {
                for id in strings(params.first()) {
                    self.notifications.shift_remove(&id);
                }
            }
            _ => return Ok(None),
        }
        Ok(Some(Value::Null))
    }

    fn listeners() -> &'static [(&'static str, &'static str)] {
        &[("notificationsSent", "pullNotifications"), ("notificationSent", "pushNotificationFromEvent"), ("notificationClosed", "removeNotification"), ("notificationsClosed", "removeNotifications")]
    }

    fn renderless(_method: &str) -> bool {
        false
    }

    async fn on_render(&mut self, _cx: &mut Cx<'_>) -> laravel::Result<View> {
        let items: Vec<Value> = self.notifications.values().map(Notification::view).collect();
        Ok(laravel::view::view("filament.notifications", json!({"notifications": items, "pulled": self.pulled})))
    }

    async fn on_rendered(&mut self, _cx: &mut Cx<'_>, _html: &str) -> laravel::Result<()> {
        Ok(())
    }

    fn on_exception(&mut self, _cx: &mut Cx<'_>, _error: &laravel::Error) -> bool {
        false
    }
}
