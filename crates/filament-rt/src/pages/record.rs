use std::collections::HashMap;

use laravel::view::View;
use livewire::{Cx, PropertyError, UrlProperty, WireError};
use serde_json::{Map, Value, json};

use super::{Modal, MountedAction, header_key, actions_state, actor, authorize, clear_defaults, hydrate_mounted, modal_html, page_context, string_param, sync_modals};
use crate::form::{Field, Kind, Node, Operation, SelectOption};
use crate::notify::Notification;
use crate::resource::{Ability, Admin, DeleteHook, RecordKey, Resource, title};
use crate::{js, wire};

const EDIT_URLS: &[UrlProperty] = &[
    UrlProperty { property: "activeRelationManager", alias: Some("relation"), history: false, keep: false, except: None, nullable: false },
    UrlProperty { property: "defaultAction", alias: Some("action"), history: false, keep: false, except: None, nullable: false },
    UrlProperty { property: "defaultActionArguments", alias: Some("actionArguments"), history: false, keep: false, except: None, nullable: false },
    UrlProperty { property: "defaultActionContext", alias: Some("actionContext"), history: false, keep: false, except: None, nullable: false },
    UrlProperty { property: "defaultTableAction", alias: Some("tableAction"), history: false, keep: false, except: None, nullable: false },
    UrlProperty { property: "defaultTableActionRecord", alias: Some("tableActionRecord"), history: false, keep: false, except: None, nullable: false },
    UrlProperty { property: "defaultTableActionArguments", alias: Some("tableActionArguments"), history: false, keep: false, except: None, nullable: false },
    UrlProperty { property: "defaultActionComponent", alias: Some("actionComponent"), history: false, keep: false, except: None, nullable: false },
];

const URLS: &[UrlProperty] = &[
    UrlProperty { property: "defaultAction", alias: Some("action"), history: false, keep: false, except: None, nullable: false },
    UrlProperty { property: "defaultActionArguments", alias: Some("actionArguments"), history: false, keep: false, except: None, nullable: false },
    UrlProperty { property: "defaultActionContext", alias: Some("actionContext"), history: false, keep: false, except: None, nullable: false },
    UrlProperty { property: "defaultTableAction", alias: Some("tableAction"), history: false, keep: false, except: None, nullable: false },
    UrlProperty { property: "defaultTableActionRecord", alias: Some("tableActionRecord"), history: false, keep: false, except: None, nullable: false },
    UrlProperty { property: "defaultTableActionArguments", alias: Some("tableActionArguments"), history: false, keep: false, except: None, nullable: false },
    UrlProperty { property: "defaultActionComponent", alias: Some("actionComponent"), history: false, keep: false, except: None, nullable: false },
];

fn previous_url(cx: &Cx<'_>) -> String {
    let request = cx.request();
    if let Some(referer) = request.headers().get("referer").and_then(|v| v.to_str().ok()) {
        return referer.to_owned();
    }
    request.session().ok().and_then(|session| session.previous_url()).unwrap_or_else(|| laravel::url::to("/"))
}

struct Views<'a> {
    cx: &'a Cx<'a>,
    state: &'a Value,
    resolved: &'a HashMap<&'static str, Field>,
    selected: &'a HashMap<&'static str, Vec<SelectOption>>,
    operation: Operation,
}

impl Views<'_> {
    fn field(&self, field: &Field) -> Value {
        let field = self.resolved.get(field.name).unwrap_or(field);
        if field.is_hidden(self.operation) {
            return json!({"kind": "placeholder", "key": format!("form.{}", field.name), "span_full": field.span_full});
        }
        let value = self.state.get(field.name).cloned().unwrap_or(Value::Null);
        let selected = self.selected.get(field.name).map(Vec::as_slice).unwrap_or_default();
        let path = format!("data.{}", field.name);
        let nested = format!("{path}.");
        let error = self.cx.errors().iter().find(|(key, _)| **key == path || key.starts_with(&nested)).and_then(|(_, m)| m.first()).cloned();
        field.view(&value, selected, self.operation, error.as_deref())
    }

    fn nodes(&self, nodes: &[Node]) -> Vec<Value> {
        nodes
            .iter()
            .map(|node| match node {
                Node::Field(field) => self.field(field),
                Node::Section(section) => section.view(self.nodes(&section.children)),
            })
            .collect()
    }
}

