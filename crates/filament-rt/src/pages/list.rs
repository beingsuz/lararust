use std::marker::PhantomData;

use laravel::view::View;
use livewire::{Cx, PropertyError, UrlProperty, WireError};
use serde_json::{Map, Value, json};

use super::{MountedAction, actions_state, authorize, hydrate_mounted, page_context, string_param};
use crate::resource::{Ability, Admin, Resource, title};
use crate::table::{Direction, Pager, RecordAction, TableQuery, parse_sort};
use crate::wire;

const LIST_URLS: &[UrlProperty] = &[
    UrlProperty { property: "isTableReordering", alias: Some("reordering"), history: false, keep: false, except: None, nullable: false },
    UrlProperty { property: "tableFilters", alias: Some("filters"), history: false, keep: false, except: None, nullable: false },
    UrlProperty { property: "tableGrouping", alias: Some("grouping"), history: false, keep: false, except: None, nullable: false },
    UrlProperty { property: "tableSearch", alias: Some("search"), history: false, keep: false, except: None, nullable: false },
    UrlProperty { property: "tableSort", alias: Some("sort"), history: false, keep: false, except: None, nullable: false },
    UrlProperty { property: "activeTab", alias: Some("tab"), history: false, keep: false, except: None, nullable: false },
    UrlProperty { property: "defaultAction", alias: Some("action"), history: false, keep: false, except: None, nullable: false },
    UrlProperty { property: "defaultActionArguments", alias: Some("actionArguments"), history: false, keep: false, except: None, nullable: false },
    UrlProperty { property: "defaultActionContext", alias: Some("actionContext"), history: false, keep: false, except: None, nullable: false },
    UrlProperty { property: "defaultTableAction", alias: Some("tableAction"), history: false, keep: false, except: None, nullable: false },
    UrlProperty { property: "defaultTableActionRecord", alias: Some("tableActionRecord"), history: false, keep: false, except: None, nullable: false },
    UrlProperty { property: "defaultTableActionArguments", alias: Some("tableActionArguments"), history: false, keep: false, except: None, nullable: false },
    UrlProperty { property: "defaultActionComponent", alias: Some("actionComponent"), history: false, keep: false, except: None, nullable: false },
    UrlProperty { property: "paginators.page", alias: Some("page"), history: true, keep: false, except: None, nullable: false },
];

