use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, Weak};

use php_rt::{Array, BoxFuture, Error, Key, Object, ObjectRef, Result, Value, arg};

use super::builder::{BuilderObject, Query};
use super::meta::{self, ModelMeta, RelationMeta};
use crate::runtime::runtime;

#[derive(Default)]
struct State {
    attributes: Array,
    original: Array,
    changes: Array,
    relations: BTreeMap<String, Value>,
    exists: bool,
}

pub struct ModelObject {
    me: Weak<Self>,
    meta: Arc<ModelMeta>,
    state: Mutex<State>,
}

fn quote(column: &str) -> String {
    format!("`{}`", column.replace('`', ""))
}

impl ModelObject {
    fn build(meta: Arc<ModelMeta>, attributes: Array, exists: bool) -> Value {
        let state = State {
            original: if exists { attributes.clone() } else { Array::new() },
            attributes,
            exists,
            ..State::default()
        };
        Value::Object(ObjectRef(Arc::new_cyclic(|me| Self { me: me.clone(), meta, state: Mutex::new(state) })))
    }

    pub fn hydrate(meta: Arc<ModelMeta>, row: Value) -> Value {
        Self::build(meta, (*row.to_array()).clone(), true)
    }

    pub fn fresh(meta: Arc<ModelMeta>) -> Value {
        Self::build(meta, Array::new(), false)
    }

    fn this(&self) -> Value {
        Value::Object(ObjectRef(self.me.upgrade().expect("model alive")))
    }

    pub(super) fn fetch_attribute(&self, column: &str) -> Value {
        self.attribute(column)
    }

    fn attribute(&self, column: &str) -> Value {
        self.state
            .lock()
            .expect("model")
            .attributes
            .get_key(&Key::from_str(column))
            .cloned()
            .unwrap_or_default()
    }

    fn has_attribute(&self, column: &str) -> bool {
        self.state.lock().expect("model").attributes.get_key(&Key::from_str(column)).is_some()
    }

    fn key_value(&self) -> Value {
        self.attribute(&self.meta.key)
    }

    async fn relation_query(&self, relation: &RelationMeta) -> Result<Query> {
        let related = meta::get(&relation.related).ok_or_else(|| {
            Error::of("Error", format!("model {} is not registered", relation.related))
        })?;
        let foreign = relation.foreign_key.clone().unwrap_or_default();
        Ok(match relation.kind.as_str() {
            "HasMany" | "HasOne" => {
                let local = relation.local_key.clone().unwrap_or_else(|| self.meta.key.clone());
                Query::new(related).scoped(&foreign, self.attribute(&local))
            }
            "MorphMany" | "MorphOne" => {
                let local = relation.local_key.clone().unwrap_or_else(|| self.meta.key.clone());
                let morph_type = relation.morph_type.clone().unwrap_or_default();
                let morph_class = relation.morph_class.clone().unwrap_or_else(|| self.meta.class.clone());
                Query::new(related)
                    .scoped(&foreign, self.attribute(&local))
                    .scoped(&morph_type, Value::from(morph_class))
            }
            "BelongsTo" => {
                let owner = relation.owner_key.clone().unwrap_or_else(|| related.key.clone());
                let mut query = Query::new(related).scoped(&owner, self.attribute(&foreign));
                query.defaults.clear();
                query
            }
            "HasManyThrough" if self.meta.class == "App\\Models\\Service" && relation.name == "invoices" => {
                let sql = "select invoice_id from invoice_items where reference_type = 'App\\Models\\Service' and reference_id = ?".to_owned();
                let rows = runtime()?.select(sql, vec![self.key_value()]).await?;
                let ids: Vec<Value> = rows.iter().map(|r| r.index("invoice_id")).collect();
                Query::new(related).scoped_in("id", ids)
            }
            other => {
                return Err(Error::of(
                    "LararustUnsupported",
                    format!("{other} relation {}::{} is not supported yet", self.meta.class, relation.name),
                ));
            }
        })
    }