pub struct FormPage<R: Resource> {
    data: R::Data,
    key: Option<RecordKey>,
    previous: String,
    creating: bool,
    mounted: Vec<MountedAction>,
    old: Option<String>,
    can_delete: bool,
    edit: bool,
    defaults_cleared: bool,
}

pub struct CreatePage<R: Resource>(FormPage<R>);
pub struct EditPage<R: Resource>(FormPage<R>);

impl<R: Resource> FormPage<R> {
    fn new(edit: bool) -> Self {
        FormPage { data: R::Data::default(), key: None, previous: String::new(), creating: false, mounted: Vec::new(), old: None, can_delete: false, edit, defaults_cleared: false }
    }

    fn dehydrate(&self) -> Map<String, Value> {
        let mut data = Map::new();
        let record = || match &self.key {
            Some(key) => json!([null, {"class": R::MODEL, "key": key.wire(), "s": "mdl"}]),
            None => Value::Null,
        };
        if !self.edit {
            data.insert("record".into(), record());
        }
        data.insert("data".into(), wire::dehydrate(&self.data));
        data.insert("previousUrl".into(), Value::String(self.previous.clone()));
        if !self.edit {
            data.insert("isCreating".into(), Value::Bool(self.creating));
        }
        actions_state(&mut data, &self.mounted, &["form", "content", "headerWidgets", "footerWidgets"]);
        if self.defaults_cleared {
            clear_defaults(&mut data);
        }
        data.insert("parentRecord".into(), Value::Null);
        if self.edit {
            data.insert("activeRelationManager".into(), if R::HAS_RELATIONS { json!("0") } else { Value::Null });
            data.insert("record".into(), record());
        }
        data.insert("savedDataHash".into(), Value::Null);
        data
    }

    fn hydrate(&mut self, mut data: Map<String, Value>) -> Result<(), WireError> {
        if let Some(value) = data.remove("data") {
            self.data = wire::hydrate(value)?;
        }
        self.previous = data.remove("previousUrl").and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default();
        self.creating = data.remove("isCreating").and_then(|v| v.as_bool()).unwrap_or(false);
        data.remove("activeRelationManager");
        self.key = data.remove("record").and_then(|r| r.get(1).and_then(|m| m.get("key")).and_then(RecordKey::from_wire));
        self.mounted = hydrate_mounted(&mut data)?;
        self.defaults_cleared = data.get("defaultAction").is_some_and(Value::is_array);
        Ok(())
    }

    fn update(&mut self, property: &str, path: &[&str], value: Value) -> Result<(), PropertyError> {
        match property {
            "data" => wire::update(&mut self.data, path, value).map_err(|e| PropertyError::Wire(property.to_owned(), e)),
            "record" | "isCreating" | "previousUrl" | "mountedActions" => Err(PropertyError::Locked(property.to_owned())),
            _ => Err(PropertyError::NotFound(property.to_owned())),
        }
    }

    fn field_of(path: &str) -> Option<&str> {
        path.strip_prefix("data.").map(|rest| rest.split('.').next().unwrap_or(rest))
    }

    fn state_of(&self, field: &str) -> Option<String> {
        match serde_json::to_value(&self.data).ok()?.get(field)? {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        }
    }

    async fn record(&self) -> laravel::Result<R::Record> {
        let key = self.key.as_ref().ok_or_else(|| laravel::abort(404))?;
        R::find(&key.to_string()).await?.ok_or_else(|| laravel::abort(404))
    }

    fn operation(&self) -> Operation {
        if self.edit { Operation::Edit } else { Operation::Create }
    }

    async fn validated(&mut self, cx: &mut Cx<'_>, record: Option<&R::Record>) -> laravel::Result<bool> {
        let errors = R::validate(&self.data, self.operation(), record).await?;
        cx.reset_errors();
        if errors.is_empty() {
            return Ok(true);
        }
        for (path, message) in errors {
            cx.add_error(path, message);
        }
        let id = cx.id().to_owned();
        cx.dispatch("form-validation-error", json!({"livewireId": id}));
        Ok(false)
    }

