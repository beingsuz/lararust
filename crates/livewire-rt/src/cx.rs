use std::any::Any;
use std::collections::HashMap;
use std::ops::Deref;
use std::sync::{Arc, Mutex};

use indexmap::IndexMap;
use laravel::auth::{Auth, Authenticatable};
use laravel::axum::extract::FromRequestParts;
use laravel::axum::http::request::Parts;
use laravel::prelude::*;
use laravel::validation::{InvalidInput, Validate, ValidationError};
use serde::Serialize;
use serde_json::Value;

use crate::effects::{Dispatch, Download, Effects, Js};

pub type ErrorBag = IndexMap<String, Vec<String>>;

#[derive(Debug, Clone)]
pub struct ChildRequest {
    pub name: String,
    pub params: serde_json::Map<String, Value>,
    pub key: String,
}

pub struct Http {
    request: Request,
    parts: Parts,
}

impl Http {
    pub fn new(request: Request) -> Self {
        let (parts, body) = request.into_http().into_parts();
        let request = Request::from_http(laravel::axum::http::Request::from_parts(parts.clone(), body));
        Self { request, parts }
    }
}

impl Http {
    pub(crate) fn parts(&self) -> &Parts {
        &self.parts
    }

    pub(crate) fn original(&self, route: &OriginalRoute) -> Request {
        let mut parts = self.parts.clone();
        let query = parts.uri.query().map(|query| format!("?{query}")).unwrap_or_default();
        let path = format!("/{}", route.path.trim_start_matches('/'));
        if let Ok(uri) = format!("{path}{query}").parse() {
            parts.uri = uri;
        }
        if let Ok(method) = route.method.parse() {
            parts.method = method;
        }
        Request::from_http(laravel::axum::http::Request::from_parts(parts, laravel::axum::body::Body::empty()))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OriginalRoute {
    pub path: String,
    pub method: String,
    pub uri: Option<String>,
}

impl Deref for Http {
    type Target = Request;

    fn deref(&self) -> &Request {
        &self.request
    }
}

pub struct Cx<'r> {
    request: &'r Http,
    id: String,
    name: &'static str,
    mounting: bool,
    pub(crate) errors: ErrorBag,
    pub(crate) effects: Effects,
    pub(crate) skip_render: bool,
    pub(crate) children: IndexMap<String, (String, String)>,
    pub(crate) previous_children: IndexMap<String, (String, String)>,
    pub(crate) parent: Option<(String, String)>,
    pub(crate) pending: Arc<Mutex<Vec<ChildRequest>>>,
    pub(crate) memo: IndexMap<String, Value>,
    pub(crate) scripts: Vec<String>,
    computed: HashMap<&'static str, Arc<dyn Any + Send + Sync>>,
    pub(crate) layout: serde_json::Map<String, Value>,
}

impl<'r> Cx<'r> {
    pub(crate) fn new(request: &'r Http, id: String, name: &'static str, mounting: bool) -> Self {
        Self {
            request,
            id,
            name,
            mounting,
            errors: ErrorBag::new(),
            effects: Effects::default(),
            skip_render: false,
            children: IndexMap::new(),
            previous_children: IndexMap::new(),
            parent: None,
            pending: Arc::default(),
            memo: IndexMap::new(),
            scripts: Vec::new(),
            computed: HashMap::new(),
            layout: serde_json::Map::new(),
        }
    }

    pub fn layout(&mut self, key: &str, value: impl Serialize) {
        self.layout.insert(key.to_owned(), serde_json::to_value(value).unwrap_or(Value::Null));
    }

    pub fn request(&self) -> &'r Request {
        &self.request.request
    }