    async fn load_relation(&self, relation: &RelationMeta) -> Result<Value> {
        if let Some(loaded) = self.state.lock().expect("model").relations.get(&relation.name) {
            return Ok(loaded.clone());
        }
        if relation.kind == "MorphTo" {
            let morph_class = self.attribute(relation.morph_type.as_deref().unwrap_or_default());
            let foreign = relation.foreign_key.clone().unwrap_or_default();
            let found = match meta::get(&morph_class.to_php_string()) {
                Some(target) if !morph_class.is_null() => {
                    let owner = target.key.clone();
                    Query::new(target).scoped(&owner, self.attribute(&foreign)).first().await?
                }
                _ => Value::Null,
            };
            self.state.lock().expect("model").relations.insert(relation.name.clone(), found.clone());
            return Ok(found);
        }
        let query = self.relation_query(relation).await?;
        let value = match relation.kind.as_str() {
            "HasMany" | "MorphMany" | "BelongsToMany" | "HasManyThrough" => query.get().await?,
            _ => query.first().await?,
        };
        self.state.lock().expect("model").relations.insert(relation.name.clone(), value.clone());
        Ok(value)
    }

    fn dirty(&self) -> Array {
        let state = self.state.lock().expect("model");
        state
            .attributes
            .iter()
            .filter(|(k, v)| state.original.get_key(k).is_none_or(|o| !o.strict_eq(v) && !o.loose_eq_numeric(v)))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }

    async fn save(&self) -> Result<Value> {
        let exists = self.state.lock().expect("model").exists;
        let now = super::now_string().await?;
        if self.meta.timestamps {
            if !exists && !self.has_attribute("created_at") {
                self.set("created_at", now.clone())?;
            }
            if !self.dirty().is_empty() || !exists {
                self.set("updated_at", now.clone())?;
            }
        }
        let dirty = self.dirty();
        if exists && dirty.is_empty() {
            return Ok(Value::Bool(true));
        }
        let mut columns = Vec::new();
        let mut bindings = Vec::new();
        for (column, value) in dirty.iter() {
            let column = column.to_string();
            let stored = super::cast::set(&self.meta, &column, value.clone()).await?;
            self.state.lock().expect("model").attributes.insert_key(Key::from_str(&column), stored.clone());
            columns.push(column);
            bindings.push(stored);
        }
        let rt = runtime()?;
        if !exists {
            for column in &self.meta.unique_ids {
                if self.attribute(column).is_null() {
                    let generated = super::accessors::unique_id(&self.meta.class, column).await?;
                    self.set(column, generated.clone())?;
                    columns.push(column.clone());
                    bindings.push(generated);
                }
            }
        }
        if exists {
            let sets: Vec<String> = columns.iter().map(|c| format!("{} = ?", quote(c))).collect();
            bindings.push(self.key_value());
            let sql = format!(
                "update {} set {} where {} = ?",
                quote(&self.meta.table),
                sets.join(", "),
                quote(&self.meta.key)
            );
            rt.execute(sql, bindings).await?;
        } else {
            let marks = vec!["?"; columns.len()].join(", ");
            let names: Vec<String> = columns.iter().map(|c| quote(c)).collect();
            let sql = format!("insert into {} ({}) values ({marks})", quote(&self.meta.table), names.join(", "));
            let write = rt.execute(sql, bindings).await?;
            if self.meta.incrementing && self.key_value().is_null() {
                self.set(&self.meta.key, Value::Int(write.last_insert_id))?;
            }
        }
        let previous = {
            let mut state = self.state.lock().expect("model");
            let previous = state.original.clone();
            state.changes = dirty.clone();
            state.exists = true;
            previous
        };
        crate::paymenter::saved(&self.this(), &self.meta.class, !exists, &dirty, &previous).await?;
        let mut state = self.state.lock().expect("model");
        state.original = state.attributes.clone();
        Ok(Value::Bool(true))
    }

    async fn reload(&self) -> Result<Option<Array>> {
        let sql = format!("select * from {} where {} = ? limit 1", quote(&self.meta.table), quote(&self.meta.key));
        let rows = runtime()?.select(sql, vec![self.key_value()]).await?;
        Ok(rows.into_iter().next().map(|r| (*r.to_array()).clone()))
    }

