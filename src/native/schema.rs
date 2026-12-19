use std::collections::{BTreeMap, BTreeSet};

use super::ty::Ty;
use crate::migrations::TableDef;
use crate::models_gen;
use crate::naming::{class_basename, ident};
use crate::probe::Probe;

#[derive(Debug, Clone)]
pub struct Rel {
    pub field: String,
    pub kind: String,
    pub related: String,
    pub nullable: bool,
}

#[derive(Debug, Clone, Default)]
pub struct ModelInfo {
    pub name: String,
    pub key: String,
    pub fields: BTreeMap<String, (String, Ty)>,
    pub relations: BTreeMap<String, Rel>,
    pub raw_relations: BTreeMap<String, String>,
    pub consts: BTreeMap<String, (Ty, String)>,
    pub declared: BTreeSet<String>,
    pub is_model: bool,
    pub dir: String,
    pub aliases: BTreeMap<String, String>,
    pub inputs: BTreeMap<String, String>,
    pub plain: bool,
    pub enum_unit: bool,
    pub defaults: BTreeMap<String, super::ast::Expr>,
    pub param_hints: BTreeMap<String, Ty>,
}

impl ModelInfo {
    pub fn field(&self, column: &str) -> Option<(String, Ty)> {
        self.fields.get(column).cloned()
    }

    pub fn relation(&self, php: &str) -> Option<&Rel> {
        self.relations.get(php)
    }

    pub fn is_raw_relation(&self, php: &str) -> bool {
        self.raw_relations.contains_key(php)
    }

    pub fn key_ty(&self) -> Ty {
        self.fields
            .get(&self.key)
            .map(|(_, t)| t.clone())
            .unwrap_or(Ty::Int("u64"))
    }

    pub fn taken(&self, name: &str) -> bool {
        self.fields.values().any(|(f, _)| f == name)
            || self.relations.values().any(|r| r.field == name)
            || super::bind::GENERATED_METHODS.contains(&name)
    }
}

#[derive(Debug, Default)]
pub struct Schema {
    pub models: BTreeMap<String, ModelInfo>,
    pub enums: BTreeMap<String, Vec<(String, String)>>,
    pub classes: BTreeMap<String, String>,
    pub settings: BTreeMap<String, String>,
    pub by_fqcn: BTreeMap<String, String>,
    pub config_tables: BTreeMap<String, String>,
    pub routes: BTreeMap<String, String>,
}

impl Schema {
    pub fn model(&self, name: &str) -> Option<&ModelInfo> {
        self.models.get(name)
    }

    pub fn path(&self, name: &str) -> String {
        match self.models.get(name) {
            Some(info) if info.dir.starts_with("extensions") => format!("crate::extensions::{name}"),
            Some(info) if info.dir == "app/Events" => format!("crate::events::{name}"),
            Some(info) if info.dir == "app/Jobs" => format!("crate::jobs::{name}"),
            Some(info) if !info.is_model => format!("crate::classes::{name}"),
            _ => format!("crate::models::{name}"),
        }
    }

    pub fn build(probe: &Probe, tables: &BTreeMap<String, TableDef>) -> Schema {
        let mut models = BTreeMap::new();
        let groups = crate::morphs::groups(probe, tables);
        let mut by_fqcn = BTreeMap::new();
        for model in &probe.models {
            let Some(table) = tables.get(&model.table) else { continue };
            let mut info = ModelInfo {
                name: model.short.clone(),
                key: model.key.clone(),
                is_model: true,
                dir: "app/Models".into(),
                ..Default::default()
            };
            for column in &table.columns {
                let mut ty = Ty::from_rust(&models_gen::column_type(
                    column,
                    model.casts.get(&column.name).map(String::as_str),
                ));
                if column.nullable {
                    ty = Ty::Opt(Box::new(ty));
                }
                let field = ident(&column.name);
                let field = if field.starts_with("r#")
                    || ["query", "find", "create", "update", "delete"].contains(&field.as_str())
                {
                    format!("{}_column", column.name)
                } else {
                    field
                };
                info.fields.insert(column.name.clone(), (field, ty));
            }
            if model.authenticatable && table.column("remember_token").is_none() {
                info.fields.insert(
                    "remember_token".into(),
                    ("remember_token".into(), Ty::Opt(Box::new(Ty::Other("laravel::auth::RememberToken".into())))),
                );
            }
            for relation in &model.relations {
                let related = class_basename(&relation.related).to_owned();
                let scaffolded = probe
                    .model(&relation.related)
                    .is_some_and(|m| tables.contains_key(&m.table));
                let morph = groups.iter().find(|g| {
                    relation.foreign_key.as_deref() == Some(&format!("{}_id", g.morph))
                        && (g.child == related || g.child == model.short)
                });
                let supported = scaffolded
                    && match relation.kind.as_str() {
                        "BelongsTo" | "HasMany" | "HasOne" | "BelongsToMany" => true,
                        "MorphMany" | "MorphOne" => morph.is_some_and(|g| g.child == related),
                        "MorphTo" => morph.is_some_and(|g| g.child == model.short),
                        "HasManyThrough" => crate::morphs::through(model, relation, probe, tables).is_some() || crate::morphs::pivot_through(model, relation, probe).is_some(),
                        _ => false,
                    };
                let fk_column = relation
                    .foreign_key
                    .as_deref()
                    .and_then(|fk| table.column(fk));
                if !supported || (relation.kind == "BelongsTo" && fk_column.is_none()) {
                    let fk = relation.foreign_key.clone().unwrap_or_default();
                    let reason = match relation.kind.as_str() {
                        _ if !scaffolded => format!("related {related} is not a scaffolded model"),
                        "BelongsTo" => format!("foreign key {fk} is not a column of {}, so the PHP relation is always null", model.table),
                        "HasManyThrough" => format!(
                            "no single pair of declared has-many relations reaches {related} by {fk}; laravel-rust's has_many_through is built from two declared relations"
                        ),
                        "MorphTo" => "no morphMany or morphOne points at it, so the #[morph] enum's members are unknown".into(),
                        "MorphMany" | "MorphOne" => format!("{related} has no {fk} morph columns"),
                        other => format!("{other} has no laravel-rust equivalent"),
                    };
                    info.raw_relations.insert(relation.name.clone(), reason);
                    continue;
                }
                let (field, related) = match (relation.kind.as_str(), morph) {
                    ("MorphTo", Some(g)) => (ident(&g.morph), g.enum_name.clone()),
                    _ => (crate::morphs::relation_field(model, relation, tables), related),
                };
                info.relations.insert(
                    relation.name.clone(),
                    Rel {
                        field,
                        kind: relation.kind.clone(),
                        related,
                        nullable: fk_column.is_some_and(|c| c.nullable),
                    },
                );
            }
            for group in groups.iter().filter(|g| g.child == model.short) {
                if !info.relations.values().any(|r| r.kind == "MorphTo" && r.field == ident(&group.morph)) {
                    info.relations.insert(
                        group.morph.clone(),
                        Rel { field: ident(&group.morph), kind: "MorphTo".into(), related: group.enum_name.clone(), nullable: group.nullable },
                    );
                }
            }
            models.insert(info.name.clone(), info);
            by_fqcn.insert(model.class.clone(), model.short.clone());
        }
        Schema { models, enums: BTreeMap::new(), classes: BTreeMap::new(), settings: BTreeMap::new(), by_fqcn, config_tables: BTreeMap::new(), routes: BTreeMap::new() }
    }
}
