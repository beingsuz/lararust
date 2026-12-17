use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

#[derive(Debug, Clone, Default)]
pub struct RelationMeta {
    pub name: String,
    pub kind: String,
    pub related: String,
    pub foreign_key: Option<String>,
    pub owner_key: Option<String>,
    pub local_key: Option<String>,
    pub morph_type: Option<String>,
    pub morph_class: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ModelMeta {
    pub class: String,
    pub table: String,
    pub key: String,
    pub route_key: String,
    pub incrementing: bool,
    pub timestamps: bool,
    pub soft_deletes: bool,
    pub unique_ids: Vec<String>,
    pub casts: BTreeMap<String, String>,
    pub fillable: Vec<String>,
    pub guarded: Vec<String>,
    pub hidden: Vec<String>,
    pub relations: BTreeMap<String, RelationMeta>,
}

impl ModelMeta {
    pub fn relation(&self, name: &str) -> Option<&RelationMeta> {
        self.relations
            .get(name)
            .or_else(|| self.relations.values().find(|r| r.name.eq_ignore_ascii_case(name)))
    }

    pub fn is_fillable(&self, column: &str) -> bool {
        if self.fillable.iter().any(|f| f == column) {
            return true;
        }
        if !self.fillable.is_empty() {
            return false;
        }
        !self.guarded.iter().any(|g| g == "*" || g == column)
    }
}

static MODELS: RwLock<BTreeMap<String, Arc<ModelMeta>>> = RwLock::new(BTreeMap::new());

fn strings(value: &serde_json::Value) -> Vec<String> {
    value
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
        .unwrap_or_default()
}

fn text(value: &serde_json::Value, key: &str) -> Option<String> {
    value.get(key).and_then(|v| v.as_str()).map(str::to_owned)
}

fn unique_ids(class: &str, traits: &[String]) -> Vec<String> {
    let has = |name: &str| traits.iter().any(|t| t.ends_with(name));
    if !has("HasUlids") && !has("HasUuids") {
        return Vec::new();
    }
    match class {
        "App\\Models\\BillingAgreement" => vec!["ulid".into()],
        _ => vec!["id".into()],
    }
}

pub fn install(models: &serde_json::Value) {
    let mut registry = MODELS.write().expect("models");
    for model in models.as_array().into_iter().flatten() {
        let Some(class) = text(model, "class") else { continue };
        let relations = model
            .get("relations")
            .and_then(|r| r.as_array())
            .into_iter()
            .flatten()
            .filter_map(|r| {
                let name = text(r, "name")?;
                Some((
                    name.clone(),
                    RelationMeta {
                        name,
                        kind: text(r, "type").unwrap_or_default(),
                        related: text(r, "related").unwrap_or_default(),
                        foreign_key: text(r, "foreign_key"),
                        owner_key: text(r, "owner_key"),
                        local_key: text(r, "local_key"),
                        morph_type: text(r, "morph_type"),
                        morph_class: text(r, "morph_class"),
                    },
                ))
            })
            .collect();
        let casts = model
            .get("casts")
            .and_then(|c| c.as_object())
            .map(|c| c.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned()))).collect())
            .unwrap_or_default();
        let meta = ModelMeta {
            class: class.clone(),
            table: text(model, "table").unwrap_or_default(),
            key: text(model, "key").unwrap_or_else(|| "id".into()),
            route_key: text(model, "route_key").or_else(|| text(model, "key")).unwrap_or_else(|| "id".into()),
            incrementing: model.get("incrementing").and_then(|v| v.as_bool()).unwrap_or(true),
            timestamps: model.get("timestamps").and_then(|v| v.as_bool()).unwrap_or(true),
            soft_deletes: strings(&model["traits"]).iter().any(|t| t == "Illuminate\\Database\\Eloquent\\SoftDeletes"),
            unique_ids: unique_ids(&class, &strings(&model["traits"])),
            casts,
            fillable: strings(&model["fillable"]),
            guarded: strings(&model["guarded"]),
            hidden: strings(&model["hidden"]),
            relations,
        };
        registry.insert(class.to_ascii_lowercase(), Arc::new(meta));
    }
    for child in ["App\\Models\\Gateway", "App\\Models\\Server"] {
        let parent = registry.get("app\\models\\extension").cloned();
        if let (Some(parent), Some(meta)) = (parent, registry.get(&child.to_ascii_lowercase()).cloned()) {
            let mut meta = (*meta).clone();
            for (name, relation) in &parent.relations {
                let mut relation = relation.clone();
                if relation.morph_class.is_some() {
                    relation.morph_class = Some(child.to_owned());
                }
                meta.relations.entry(name.clone()).or_insert(relation);
            }
            registry.insert(child.to_ascii_lowercase(), Arc::new(meta));
        }
    }
}

pub fn get(class: &str) -> Option<Arc<ModelMeta>> {
    MODELS
        .read()
        .expect("models")
        .get(&class.trim_start_matches('\\').to_ascii_lowercase())
        .cloned()
}
