use std::collections::BTreeMap;

use super::ty::Ty;
use crate::migrations::TableDef;
use crate::models_gen;
use crate::naming::{class_basename, ident, snake};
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
    pub raw_relations: Vec<String>,
    pub consts: BTreeMap<String, (Ty, String)>,
}

impl ModelInfo {
    pub fn field(&self, column: &str) -> Option<(String, Ty)> {
        self.fields.get(column).cloned()
    }

    pub fn relation(&self, php: &str) -> Option<&Rel> {
        self.relations.get(php)
    }

    pub fn is_raw_relation(&self, php: &str) -> bool {
        self.raw_relations.iter().any(|r| r == php)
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
}

impl Schema {
    pub fn model(&self, name: &str) -> Option<&ModelInfo> {
        self.models.get(name)
    }

    pub fn build(probe: &Probe, tables: &BTreeMap<String, TableDef>) -> Schema {
        let mut models = BTreeMap::new();
        for model in &probe.models {
            let Some(table) = tables.get(&model.table) else { continue };
            let mut info = ModelInfo {
                name: model.short.clone(),
                key: model.key.clone(),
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
                let supported = matches!(
                    relation.kind.as_str(),
                    "BelongsTo" | "HasMany" | "HasOne" | "BelongsToMany"
                ) && probe
                    .model(&relation.related)
                    .is_some_and(|m| tables.contains_key(&m.table));
                let fk_column = relation
                    .foreign_key
                    .as_deref()
                    .and_then(|fk| table.column(fk));
                if !supported || (relation.kind == "BelongsTo" && fk_column.is_none()) {
                    info.raw_relations.push(relation.name.clone());
                    continue;
                }
                let mut field = ident(&snake(&relation.name));
                if table.column(&field).is_some() {
                    field = ident(&format!("{field}_{}", snake(&related)));
                }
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
            models.insert(info.name.clone(), info);
        }
        Schema { models, enums: BTreeMap::new(), classes: BTreeMap::new(), settings: BTreeMap::new() }
    }
}