    pub(crate) fn http(&self) -> &'r Http {
        self.request
    }

    pub async fn auth<U: Authenticatable>(&self) -> laravel::Result<Auth<U>> {
        let mut parts = self.request.parts.clone();
        Auth::<U>::from_request_parts(&mut parts, &()).await
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    pub fn is_mounting(&self) -> bool {
        self.mounting
    }

    pub fn redirect(&mut self, url: impl Into<String>) {
        self.effects.redirect = Some(url.into());
        self.skip_render = true;
    }

    pub fn navigate(&mut self, url: impl Into<String>) {
        self.redirect(url);
        self.effects.redirect_using_navigate = Some(true);
    }

    pub fn dispatch(&mut self, name: impl Into<String>, params: impl Serialize) -> &mut Dispatch {
        self.effects.dispatches.push(Dispatch::new(name.into(), params));
        self.effects.dispatches.last_mut().expect("pushed")
    }

    pub fn js(&mut self, expression: impl Into<String>, params: impl Serialize) {
        self.effects.xjs.push(Js::new(expression.into(), params));
    }

    pub fn download(&mut self, name: impl Into<String>, content: impl AsRef<[u8]>) {
        self.effects.download = Some(Download::new(name, content, None));
    }

    pub fn download_as(&mut self, name: impl Into<String>, content: impl AsRef<[u8]>, content_type: impl Into<String>) {
        self.effects.download = Some(Download::new(name, content, Some(content_type.into())));
    }

    pub async fn download_response(&mut self, response: impl IntoResponse) -> laravel::Result<()> {
        let (parts, body) = response.into_response().into_http().into_parts();
        let header = |name| parts.headers.get(name).and_then(|value| value.to_str().ok()).map(str::to_owned);
        let name = crate::effects::disposition_filename(&header("content-disposition").unwrap_or_default());
        let content_type = header("content-type");
        let bytes = laravel::axum::body::to_bytes(body, usize::MAX).await.map_err(|e| laravel::abort_with(500, e.to_string()))?;
        self.effects.download = Some(Download::new(name, bytes, content_type));
        Ok(())
    }

    pub fn partial(&mut self, name: impl Into<String>, html: impl Into<String>) {
        self.effects.partials.insert(name.into(), html.into());
    }

    pub fn memo(&mut self, key: impl Into<String>, value: Value) {
        self.memo.insert(key.into(), value);
    }

    pub fn memo_value(&self, key: &str) -> Option<&Value> {
        self.memo.get(key)
    }

    pub fn script(&mut self, key: impl Into<String>, html: impl Into<String>) {
        let key = key.into();
        if !self.scripts.contains(&key) {
            self.effects.scripts.insert(key.clone(), html.into());
            self.scripts.push(key);
        }
    }

    pub fn skip_render(&mut self) {
        self.skip_render = true;
    }

    pub fn forget(&mut self, computed: &str) {
        self.computed.remove(computed);
    }

    #[doc(hidden)]
    pub fn __cached<T: Any + Send + Sync>(&self, name: &str) -> Option<Arc<T>> {
        self.computed.get(name).cloned().and_then(|value| value.downcast::<T>().ok())
    }

    #[doc(hidden)]
    pub fn __cache<T: Any + Send + Sync>(&mut self, name: &'static str, value: Arc<T>) {
        self.computed.insert(name, value);
    }

    pub fn errors(&self) -> &ErrorBag {
        &self.errors
    }

    pub fn add_error(&mut self, field: impl Into<String>, message: impl Into<String>) {
        self.errors.entry(field.into()).or_default().push(message.into());
    }

    pub fn reset_errors(&mut self) {
        self.errors.clear();
    }

    pub fn reset_error(&mut self, field: &str) {
        self.errors.shift_remove(field);
    }

    pub async fn validate_with_uploads<T: Validate + Sync>(
        &mut self,
        input: &T,
        uploads: &[(&str, &[crate::upload::TemporaryUpload], crate::upload::UploadRules)],
    ) -> laravel::Result<()> {
        let mut invalid = match input.validate().await {
            Ok(()) => laravel::validation::InvalidInput::new(),
            Err(ValidationError::Invalid(invalid)) => invalid,
            Err(ValidationError::Failed(error)) => return Err(error),
        };
        for (field, files, rules) in uploads {
            for (path, message) in rules.check(field, files) {
                invalid.add(path, message);
            }
        }
        if invalid.is_empty() {
            self.errors.clear();
            Ok(())
        } else {
            Err(invalid.into())
        }
    }

    pub async fn validate_with_rules<T: Validate + Sync>(
        &mut self,
        input: &T,
        rules: &laravel::validation::Rules,
        data: &serde_json::Map<String, Value>,
        order: &[&str],
        uploads: &[(&str, &[crate::upload::TemporaryUpload], crate::upload::UploadRules)],
    ) -> laravel::Result<()> {
        let mut found: Vec<(String, Vec<String>)> = Vec::new();
        for (field, files, rules) in uploads {
            for (path, message) in rules.check(field, files) {
                found.push((path, vec![message]));
            }
        }
        for result in [input.validate().await, rules.validate(data).await] {
            match result {
                Ok(()) => {}
                Err(ValidationError::Invalid(invalid)) => {
                    for (path, messages) in invalid.errors() {
                        match found.iter_mut().find(|(p, _)| p == path) {
                            Some((_, existing)) => existing.extend(messages.iter().cloned()),
                            None => found.push((path.clone(), messages.clone())),
                        }
                    }
                }
                Err(ValidationError::Failed(error)) => return Err(error),
            }
        }
        found.sort_by_key(|(path, _)| order.iter().position(|o| o == path).unwrap_or(usize::MAX));
        let mut invalid = InvalidInput::new();
        for (path, messages) in found {
            for message in messages {
                invalid.add(path.clone(), message);
            }
        }
        if invalid.is_empty() {
            self.errors.clear();
            Ok(())
        } else {
            Err(invalid.into())
        }
    }

    pub async fn validate<T: Validate + Sync>(&mut self, input: &T) -> laravel::Result<()> {
        match input.validate().await {
            Ok(()) => {
                self.errors.clear();
                Ok(())
            }
            Err(ValidationError::Invalid(invalid)) => Err(invalid.into()),
            Err(ValidationError::Failed(error)) => Err(error),
        }
    }

    pub async fn validate_only<T: Validate + Sync>(&mut self, input: &T, field: &str) -> laravel::Result<()> {
        let nested = format!("{field}.");
        let found: Vec<(String, Vec<String>)> = match input.validate().await {
            Ok(()) => Vec::new(),
            Err(ValidationError::Invalid(invalid)) => invalid
                .errors()
                .iter()
                .filter(|(key, _)| *key == field || key.starts_with(&nested))
                .map(|(key, messages)| (key.clone(), messages.clone()))
                .collect(),
            Err(ValidationError::Failed(error)) => return Err(error),
        };
        self.errors.retain(|key, _| key != field && !key.starts_with(&nested));
        if found.is_empty() {
            return Ok(());
        }
        let mut invalid = InvalidInput::new();
        for (key, messages) in self.errors.iter().map(|(k, v)| (k.clone(), v.clone())).chain(found) {
            for message in messages {
                invalid.add(key.clone(), message);
            }
        }
        Err(invalid.into())
    }
}

pub fn rule_number(text: Option<&str>) -> laravel::Result<laravel::validation::Number> {
    let text = text.map(str::trim).unwrap_or_default();
    match (text.parse::<i64>(), text.parse::<f64>()) {
        (Ok(whole), _) => Ok(whole.into()),
        (_, Ok(fraction)) if fraction.is_finite() => Ok(fraction.into()),
        _ => Err(laravel::Error::msg(format!("validation bound `{text}` is not a number"))),
    }
}
