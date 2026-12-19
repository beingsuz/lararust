use std::collections::BTreeMap;

use crate::migrations::TableDef;
use crate::naming::{class_basename, ident, snake};
use crate::probe::{Model, Probe, Relation};

#[derive(Debug, Clone)]
pub struct MorphGroup {
    pub child: String,
    pub morph: String,
    pub enum_name: String,
    pub parents: Vec<(String, String)>,
    pub nullable: bool,
}

pub fn relation_field(model: &Model, relation: &Relation, tables: &BTreeMap<String, TableDef>) -> String {
    let related = class_basename(&relation.related);
    let field = ident(&snake(&relation.name));
    if tables.get(&model.table).is_some_and(|t| t.column(&field).is_some()) {
        ident(&format!("{field}_{}", snake(related)))
    } else {
        field
    }
}

static WRITTEN: std::sync::RwLock<BTreeMap<String, Vec<String>>> = std::sync::RwLock::new(BTreeMap::new());

pub fn set_written_parents(parents: BTreeMap<String, Vec<String>>) {
    if let Ok(mut written) = WRITTEN.write() {
        *written = parents;
    }
}

fn key_kind(model: &Model, tables: &BTreeMap<String, TableDef>) -> Option<String> {
    tables.get(&model.table)?.column(&model.key).map(|c| c.kind.clone())
}

fn integer_key(kind: &str) -> bool {
    matches!(kind, "id" | "foreignId" | "bigIncrements" | "increments" | "unsignedBigInteger")
}

pub fn groups(probe: &Probe, tables: &BTreeMap<String, TableDef>) -> Vec<MorphGroup> {
    let mut groups: BTreeMap<(String, String), MorphGroup> = BTreeMap::new();
    for parent in &probe.models {
        if !tables.contains_key(&parent.table) {
            continue;
        }
        for relation in &parent.relations {
            if !matches!(relation.kind.as_str(), "MorphMany" | "MorphOne") {
                continue;
            }
            let Some(child) = probe.model(&relation.related) else { continue };
            let Some(child_table) = tables.get(&child.table) else { continue };
            let Some(morph) = relation.foreign_key.as_deref().and_then(|fk| fk.strip_suffix("_id")) else {
                continue;
            };
            let (Some(type_column), Some(id_column)) = (
                child_table.column(&format!("{morph}_type")),
                child_table.column(&format!("{morph}_id")),
            ) else {
                continue;
            };
            if !integer_key(&id_column.kind) {
                continue;
            }
            let group = groups
                .entry((child.short.clone(), morph.to_owned()))
                .or_insert_with(|| MorphGroup {
                    child: child.short.clone(),
                    morph: morph.to_owned(),
                    enum_name: format!("{}{}", child.short, studly(morph)),
                    parents: Vec::new(),
                    nullable: type_column.nullable,
                });
            for sibling in probe.models.iter().filter(|m| m.table == parent.table) {
                if !group.parents.iter().any(|(s, _)| *s == sibling.short) {
                    group.parents.push((sibling.short.clone(), sibling.class.clone()));
                }
            }
        }
    }
    let written = WRITTEN.read().map(|w| w.clone()).unwrap_or_default();
    for group in groups.values_mut() {
        for class in written.get(&group.morph).into_iter().flatten() {
            let Some(model) = probe.models.iter().find(|m| m.class == *class && tables.contains_key(&m.table)) else { continue };
            if !group.parents.iter().any(|(s, _)| *s == model.short) {
                group.parents.push((model.short.clone(), model.class.clone()));
            }
        }
    }
    groups
        .into_values()
        .filter(|g| {
            g.parents.iter().all(|(short, _)| {
                probe
                    .model(short)
                    .and_then(|m| key_kind(m, tables))
                    .is_some_and(|k| integer_key(&k))
            })
        })
        .collect()
}

pub fn morph_names(groups: &[MorphGroup]) -> BTreeMap<String, String> {
    groups
        .iter()
        .flat_map(|g| g.parents.iter().cloned())
        .collect()
}

pub struct PivotThrough {
    pub table: String,
    pub foreign: String,
    pub related: String,
    pub filter: Option<(String, String)>,
    pub extra: Vec<String>,
}

pub fn pivot_through(model: &Model, relation: &Relation, probe: &Probe) -> Option<PivotThrough> {
    let source = &model.source.as_ref()?.code;
    let pattern = format!(
        r"function {}\(\)\s*(?::\s*\w+\s*)?\{{\s*return \$this->hasManyThrough\((\w+)::class,\s*(\w+)::class,\s*'(\w+)',\s*'(\w+)',\s*'(\w+)',\s*'(\w+)'\)(?:->where\('(\w+)',\s*(\w+)::class\))?((?:->(?:where\('[\w.]+',\s*(?:true|false)\)|orderBy\('[\w.]+',\s*'(?:asc|desc)'\)))*);\s*\}}",
        regex::escape(&relation.name)
    );
    let captures = regex::Regex::new(&pattern).ok()?.captures(source)?;
    let target = probe.model(&relation.related)?;
    let middle = probe.models.iter().find(|m| m.short == captures[2])?;
    if captures[4] != target.key || captures[5] != model.key {
        return None;
    }
    let filter = match (captures.get(7), captures.get(8)) {
        (Some(column), Some(class)) if class.as_str() == model.short => Some((format!("{}.{}", middle.table, column.as_str()), model.class.clone())),
        (None, None) => None,
        _ => return None,
    };
    let mut extra = Vec::new();
    let flags = regex::Regex::new(r"->where\('([\w.]+)',\s*(true|false)\)").ok()?;
    for flag in flags.captures_iter(captures.get(9).map_or("", |m| m.as_str())) {
        let column = flag[1].strip_prefix(&format!("{}.", target.table)).unwrap_or(&flag[1]);
        extra.push(format!("laravel::db::col({}).eq({})", crate::naming::rust_string(&format!("{}.{column}", target.table)), &flag[2]));
    }
    Some(PivotThrough { table: middle.table.clone(), foreign: captures[3].to_owned(), related: captures[6].to_owned(), filter, extra })
}

pub fn through(
    model: &Model,
    relation: &Relation,
    probe: &Probe,
    tables: &BTreeMap<String, TableDef>,
) -> Option<(String, String, String)> {
    let target = probe.model(&relation.related)?;
    let fk = relation.foreign_key.as_deref()?;
    let mut paths = Vec::new();
    for first in model.relations.iter().filter(|r| matches!(r.kind.as_str(), "HasMany" | "HasOne")) {
        let Some(middle) = probe.model(&first.related) else { continue };
        for second in middle.relations.iter().filter(|r| r.kind == "HasMany" || r.kind == "HasOne") {
            if second.related == target.class && second.foreign_key.as_deref() == Some(fk) {
                paths.push((
                    relation_field(model, first, tables),
                    middle.short.clone(),
                    relation_field(middle, second, tables),
                ));
            }
        }
    }
    if paths.len() == 1 { paths.pop() } else { None }
}

fn studly(name: &str) -> String {
    name.split('_')
        .map(|part| {
            let mut chars = part.chars();
            chars
                .next()
                .map(|c| c.to_uppercase().chain(chars).collect::<String>())
                .unwrap_or_default()
        })
        .collect()
}