    async fn schema_call(&self, params: &[Value]) -> laravel::Result<Value> {
        let key = string_param(params, 0).unwrap_or_default();
        let method = string_param(params, 1).unwrap_or_default();
        let field = key.strip_prefix("form.").unwrap_or_default();
        let form = R::form();
        let Some(spec) = form.field(field) else { return Err(laravel::abort(419)) };
        let record = match &self.key {
            Some(key) => R::find(&key.to_string()).await?,
            None => None,
        };
        let record = record.as_ref();
        Ok(match (&spec.kind, method.as_str()) {
            (crate::form::Kind::Select { .. }, "getOptionsForJs") => serde_json::to_value(R::options(spec.name, None, record).await?).unwrap_or(Value::Null),
            (crate::form::Kind::Select { .. }, "getSearchResultsForJs") => {
                let search = params.get(2).and_then(|a| a.get(0).or_else(|| a.get("search"))).and_then(Value::as_str).unwrap_or_default().to_owned();
                serde_json::to_value(R::options(spec.name, Some(&search), record).await?).unwrap_or(Value::Null)
            }
            (crate::form::Kind::Select { .. }, "getOptionLabel") => {
                let state = self.state_of(field);
                let all: Vec<SelectOption> = R::options(spec.name, None, record).await?;
                all.into_iter().find(|o| Some(&o.value) == state.as_ref()).map_or(Value::Null, |o| Value::String(o.label))
            }
            (crate::form::Kind::Select { multiple: true, .. }, "getOptionLabelsForJs") => {
                let state = serde_json::to_value(&self.data).ok().and_then(|data| data.get(field).cloned()).unwrap_or(Value::Null);
                let keys: Vec<String> = state.as_array().map(|items| items.iter().filter_map(|v| v.as_str().map(str::to_owned).or_else(|| v.as_u64().map(|k| k.to_string()))).collect()).unwrap_or_default();
                let all: Vec<SelectOption> = R::options(spec.name, None, record).await?;
                serde_json::to_value(keys.iter().filter_map(|key| all.iter().find(|o| o.value == *key)).collect::<Vec<_>>()).unwrap_or(Value::Null)
            }
            (crate::form::Kind::Select { .. }, "getOptionLabelsForJs") => json!([]),
            (crate::form::Kind::FileUpload { .. }, "getUploadedFiles") => json!([]),
            _ => return Err(laravel::abort(419)),
        })
    }

    async fn view(&self, cx: &Cx<'_>, user: &<R::Admin as Admin>::User) -> laravel::Result<View> {
        let form = R::form();
        let state = serde_json::to_value(&self.data).unwrap_or(Value::Null);
        let record = match &self.key {
            Some(key) => R::find(&key.to_string()).await?,
            None => None,
        };
        let mut selected = HashMap::new();
        let mut resolved = HashMap::new();
        for field in form.fields() {
            if matches!(field.kind, Kind::Select { .. }) && state.get(field.name).is_some_and(|v| !v.is_null()) {
                selected.insert(field.name, R::options(field.name, None, record.as_ref()).await?);
            }
            let mut field = field.clone();
            R::reactive(&mut field, &self.data, self.operation(), record.as_ref()).await?;
            resolved.insert(field.name, field);
        }
        let views = Views { cx, state: &state, resolved: &resolved, selected: &selected, operation: self.operation() };
        let fields = views.nodes(&form.nodes);
        let (class, crumb, heading) = if self.edit {
            ("fi-resource-edit-record-page", "Edit", format!("Edit {}", title(R::LABEL)))
        } else {
            ("fi-resource-create-record-page", "Create", format!("Create {}", title(R::LABEL)))
        };
        let mut context = page_context::<R>(cx, class, heading, crumb);
        if let Some(key) = self.key.as_ref().filter(|_| self.edit) {
            context["record_class"] = json!(format!(" fi-resource-record-{key}"));
        }
        context["fields"] = Value::Array(fields);
        context["form_columns"] = json!(form.columns);
        context["submit"] = json!(if self.edit { "save" } else { "create" });
        context["submit_label"] = json!(if self.edit { "Save changes" } else { "Create" });
        context["another"] = json!(!self.edit);
        context["cancel_js"] = json!(js::from(&self.previous));
        let visible = match &record {
            Some(record) if self.edit => R::delete_visible(record).await?,
            _ => false,
        };
        if visible && R::can(user, Ability::Delete).await? {
            let click = format!("mountAction('delete', {{}}, {})", js::from(&json!({"recordKey": self.key.as_ref().map(ToString::to_string).unwrap_or_default()})));
            context["header_actions"] = json!([{"label": "Delete", "color": "danger", "click": click, "key_binding": "mod-d"}]);
            context["header_actions_key"] = json!(header_key(&["delete"]));
        }
        Ok(laravel::view::view("filament.form_page", context))
    }