    async fn to_array_value(&self) -> Result<Value> {
        let (attributes, relations) = {
            let state = self.state.lock().expect("model");
            (state.attributes.clone(), state.relations.clone())
        };
        let mut out = Array::new();
        for (column, raw) in attributes.iter() {
            let column = column.to_string();
            if self.meta.hidden.contains(&column) {
                continue;
            }
            let value = super::cast::get(&self.meta, &column, raw.clone()).await?;
            let value = match &value {
                Value::Object(o) if o.class().contains("Carbon") => value.call("toJSON", vec![]).await?,
                _ => value,
            };
            out.insert_key(Key::from_str(&column), value);
        }
        for (name, value) in relations {
            let value = match &value {
                Value::Object(_) => value.call("toArray", vec![]).await?,
                other => other.clone(),
            };
            out.insert_key(Key::Str(snake(&name)), value);
        }
        Ok(Value::from(out))
    }

    async fn dispatch(&self, method: &str, args: Vec<Value>) -> Result<Value> {
        let lower = method.to_ascii_lowercase();
        if let Some(result) = super::accessors::method(self, &self.meta.class, &lower).await {
            return result;
        }
        match lower.as_str() {
            "fill" | "forcefill" => {
                for (column, value) in arg(&args, 0).iter() {
                    let column = column.to_php_string();
                    if lower == "forcefill" || self.meta.is_fillable(&column) {
                        self.set(&column, value)?;
                    }
                }
                Ok(self.this())
            }
            "save" | "push" => self.save().await,
            "update" => {
                Box::pin(self.dispatch("fill", args)).await?;
                self.save().await
            }
            "delete" if self.meta.soft_deletes => {
                let now = super::now_string().await?;
                let mut values = Array::new();
                values.insert_key(Key::from_str("deleted_at"), now.clone());
                values.insert_key(Key::from_str("updated_at"), now);
                let mut bindings: Vec<Value> = values.values().cloned().collect();
                bindings.push(self.key_value());
                let sql = format!(
                    "update {} set `deleted_at` = ?, `updated_at` = ? where {} = ?",
                    quote(&self.meta.table),
                    quote(&self.meta.key)
                );
                runtime()?.execute(sql, bindings).await?;
                let mut state = self.state.lock().expect("model");
                state.attributes.insert_key(Key::from_str("deleted_at"), values.values().next().cloned().unwrap_or_default());
                state.exists = false;
                Ok(Value::Bool(true))
            }
            "delete" | "forcedelete" => {
                let sql = format!("delete from {} where {} = ?", quote(&self.meta.table), quote(&self.meta.key));
                runtime()?.execute(sql, vec![self.key_value()]).await?;
                self.state.lock().expect("model").exists = false;
                Ok(Value::Bool(true))
            }
            "refresh" => {
                if let Some(row) = self.reload().await? {
                    let mut state = self.state.lock().expect("model");
                    state.attributes = row.clone();
                    state.original = row;
                    state.relations.clear();
                }
                Ok(self.this())
            }
            "fresh" => Ok(match self.reload().await? {
                Some(row) => Self::hydrate(self.meta.clone(), Value::from(row)),
                None => Value::Null,
            }),
            "isdirty" | "isclean" => {
                let dirty = self.dirty();
                let is_dirty = match args.first() {
                    Some(column) => dirty.get(column).is_some(),
                    None => !dirty.is_empty(),
                };
                Ok(Value::Bool(is_dirty == (lower == "isdirty")))
            }
            "waschanged" => {
                let changes = self.state.lock().expect("model").changes.clone();
                Ok(Value::Bool(match args.first() {
                    Some(column) => changes.get(column).is_some(),
                    None => !changes.is_empty(),
                }))
            }
            "getdirty" => Ok(Value::from(self.dirty())),
            "getchanges" => Ok(Value::from(self.state.lock().expect("model").changes.clone())),
            "getoriginal" => {
                let original = self.state.lock().expect("model").original.clone();
                Ok(match args.first() {
                    Some(column) => original.get(column).cloned().unwrap_or_default(),
                    None => Value::from(original),
                })
            }
            "getkey" => Ok(self.key_value()),
            "getroutekey" => Ok(self.attribute(&self.meta.route_key)),
            "getroutekeyname" => Ok(Value::from(self.meta.route_key.clone())),
            "getkeyname" => Ok(Value::from(self.meta.key.clone())),
            "gettable" => Ok(Value::from(self.meta.table.clone())),
            "getattribute" => self.fetch(&arg(&args, 0).to_php_string()).await,
            "setattribute" => {
                self.set(&arg(&args, 0).to_php_string(), arg(&args, 1))?;
                Ok(self.this())
            }
            "toarray" => self.to_array_value().await,
            "tojson" => Ok(Value::Str(self.to_array_value().await?.to_json().to_string())),
            "load" | "loadmissing" => {
                for name in args.iter().flat_map(|a| match a {
                    Value::Array(items) => items.values().map(Value::to_php_string).collect::<Vec<_>>(),
                    other => vec![other.to_php_string()],
                }) {
                    if let Some(relation) = self.meta.relation(&name).cloned() {
                        self.load_relation(&relation).await?;
                    }
                }
                Ok(self.this())
            }
            "increment" | "decrement" => {
                let column = arg(&args, 0).to_php_string();
                let amount = if args.len() > 1 { arg(&args, 1) } else { Value::Int(1) };
                let current = self.attribute(&column);
                let next = if lower == "increment" { current.add(&amount)? } else { current.sub(&amount)? };
                self.set(&column, next)?;
                self.save().await?;
                Ok(Value::Int(1))
            }
            "is" => Ok(Value::Bool(match arg(&args, 0).object() {
                Some(other) => other.class() == self.meta.class && other.get(&self.meta.key).loose_eq(&self.key_value()),
                None => false,
            })),
            "newquery" | "query" => Ok(BuilderObject::wrap(Query::new(self.meta.clone()))),
            "relationloaded" => Ok(Value::Bool(
                self.state.lock().expect("model").relations.contains_key(&arg(&args, 0).to_php_string()),
            )),
            "setrelation" => {
                self.state
                    .lock()
                    .expect("model")
                    .relations
                    .insert(arg(&args, 0).to_php_string(), arg(&args, 1));
                Ok(self.this())
            }
            _ => match self.meta.relation(method).cloned() {
                Some(relation) => Ok(BuilderObject::wrap(self.relation_query(&relation).await?)),
                None => Err(Error::of(
                    "BadMethodCallException",
                    format!("Call to undefined method {}::{method}()", self.meta.class),
                )),
            },
        }
    }
}