fn int_param(params: &[Value], index: usize) -> Option<u64> {
    match params.get(index)? {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
}

pub struct ListPage<R> {
    search: String,
    sort: Option<String>,
    page: u64,
    per_page: u64,
    selected: Vec<String>,
    mounted: Vec<MountedAction>,
    per_page_text: bool,
    deselect: bool,
    can_create: bool,
    can_edit: bool,
    resource: PhantomData<fn() -> R>,
}

impl<R: Resource> Default for ListPage<R> {
    fn default() -> Self {
        ListPage { search: String::new(), sort: None, page: 1, per_page: R::table().per_page, selected: Vec::new(), mounted: Vec::new(), per_page_text: false, deselect: false, can_create: false, can_edit: false, resource: PhantomData }
    }
}

impl<R: Resource> livewire::State for ListPage<R> {
    const NAME: &'static str = R::PAGES.list;
    const URLS: &'static [UrlProperty] = LIST_URLS;

    fn state_dehydrate(&self) -> Map<String, Value> {
        let table = R::table();
        let mut data = Map::new();
        data.insert("isTableReordering".into(), Value::Bool(false));
        data.insert("tableFilters".into(), Value::Null);
        data.insert("tableGrouping".into(), Value::Null);
        data.insert("tableSearch".into(), Value::String(self.search.clone()));
        data.insert("tableSort".into(), self.sort.clone().map_or(Value::Null, Value::String));
        data.insert("activeTab".into(), Value::Null);
        actions_state(&mut data, &self.mounted, &["content", "headerWidgets", "footerWidgets"]);
        data.insert("parentRecord".into(), Value::Null);
        data.insert("isTableLoaded".into(), Value::Bool(false));
        data.insert("tableRecordsPerPage".into(), if self.per_page_text { json!(self.per_page.to_string()) } else { json!(self.per_page) });
        data.insert("initialTableRecordsPerPage".into(), json!(table.per_page));
        data.insert("tableColumnSearches".into(), wire::arr(json!([])));
        data.insert("selectedTableRecords".into(), wire::dehydrate(&self.selected));
        data.insert("deselectedTableRecords".into(), wire::arr(json!([])));
        data.insert("isTrackingDeselectedTableRecords".into(), Value::Bool(false));
        let columns: Vec<Value> = table
            .columns
            .iter()
            .map(|c| json!({"type": "column", "name": c.name, "label": c.label, "isHidden": false, "isToggled": true, "isToggleable": false, "isToggledHiddenByDefault": null}))
            .collect();
        data.insert("tableColumns".into(), wire::tuple(Value::Array(columns)));
        data.insert("tableDeferredFilters".into(), Value::Null);
        data.insert("paginators".into(), wire::arr(json!({"page": self.page})));
        data
    }

    fn state_hydrate(&mut self, mut data: Map<String, Value>) -> Result<(), WireError> {
        self.search = data.remove("tableSearch").and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default();
        self.sort = data.remove("tableSort").and_then(|v| v.as_str().map(str::to_owned));
        match data.remove("tableRecordsPerPage") {
            Some(Value::String(text)) => {
                self.per_page = text.parse().unwrap_or(self.per_page);
                self.per_page_text = true;
            }
            Some(value) => self.per_page = value.as_u64().unwrap_or(self.per_page),
            None => {}
        }
        self.page = data.remove("paginators").map(wire::plain).and_then(|p| p.get("page").and_then(Value::as_u64)).unwrap_or(1);
        self.selected = match data.remove("selectedTableRecords") {
            Some(value) => wire::hydrate(value)?,
            None => Vec::new(),
        };
        self.mounted = hydrate_mounted(&mut data)?;
        Ok(())
    }

    async fn state_load(&mut self) -> laravel::Result<()> {
        Ok(())
    }

    fn state_update(&mut self, property: &str, path: &[&str], value: Value) -> Result<(), PropertyError> {
        let text = |value: &Value| match value {
            Value::String(s) => s.clone(),
            Value::Null => String::new(),
            other => other.to_string(),
        };
        match (property, path) {
            ("tableSearch", []) => self.search = text(&value),
            ("tableSort", []) => self.sort = Some(text(&value)).filter(|s| !s.is_empty()),
            ("tableRecordsPerPage", []) => {
                let per_page: u64 = text(&value).parse().map_err(|_| PropertyError::Wire(property.to_owned(), WireError::Type("integer")))?;
                if !R::table().per_page_options.contains(&per_page) {
                    return Err(PropertyError::Wire(property.to_owned(), WireError::Type("a records-per-page option")));
                }
                self.per_page = per_page;
                self.per_page_text = value.is_string();
            }
            ("paginators", ["page"]) => self.page = text(&value).parse().unwrap_or(1).max(1),
            ("selectedTableRecords", _) => wire::update(&mut self.selected, path, value).map_err(|e| PropertyError::Wire(property.to_owned(), e))?,
            _ => return Err(PropertyError::NotFound(property.to_owned())),
        }
        Ok(())
    }

    fn state_assign(&mut self, property: &str, value: Value) -> Result<bool, WireError> {
        let text = match value {
            Value::String(s) => s,
            Value::Number(n) => n.to_string(),
            _ => return Ok(false),
        };
        match property {
            "tableSearch" => self.search = text,
            "tableSort" => self.sort = parse_sort(Some(&text)).map(|_| text),
            "paginators.page" => self.page = text.parse().unwrap_or(1).max(1),
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn field_name(_property: &str) -> Option<&'static str> {
        None
    }

    fn paginators(&mut self) -> Option<&mut livewire::Paginators> {
        None
    }
}

impl<R: Resource> ListPage<R> {
    fn per_page_key() -> String {
        format!("tables.{:x}_per_page", md5::compute(<Self as livewire::State>::NAME))
    }

    fn query(&self) -> TableQuery {
        TableQuery { search: self.search.clone(), sort: parse_sort(self.sort.as_deref()), page: self.page, per_page: self.per_page }
    }

    fn sort_table(&mut self, column: &str) {
        let current = parse_sort(self.sort.as_deref());
        let direction = match current {
            Some((c, d)) if c == column => match d {
                Direction::Asc => Some("desc"),
                Direction::Desc => None,
            },
            _ => Some("asc"),
        };
        self.sort = direction.map(|d| format!("{column}:{d}"));
        self.page = 1;
    }
}

impl<R: Resource> livewire::Component for ListPage<R> {
    async fn on_mount(&mut self, cx: &mut Cx<'_>, _params: &Map<String, Value>) -> laravel::Result<()> {
        <R::Admin as Admin>::panel().memo(cx);
        if let Some(stored) = cx.request().session()?.get::<String>(&Self::per_page_key())
            && let Ok(per_page) = stored.parse()
            && R::table().per_page_options.contains(&per_page)
        {
            self.per_page = per_page;
            self.per_page_text = true;
        }
        Ok(())
    }

    async fn on_boot(&mut self, cx: &mut Cx<'_>) -> laravel::Result<()> {
        let user = authorize::<R>(cx, Ability::ViewAny).await?;
        self.can_create = R::can(&user, Ability::Create).await?;
        self.can_edit = R::can(&user, Ability::Update).await?;
        Ok(())
    }

    async fn on_hydrate(&mut self, _cx: &mut Cx<'_>) -> laravel::Result<()> {
        Ok(())
    }

    async fn on_dehydrate(&mut self, cx: &mut Cx<'_>) -> laravel::Result<()> {
        if std::mem::take(&mut self.deselect) {
            cx.dispatch("deselectAllTableRecords", json!([])).to_self();
        }
        Ok(())
    }

    async fn on_updating(&mut self, _cx: &mut Cx<'_>, _path: &str, _value: &Value) -> laravel::Result<()> {
        Ok(())
    }

    async fn on_updated(&mut self, cx: &mut Cx<'_>, path: &str, _value: &Value) -> laravel::Result<()> {
        if matches!(path, "tableSearch" | "tableRecordsPerPage") {
            self.page = 1;
            self.deselect = true;
        }
        if path == "tableRecordsPerPage" {
            cx.request().session()?.put(&Self::per_page_key(), self.per_page.to_string());
        }
        Ok(())
    }

    async fn on_call(&mut self, _cx: &mut Cx<'_>, method: &str, params: Vec<Value>) -> laravel::Result<Option<Value>> {
        match method {
            "sortTable" => {
                let column = string_param(&params, 0).unwrap_or_default();
                if !R::table().columns.iter().any(|c| c.name == column && c.sortable) {
                    return Err(laravel::abort(419));
                }
                self.sort_table(&column);
            }
            "gotoPage" | "setPage" => {
                self.page = int_param(&params, 0).unwrap_or(1).max(1);
            }
            "nextPage" => {
                self.page += 1;
            }
            "previousPage" => {
                self.page = self.page.saturating_sub(1).max(1);
            }
            "resetTableSearch" | "removeTableFilters" => {
                self.search.clear();
                self.page = 1;
                self.deselect = true;
            }
            _ => return Ok(None),
        }
        Ok(Some(Value::Null))
    }

    fn listeners() -> &'static [(&'static str, &'static str)] {
        &[("refresh-page", "$refresh")]
    }

    fn renderless(_method: &str) -> bool {
        false
    }

    async fn on_render(&mut self, cx: &mut Cx<'_>) -> laravel::Result<View> {
        let table = R::table();
        let query = self.query();
        let records = R::records(&query).await?;
        let searchable = table.columns.iter().any(|c| c.searchable);
        let columns: Vec<Value> = table
            .columns
            .iter()
            .map(|c| {
                let sorted = query.sorted(c.name);
                json!({
                    "name": c.name,
                    "label": c.label,
                    "css": c.name.replace('_', "-"),
                    "sortable": c.sortable,
                    "sorted": sorted,
                    "aria_sort": match sorted { Some(Direction::Asc) => "ascending", Some(Direction::Desc) => "descending", None => "none" },
                })
            })
            .collect();
        let rows: Vec<Value> = records
            .items
            .iter()
            .map(|record| {
                let key = R::key(record);
                let url = self.can_edit.then(|| R::edit_url(key));
                let cells: Vec<Value> = table.columns.iter().zip(R::cells(record)).map(|(c, text)| json!({"name": c.name, "css": c.name.replace('_', "-"), "text": text})).collect();
                let actions: Vec<Value> = table
                    .record_actions
                    .iter()
                    .filter(|a| **a == RecordAction::Edit && self.can_edit)
                    .map(|_| json!({"name": "edit", "label": "Edit", "url": R::edit_url(key), "hash": format!("{:x}", md5::compute(format!("edit{key}")))}))
                    .collect();
                json!({"key": key, "url": url, "cells": cells, "actions": actions})
            })
            .collect();
        let mut context = page_context::<R>(cx, "fi-resource-list-records-page", title(R::PLURAL), "List");
        if self.can_create {
            context["header_actions"] = json!([{"url": R::create_url(), "label": format!("New {}", R::LABEL), "color": "primary"}]);
        }
        context["table"] = json!({"searchable": searchable, "search": self.search.trim(), "columns": columns, "rows": rows, "total": records.total});
        context["pager"] = serde_json::to_value(Pager::new(self.page, self.per_page, records.total, records.items.len() as u64, table.per_page_options)).unwrap_or(Value::Null);
        Ok(laravel::view::view("filament.list_page", context))
    }

    async fn on_rendered(&mut self, _cx: &mut Cx<'_>, _html: &str) -> laravel::Result<()> {
        Ok(())
    }

    fn on_exception(&mut self, _cx: &mut Cx<'_>, _error: &laravel::Error) -> bool {
        false
    }
}