    fn modal_html(&self, cx: &Cx<'_>) -> laravel::Result<String> {
        modal_html(cx, self.mounted.last().map(|action| Modal { name: &action.name, heading: format!("Delete {}", title(R::LABEL)) }))
    }

    fn sync_modals(&self, cx: &mut Cx<'_>) {
        sync_modals(cx, self.mounted.len());
    }

    async fn call(&mut self, cx: &mut Cx<'_>, method: &str, params: Vec<Value>) -> laravel::Result<Option<Value>> {
        match (self.edit, method) {
            (false, "create" | "createAnother") => {
                let user = authorize::<R>(cx, Ability::Create).await?;
                if !self.validated(cx, None).await? {
                    return Ok(Some(Value::Null));
                }
                let record = R::create(&self.data, &actor::<R>(cx, &user)).await?;
                Notification::make("Created").success().send(cx)?;
                if method == "createAnother" {
                    self.data = R::Data::default();
                } else {
                    let key = R::key(&record);
                    let url = if R::can_edit(&user, &record).await? { R::edit_url(&key) } else { R::list_url() };
                    self.key = Some(key);
                    self.creating = true;
                    cx.navigate(url);
                }
            }
            (true, "save") => {
                let user = authorize::<R>(cx, Ability::Update).await?;
                let record = self.record().await?;
                if !R::can_edit(&user, &record).await? {
                    return Err(laravel::abort(403));
                }
                if !self.validated(cx, Some(&record)).await? {
                    return Ok(Some(Value::Null));
                }
                R::save(record, &self.data, &actor::<R>(cx, &user)).await?;
                Notification::make("Saved").success().send(cx)?;
            }
            (_, "callSchemaComponentMethod") => return Ok(Some(self.schema_call(&params).await?)),
            (true, "mountAction") => {
                if string_param(&params, 0).as_deref() != Some("delete") {
                    return Err(laravel::abort(419));
                }
                if !self.can_delete || !R::delete_visible(&self.record().await?).await? {
                    self.defaults_cleared = true;
                    self.sync_modals(cx);
                    return Ok(Some(Value::Null));
                }
                let mut context = Map::new();
                context.insert("recordKey".into(), Value::String(self.key.as_ref().map(ToString::to_string).unwrap_or_default()));
                self.mounted.push(MountedAction { name: "delete".into(), arguments: Map::new(), context, has_unsaved_changes_alert: true });
                let html = self.modal_html(cx)?;
                cx.partial("action-modals", html);
                self.sync_modals(cx);
                cx.skip_render();
            }
            (true, "callMountedAction") => {
                if self.mounted.last().map(|a| a.name.as_str()) != Some("delete") {
                    return Err(laravel::abort(419));
                }
                let user = authorize::<R>(cx, Ability::Delete).await?;
                let record = self.record().await?;
                if !R::delete_visible(&record).await? {
                    return Err(laravel::abort(419));
                }
                let mut hook = DeleteHook { cancelled: false };
                R::before_delete(&record, cx, &mut hook).await?;
                self.mounted.clear();
                self.defaults_cleared = true;
                if hook.cancelled {
                    self.sync_modals(cx);
                    return Ok(Some(Value::Null));
                }
                let kept = record.clone();
                R::delete(record, &actor::<R>(cx, &user)).await?;
                R::after_delete(&kept, cx).await?;
                self.key = None;
                Notification::make("Deleted").success().send(cx)?;
                self.sync_modals(cx);
                cx.navigate(R::list_url());
            }
            (true, "unmountAction") => {
                self.mounted.pop();
                self.defaults_cleared = true;
                self.sync_modals(cx);
            }
            _ => return Ok(None),
        }
        Ok(Some(Value::Null))
    }
}