fn snake(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

trait NumericEq {
    fn loose_eq_numeric(&self, other: &Value) -> bool;
}

impl NumericEq for Value {
    fn loose_eq_numeric(&self, other: &Value) -> bool {
        self.is_numeric() && other.is_numeric() && self.to_php_string() == other.to_php_string()
    }
}

impl Object for ModelObject {
    fn class(&self) -> &str {
        &self.meta.class
    }

    fn get(&self, name: &str) -> Value {
        if let Some(value) = self.state.lock().expect("model").attributes.get_key(&Key::from_str(name)) {
            return value.clone();
        }
        if name == "exists" {
            return Value::Bool(self.state.lock().expect("model").exists);
        }
        self.state.lock().expect("model").relations.get(name).cloned().unwrap_or_default()
    }

    fn fetch<'a>(&'a self, name: &'a str) -> BoxFuture<'a, Result<Value>> {
        Box::pin(async move {
            if let Some(result) = super::accessors::get(self, &self.meta.class, name).await {
                return result;
            }
            if self.has_attribute(name) {
                return super::cast::get(&self.meta, name, self.attribute(name)).await;
            }
            if name == "exists" {
                return Ok(Value::Bool(self.state.lock().expect("model").exists));
            }
            if let Some(relation) = self.meta.relation(name).cloned() {
                return self.load_relation(&relation).await;
            }
            Ok(Value::Null)
        })
    }

    fn set(&self, name: &str, value: Value) -> Result<()> {
        let mut state = self.state.lock().expect("model");
        if self.meta.relation(name).is_some() && matches!(value, Value::Object(_)) {
            state.relations.insert(name.to_owned(), value);
        } else {
            state.attributes.insert_key(Key::from_str(name), value);
        }
        Ok(())
    }

    fn call<'a>(&'a self, method: &'a str, args: Vec<Value>) -> BoxFuture<'a, Result<Value>> {
        Box::pin(self.dispatch(method, args))
    }

    fn to_array(&self) -> Option<Value> {
        Some(Value::from(self.state.lock().expect("model").attributes.clone()))
    }

    fn instance_of(&self, class: &str) -> bool {
        php_rt::object::same_class(&self.meta.class, class)
            || php_rt::object::same_class(class, "Illuminate\\Database\\Eloquent\\Model")
    }
}
