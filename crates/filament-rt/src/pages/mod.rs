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
    if !<R::Admin as Admin>::can_access(&user).await? || !R::can(&user, ability).await? {
        return Err(laravel::abort(403));
    }
    Ok(user)
}

pub(super) fn header_key(id: &str) -> String {
    format!("{:x}", md5::compute(id))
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
        "header_actions_key": header_key(cx.id()),
        "modal": null,
    })
}

pub(super) fn string_param(params: &[Value], index: usize) -> Option<String> {
    match params.get(index)? {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}
