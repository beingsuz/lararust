use std::sync::{Arc, Mutex};

use indexmap::IndexMap;
use laravel::prelude::*;
use laravel::validation::{Validate, ValidationError};
use serde::Serialize;
use serde_json::Value;

use crate::effects::{Dispatch, Effects, Js};

pub type ErrorBag = IndexMap<String, Vec<String>>;

#[derive(Debug, Clone)]
pub struct ChildRequest {
    pub name: String,
    pub params: serde_json::Map<String, Value>,
    pub key: String,
}

pub struct Cx<'r> {
    request: &'r Request,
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
}

impl<'r> Cx<'r> {
    pub(crate) fn new(request: &'r Request, id: String, name: &'static str, mounting: bool) -> Self {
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
        }
    }

    pub fn request(&self) -> &'r Request {
        self.request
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

    pub fn skip_render(&mut self) {
        self.skip_render = true;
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
}
