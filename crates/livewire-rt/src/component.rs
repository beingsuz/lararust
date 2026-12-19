use std::fmt;
use std::future::Future;

use laravel::view::View;
use serde_json::{Map, Value};

use crate::cx::Cx;
use crate::pagination::Paginators;
use crate::wire::WireError;

#[derive(Debug, Clone, Copy)]
pub struct UrlProperty {
    pub property: &'static str,
    pub alias: Option<&'static str>,
    pub history: bool,
    pub keep: bool,
    pub except: Option<&'static str>,
    pub nullable: bool,
}

#[derive(Debug)]
pub enum PropertyError {
    NotFound(String),
    Locked(String),
    Wire(String, WireError),
}

impl fmt::Display for PropertyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(name) => write!(f, "Property [${name}] not found on component"),
            Self::Locked(name) => write!(f, "Cannot update locked property: [{name}]"),
            Self::Wire(name, error) => write!(f, "Cannot set property [{name}]: {error}"),
        }
    }
}

impl std::error::Error for PropertyError {}

pub trait State: Default + Send + Sync + 'static {
    const NAME: &'static str;
    const URLS: &'static [UrlProperty] = &[];

    fn state_dehydrate(&self) -> Map<String, Value>;

    fn state_hydrate(&mut self, data: Map<String, Value>) -> Result<(), WireError>;

    fn state_load(&mut self) -> impl Future<Output = laravel::Result<()>> + Send;

    fn state_update(&mut self, property: &str, path: &[&str], value: Value) -> Result<(), PropertyError>;

    fn state_assign(&mut self, property: &str, value: Value) -> Result<bool, WireError>;

    fn field_name(property: &str) -> Option<&'static str>;

    fn state_get(&self, property: &str) -> Option<Value> {
        let _ = property;
        None
    }

    fn paginators(&mut self) -> Option<&mut Paginators>;
}

pub trait Component: State {
    fn mount_params() -> &'static [&'static str] {
        &[]
    }

    fn on_mount(&mut self, cx: &mut Cx<'_>, params: &Map<String, Value>) -> impl Future<Output = laravel::Result<()>> + Send;

    fn on_boot(&mut self, cx: &mut Cx<'_>) -> impl Future<Output = laravel::Result<()>> + Send;

    fn on_hydrate(&mut self, cx: &mut Cx<'_>) -> impl Future<Output = laravel::Result<()>> + Send;

    fn on_dehydrate(&mut self, cx: &mut Cx<'_>) -> impl Future<Output = laravel::Result<()>> + Send;

    fn on_updating(&mut self, cx: &mut Cx<'_>, path: &str, value: &Value) -> impl Future<Output = laravel::Result<()>> + Send;

    fn on_updated(&mut self, cx: &mut Cx<'_>, path: &str, value: &Value) -> impl Future<Output = laravel::Result<()>> + Send;

    fn on_call(
        &mut self,
        cx: &mut Cx<'_>,
        method: &str,
        params: Vec<Value>,
    ) -> impl Future<Output = laravel::Result<Option<Value>>> + Send;

    fn listeners() -> &'static [(&'static str, &'static str)];

    fn renderless(method: &str) -> bool;

    fn on_render(&mut self, cx: &mut Cx<'_>) -> impl Future<Output = laravel::Result<View>> + Send;

    fn on_rendered(&mut self, cx: &mut Cx<'_>, html: &str) -> impl Future<Output = laravel::Result<()>> + Send;

    fn on_exception(&mut self, cx: &mut Cx<'_>, error: &laravel::Error) -> bool;

    fn placeholder() -> Option<&'static str> {
        None
    }
}
