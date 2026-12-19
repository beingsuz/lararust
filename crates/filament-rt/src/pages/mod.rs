mod list;
mod record;

pub use list::ListPage;
pub use record::{CreatePage, EditPage};

use livewire::{Cx, WireError};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::resource::{Ability, Admin, Resource, title};
use crate::wire;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MountedAction {
    pub name: String,
    #[serde(deserialize_with = "map")]
    pub arguments: Map<String, Value>,
    #[serde(deserialize_with = "map")]
    pub context: Map<String, Value>,
    #[serde(rename = "hasUnsavedChangesAlert")]
    pub has_unsaved_changes_alert: bool,
}

fn map<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Map<String, Value>, D::Error> {
    match Value::deserialize(deserializer)? {
        Value::Object(map) => Ok(map),
        Value::Array(items) if items.is_empty() => Ok(Map::new()),
        Value::Null => Ok(Map::new()),
        _ => Err(serde::de::Error::custom("expected an associative array")),
    }
}

pub(super) fn actions_state(data: &mut Map<String, Value>, mounted: &[MountedAction], discovered: &[&str]) {
    data.insert("mountedActions".into(), wire::dehydrate(&mounted));
    for key in ["defaultAction", "defaultActionArguments", "defaultActionContext", "defaultTableAction", "defaultTableActionRecord", "defaultTableActionArguments", "defaultActionComponent"] {
        data.insert(key.into(), Value::Null);
    }
    data.insert("hasDefaultActionMounted".into(), Value::Bool(false));
    data.insert("hasDefaultTableActionMounted".into(), Value::Bool(false));
    data.insert("componentFileAttachments".into(), wire::arr(json!([])));
    data.insert("areSchemaStateUpdateHooksDisabledForTesting".into(), Value::Bool(false));
    data.insert("discoveredSchemaNames".into(), wire::arr(json!(discovered)));
    data.insert("loadedLazySchemas".into(), wire::arr(json!([])));
}

pub(super) fn hydrate_mounted(data: &mut Map<String, Value>) -> Result<Vec<MountedAction>, WireError> {
    match data.remove("mountedActions") {
        Some(value) => wire::hydrate(value),
        None => Ok(Vec::new()),
    }
}

pub(super) async fn authorize<R: Resource>(cx: &Cx<'_>, ability: Ability) -> laravel::Result<<R::Admin as Admin>::User> {
    let user = <R::Admin as Admin>::user(cx.request()).await?.ok_or_else(|| laravel::abort(401))?;
    if !<R::Admin as Admin>::can_access(&user).await? || !R::can_access(&user).await? {
        return Err(laravel::abort(403));
    }
    if ability != Ability::ViewAny && !R::can(&user, ability).await? {
        let page = cx.is_mounting() && matches!(ability, Ability::Create | Ability::Update);
        return Err(laravel::abort(if page { 404 } else { 403 }));
    }
    Ok(user)
}

pub(super) fn actor<'a, R: Resource>(cx: &'a Cx<'_>, user: &<R::Admin as Admin>::User) -> crate::resource::Actor<'a> {
    crate::resource::Actor { request: cx.request(), user: <R::Admin as Admin>::key(user) }
}

pub(super) fn header_key(names: &[&str]) -> String {
    let items: String = names.iter().enumerate().map(|(i, name)| format!("i:{i};s:{}:\"{name}\";", name.len())).collect();
    format!("{:x}", md5::compute(format!("a:{}:{{{items}}}", names.len())))
}

pub(super) fn record_action_key(key: &str) -> String {
    format!("{:x}", md5::compute(format!("a:2:{{s:9:\"recordKey\";s:{}:\"{key}\";s:5:\"table\";b:1;}}", key.len())))
}

pub(super) fn page_context<R: Resource>(cx: &Cx<'_>, page_class: &str, heading: String, crumb: &str) -> Value {
    json!({
        "id": cx.id(),
        "base": laravel::url::to(""),
        "resource": {"slug": R::SLUG, "plural": R::PLURAL},
        "page_class": page_class,
        "record_class": "",
        "heading": heading,
        "breadcrumbs": [{"label": title(R::PLURAL), "url": R::list_url()}, {"label": crumb, "url": null}],
        "header_actions": [],
        "header_actions_key": header_key(&[]),
        "modal": null,
    })
}

pub(super) struct Modal<'a> {
    pub name: &'a str,
    pub heading: String,
}

pub(super) fn modal_html(cx: &Cx<'_>, modal: Option<Modal<'_>>) -> laravel::Result<String> {
    let modal = modal.map(|m| json!({"name": m.name, "heading": m.heading, "description": "Are you sure you would like to do this?", "submit": "Delete"}));
    Ok(laravel::view::view("filament.action_modals", json!({"id": cx.id(), "modal": modal})).render()?.into_string())
}

pub(super) fn sync_modals(cx: &mut Cx<'_>, mounted: usize) {
    let index = if mounted == 0 { Value::Null } else { json!(mounted - 1) };
    let id = cx.id().to_owned();
    cx.dispatch("sync-action-modals", json!({"id": id, "newActionNestingIndex": index, "shouldOverlayParentActions": false}));
}

pub(super) fn clear_defaults(data: &mut Map<String, Value>) {
    for key in ["defaultAction", "defaultActionArguments", "defaultActionContext"] {
        data.insert(key.into(), wire::arr(json!([])));
    }
}

const ERROR_NOTIFICATIONS: &str = "            <script>\n                window.filamentErrorNotifications = JSON.parse('{\\u0022419\\u0022:{\\u0022title\\u0022:null,\\u0022body\\u0022:null,\\u0022isHidden\\u0022:false,\\u0022isDisabled\\u0022:true},\\u0022\\u0022:{\\u0022title\\u0022:\\u0022Error while loading page\\u0022,\\u0022body\\u0022:\\u0022There was an error while attempting to load this page. Please try again later.\\u0022,\\u0022isHidden\\u0022:false,\\u0022isDisabled\\u0022:false}}')            </script>\n            ";

pub(super) fn error_notifications(cx: &mut Cx<'_>) {
    cx.script("1836502404-2", ERROR_NOTIFICATIONS);
}

pub(super) fn string_param(params: &[Value], index: usize) -> Option<String> {
    match params.get(index)? {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}
