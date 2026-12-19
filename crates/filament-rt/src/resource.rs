use std::future::Future;

use laravel::http::Request;
use livewire::Cx;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::form::{Form, SelectOption};
use crate::panel::Panel;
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

    fn avatar(user: &Self::User) -> impl Future<Output = laravel::Result<String>> + Send;
}

pub trait FormData: Serialize + DeserializeOwned + Default + Clone + Send + Sync + 'static {}

impl<T: Serialize + DeserializeOwned + Default + Clone + Send + Sync + 'static> FormData for T {}

pub struct Pages {
    pub list: &'static str,
    pub create: &'static str,
    pub edit: &'static str,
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

    fn form() -> Form;

    fn table() -> Table;

    fn key(record: &Self::Record) -> u64;

    fn find(key: u64) -> impl Future<Output = laravel::Result<Option<Self::Record>>> + Send;

    fn records(query: &TableQuery) -> impl Future<Output = laravel::Result<Records<Self::Record>>> + Send;

    fn cells(record: &Self::Record) -> Vec<String>;

    fn fill(record: &Self::Record) -> Self::Data;

    fn validate(data: &Self::Data) -> Vec<(String, String)>;

    fn create(data: &Self::Data) -> impl Future<Output = laravel::Result<Self::Record>> + Send;

    fn save(record: Self::Record, data: &Self::Data) -> impl Future<Output = laravel::Result<Self::Record>> + Send;

    fn delete(record: Self::Record) -> impl Future<Output = laravel::Result<()>> + Send;

    fn can(user: &<Self::Admin as Admin>::User, ability: Ability) -> impl Future<Output = laravel::Result<bool>> + Send;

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

    fn list_url() -> String {
        laravel::url::to(&format!("{}/{}", <Self::Admin as Admin>::panel().path, Self::SLUG))
    }

    fn create_url() -> String {
        laravel::url::to(&format!("{}/{}/create", <Self::Admin as Admin>::panel().path, Self::SLUG))
    }

    fn edit_url(key: u64) -> String {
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
