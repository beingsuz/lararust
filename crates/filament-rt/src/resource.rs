use std::future::Future;

use laravel::http::Request;
use livewire::Cx;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::form::{Field, Form, Operation, SelectOption};
use crate::panel::{NavState, Panel};
use crate::table::{Records, Table, TableQuery};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ability {
    ViewAny,
    View,
    Create,
    Update,
    Delete,
    DeleteAny,
}

pub trait Admin: Send + Sync + 'static {
    type User: Send + Sync + 'static;

    fn panel() -> &'static Panel;

    fn user(request: &Request) -> impl Future<Output = laravel::Result<Option<Self::User>>> + Send;

    fn can_access(user: &Self::User) -> impl Future<Output = laravel::Result<bool>> + Send;

    fn name(user: &Self::User) -> String;

    fn key(user: &Self::User) -> u64;

    fn avatar(user: &Self::User) -> impl Future<Output = laravel::Result<String>> + Send;

    fn navigation(user: &Self::User) -> impl Future<Output = laravel::Result<Vec<NavState>>> + Send;
}

pub trait FormData: Serialize + DeserializeOwned + Default + Clone + Send + Sync + 'static {}

impl<T: Serialize + DeserializeOwned + Default + Clone + Send + Sync + 'static> FormData for T {}

pub struct Pages {
    pub list: &'static str,
    pub create: &'static str,
    pub edit: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordKey {
    Int(u64),
    Text(String),
}

impl RecordKey {
    pub fn wire(&self) -> serde_json::Value {
        match self {
            RecordKey::Int(key) => serde_json::Value::from(*key),
            RecordKey::Text(key) => serde_json::Value::String(key.clone()),
        }
    }

    pub fn from_wire(value: &serde_json::Value) -> Option<Self> {
        match value {
            serde_json::Value::Number(n) => n.as_u64().map(RecordKey::Int),
            serde_json::Value::String(s) => Some(RecordKey::Text(s.clone())),
            _ => None,
        }
    }
}

impl std::fmt::Display for RecordKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RecordKey::Int(key) => write!(f, "{key}"),
            RecordKey::Text(key) => f.write_str(key),
        }
    }
}

pub struct Actor<'a> {
    pub request: &'a Request,
    pub user: u64,
}

impl Actor<'_> {
    pub fn url(&self) -> String {
        self.request.header("referer").map(str::to_owned).unwrap_or_else(|| self.request.full_url())
    }
}

pub struct DeleteHook {
    pub cancelled: bool,
}

pub trait Resource: Send + Sync + 'static {
    type Admin: Admin;
    type Data: FormData;
    type Record: Send + Sync + Clone + 'static;

    const SLUG: &'static str;
    const MODEL: &'static str;
    const LABEL: &'static str;
    const PLURAL: &'static str;
    const PAGES: Pages;
    const HAS_RELATIONS: bool = false;

    fn form() -> Form;

    fn table() -> Table;

    fn key(record: &Self::Record) -> RecordKey;

    fn find(key: &str) -> impl Future<Output = laravel::Result<Option<Self::Record>>> + Send;

    fn records(query: &TableQuery) -> impl Future<Output = laravel::Result<Records<Self::Record>>> + Send;

    fn cells(record: &Self::Record) -> Vec<String>;

    fn fill(record: &Self::Record) -> impl Future<Output = laravel::Result<Self::Data>> + Send;

    fn validate(data: &Self::Data, operation: Operation, record: Option<&Self::Record>) -> impl Future<Output = laravel::Result<Vec<(String, String)>>> + Send;

    fn create(data: &Self::Data, actor: &Actor<'_>) -> impl Future<Output = laravel::Result<Self::Record>> + Send;

    fn save(record: Self::Record, data: &Self::Data, actor: &Actor<'_>) -> impl Future<Output = laravel::Result<Self::Record>> + Send;

    fn delete(record: Self::Record, actor: &Actor<'_>) -> impl Future<Output = laravel::Result<()>> + Send;

    fn can(user: &<Self::Admin as Admin>::User, ability: Ability) -> impl Future<Output = laravel::Result<bool>> + Send;

    fn can_access(user: &<Self::Admin as Admin>::User) -> impl Future<Output = laravel::Result<bool>> + Send {
        Self::can(user, Ability::ViewAny)
    }

    fn can_edit(user: &<Self::Admin as Admin>::User, record: &Self::Record) -> impl Future<Output = laravel::Result<bool>> + Send {
        let _ = record;
        Self::can(user, Ability::Update)
    }

    fn reactive(field: &mut Field, data: &Self::Data, operation: Operation, record: Option<&Self::Record>) -> impl Future<Output = laravel::Result<()>> + Send {
        let _ = (field, data, operation, record);
        async { Ok(()) }
    }

    fn field(name: &str, data: &Self::Data, operation: Operation, record: Option<&Self::Record>) -> impl Future<Output = laravel::Result<Field>> + Send {
        async move {
            let mut field = Self::form().field(name).cloned().unwrap_or_else(|| Field::new("", "", crate::form::Kind::TextInput));
            Self::reactive(&mut field, data, operation, record).await?;
            Ok(field)
        }
    }

    fn updated(data: &mut Self::Data, field: &str, old: Option<String>) {
        let _ = (data, field, old);
    }

    fn options(field: &str, search: Option<&str>, record: Option<&Self::Record>) -> impl Future<Output = laravel::Result<Vec<SelectOption>>> + Send {
        let _ = (field, search, record);
        async { Ok(Vec::new()) }
    }

    fn before_delete(record: &Self::Record, cx: &mut Cx<'_>, hook: &mut DeleteHook) -> impl Future<Output = laravel::Result<()>> + Send {
        let _ = (record, cx, hook);
        async { Ok(()) }
    }

    fn after_delete(record: &Self::Record, cx: &mut Cx<'_>) -> impl Future<Output = laravel::Result<()>> + Send {
        let _ = (record, cx);
        async { Ok(()) }
    }

    fn delete_visible(record: &Self::Record) -> impl Future<Output = laravel::Result<bool>> + Send {
        let _ = record;
        async { Ok(true) }
    }

    fn before_bulk_delete(records: &[Self::Record], cx: &mut Cx<'_>, hook: &mut DeleteHook) -> impl Future<Output = laravel::Result<()>> + Send {
        let _ = (records, cx, hook);
        async { Ok(()) }
    }

    fn list_url() -> String {
        laravel::url::to(&format!("{}/{}", <Self::Admin as Admin>::panel().path, Self::SLUG))
    }

    fn create_url() -> String {
        laravel::url::to(&format!("{}/{}/create", <Self::Admin as Admin>::panel().path, Self::SLUG))
    }

    fn edit_url(key: &RecordKey) -> String {
        laravel::url::to(&format!("{}/{}/{key}/edit", <Self::Admin as Admin>::panel().path, Self::SLUG))
    }
}

pub fn title(label: &str) -> String {
    label
        .split(' ')
        .map(|word| {
            let mut chars = word.chars();
            chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
        })
        .collect::<Vec<String>>()
        .join(" ")
}