macro_rules! form_page {
    ($page:ident, $name:ident, $edit:expr, $ability:expr, $urls:expr) => {
        impl<R: Resource> Default for $page<R> {
            fn default() -> Self {
                $page(FormPage::new($edit))
            }
        }

        impl<R: Resource> livewire::State for $page<R> {
            const NAME: &'static str = R::PAGES.$name;
            const URLS: &'static [UrlProperty] = $urls;

            fn state_dehydrate(&self) -> Map<String, Value> {
                self.0.dehydrate()
            }

            fn state_hydrate(&mut self, data: Map<String, Value>) -> Result<(), WireError> {
                self.0.hydrate(data)
            }

            async fn state_load(&mut self) -> laravel::Result<()> {
                Ok(())
            }

            fn state_update(&mut self, property: &str, path: &[&str], value: Value) -> Result<(), PropertyError> {
                self.0.update(property, path, value)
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

        impl<R: Resource> livewire::Component for $page<R> {
            async fn on_mount(&mut self, cx: &mut Cx<'_>, params: &Map<String, Value>) -> laravel::Result<()> {
                <R::Admin as Admin>::panel().memo(cx);
                self.0.previous = previous_url(cx);
                if $edit {
                    let key = params.get("record").and_then(|v| v.as_str().map(str::to_owned).or_else(|| v.as_u64().map(|k| k.to_string()))).ok_or_else(|| laravel::abort(404))?;
                    let record = R::find(&key).await?.ok_or_else(|| laravel::abort(404))?;
                    let user = <R::Admin as Admin>::user(cx.request()).await?.ok_or_else(|| laravel::abort(401))?;
                    if !R::can_edit(&user, &record).await? {
                        return Err(laravel::abort(404));
                    }
                    self.0.key = Some(R::key(&record));
                    self.0.data = R::fill(&record).await?;
                }
                Ok(())
            }

            async fn on_boot(&mut self, cx: &mut Cx<'_>) -> laravel::Result<()> {
                let user = authorize::<R>(cx, $ability).await?;
                self.0.can_delete = $edit && R::can(&user, Ability::Delete).await?;
                if self.0.can_delete
                    && let Some(key) = &self.0.key
                    && let Some(record) = R::find(&key.to_string()).await?
                {
                    self.0.can_delete = R::delete_visible(&record).await?;
                }
                Ok(())
            }

            async fn on_hydrate(&mut self, _cx: &mut Cx<'_>) -> laravel::Result<()> {
                Ok(())
            }

            async fn on_dehydrate(&mut self, _cx: &mut Cx<'_>) -> laravel::Result<()> {
                Ok(())
            }

            async fn on_updating(&mut self, _cx: &mut Cx<'_>, path: &str, _value: &Value) -> laravel::Result<()> {
                self.0.old = FormPage::<R>::field_of(path).and_then(|field| self.0.state_of(field));
                Ok(())
            }

            async fn on_updated(&mut self, _cx: &mut Cx<'_>, path: &str, _value: &Value) -> laravel::Result<()> {
                if let Some(field) = FormPage::<R>::field_of(path) {
                    let field = field.to_owned();
                    R::updated(&mut self.0.data, &field, self.0.old.take());
                }
                Ok(())
            }

            async fn on_call(&mut self, cx: &mut Cx<'_>, method: &str, params: Vec<Value>) -> laravel::Result<Option<Value>> {
                self.0.call(cx, method, params).await
            }

            fn listeners() -> &'static [(&'static str, &'static str)] {
                &[("refresh-page", "$refresh")]
            }

            fn renderless(method: &str) -> bool {
                method == "callSchemaComponentMethod"
            }

            async fn on_render(&mut self, cx: &mut Cx<'_>) -> laravel::Result<View> {
                super::error_notifications(cx);
                let user = <R::Admin as Admin>::user(cx.request()).await?.ok_or_else(|| laravel::abort(401))?;
                self.0.view(cx, &user).await
            }

            async fn on_rendered(&mut self, _cx: &mut Cx<'_>, _html: &str) -> laravel::Result<()> {
                Ok(())
            }

            fn on_exception(&mut self, _cx: &mut Cx<'_>, _error: &laravel::Error) -> bool {
                false
            }
        }
    };
}

form_page!(CreatePage, create, false, Ability::Create, URLS);
form_page!(EditPage, edit, true, Ability::Update, EDIT_URLS);
