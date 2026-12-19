//! Generating Laravel for Rust models from Eloquent models and the replayed schema.

use std::collections::{BTreeMap, BTreeSet};

use crate::migrations::{ColumnDef, TableDef};
use crate::naming::{class_basename, default_table, ident, rust_string, snake};
use crate::probe::{Model, Probe};

/// The Rust type of a column, without the `Option` a nullable column adds.
pub fn column_type(column: &ColumnDef, cast: Option<&str>) -> String {
    let unsigned_key = matches!(
        column.kind.as_str(),
        "id" | "foreignId" | "bigIncrements" | "increments" | "unsignedBigInteger"
    );
    let cast = cast.filter(|c| !(unsigned_key && matches!(*c, "int" | "integer")));
    if let Some(cast) = cast {
        if cast.starts_with("crate::enums::") {
            return cast.to_owned();
        }
        if matches!(cast, "encrypted:array" | "encrypted:json" | "encrypted:object" | "encrypted:collection") {
            return "laravel::crypt::Encrypted<serde_json::Value>".into();
        }
        let cast = cast.split(':').next().unwrap_or(cast);
        match cast {
            "bool" | "boolean" => return "bool".into(),
            "int" | "integer" => return "i64".into(),
            "float" | "double" | "real" => return "f64".into(),
            "decimal" => return "laravel::numeric::Decimal".into(),
            "array" | "json" | "object" | "collection" => {
                return "serde_json::Value".into();
            }
            "encrypted" => return "laravel::crypt::Encrypted<String>".into(),
            "datetime" | "immutable_datetime" | "timestamp" => return "Timestamp".into(),
            "date" | "immutable_date" if matches!(column.kind.as_str(), "dateTime" | "dateTimeTz" | "timestamp" | "timestampTz") => {
                return "Timestamp".into();
            }
            "date" | "immutable_date" => return "laravel::time::civil::Date".into(),
            "hashed" => return "laravel::hash::PasswordHash".into(),
            _ => {}
        }
    }
    match column.kind.as_str() {
        "id" | "foreignId" | "bigIncrements" | "increments" | "unsignedBigInteger" => "u64",
        "bigInteger" | "integer" | "mediumInteger" | "smallInteger" | "tinyInteger"
        | "unsignedInteger" | "unsignedMediumInteger" | "unsignedSmallInteger"
        | "unsignedTinyInteger" => "i64",
        "float" | "double" => "f64",
        "decimal" => "laravel::numeric::Decimal",
        "boolean" => "bool",
        "json" | "jsonb" => "serde_json::Value",
        "date" => "laravel::time::civil::Date",
        "time" | "timeTz" => "laravel::time::civil::Time",
        "dateTime" | "dateTimeTz" => "laravel::time::civil::DateTime",
        "timestamp" | "timestampTz" | "softDeletes" => "Timestamp",
        "year" => "i32",
        "binary" => "Vec<u8>",
        "uuid" | "foreignUuid" => "laravel::str::Uuid",
        "ulid" | "foreignUlid" => "laravel::str::Ulid",
        "ipAddress" => "std::net::IpAddr",
        "rememberToken" => "laravel::auth::RememberToken",
        _ => "String",
    }
    .to_owned()
}

pub struct Generated {
    pub file: String,
    pub code: String,
    pub notes: Vec<String>,
}

/// The fields of `model`'s columns, with their Rust types, for fill structs to match.
pub fn field_types(
    model: &Model,
    probe: &Probe,
    tables: &BTreeMap<String, TableDef>,
) -> BTreeMap<String, (String, bool)> {
    let Some(table) = tables.get(&model.table) else {
        return BTreeMap::new();
    };
    let morph_types: Vec<String> = crate::morphs::groups(probe, tables)
        .into_iter()
        .filter(|g| g.child == model.short)
        .map(|g| format!("{}_type", g.morph))
        .collect();
    table
        .columns
        .iter()
        .filter(|c| !morph_types.contains(&c.name))
        .map(|c| {
            (
                c.name.clone(),
                (
                    column_type(c, model.casts.get(&c.name).map(String::as_str)),
                    c.nullable,
                ),
            )
        })
        .collect()
}

pub fn generate(model: &Model, probe: &Probe, tables: &BTreeMap<String, TableDef>) -> Generated {
    let mut notes = Vec::new();
    let name = model.short.clone();
    let mut uses: BTreeSet<String> = BTreeSet::from(["laravel::model::model".to_owned()]);
    let mut attrs = Vec::new();
    if model.table != default_table(&name) {
        attrs.push(format!("table = {}", rust_string(&model.table)));
    }
    if model.route_key != model.key && !model.route_key.is_empty() {
        attrs.push(format!("route_key = {}", rust_string(&model.route_key)));
    }
    let groups = crate::morphs::groups(probe, tables);
    if let Some(class) = crate::morphs::morph_names(&groups).get(&name) {
        attrs.push(format!("morph = {}", rust_string(class)));
    }
    let own: Vec<&crate::morphs::MorphGroup> = groups.iter().filter(|g| g.child == name).collect();
    let mut lines = Vec::new();
    match tables.get(&model.table) {
        Some(table) => {
            for column in &table.columns {
                let mut ty = column_type(column, model.casts.get(&column.name).map(String::as_str));
                if let Some(group) = own.iter().find(|g| column.name == format!("{}_type", g.morph)) {
                    uses.insert("laravel::model::MorphType".into());
                    ty = format!("MorphType<{}>", group.enum_name);
                }
                if ty == "Timestamp" {
                    uses.insert("laravel::time::Timestamp".into());
                }
                if column.nullable {
                    ty = format!("Option<{ty}>");
                }
                if column.name == model.key && model.key != "id" {
                    lines.push("    #[key]".to_owned());
                }
                if !column.values.is_empty() {
                    let values: Vec<String> =
                        column.values.iter().map(|v| rust_string(v)).collect();
                    notes.push(format!(
                        "{name}::{}: one of {}; a #[derive(Enum)] type fits",
                        column.name,
                        values.join(", ")
                    ));
                }
                if column.has_default {
                    lines.push("    #[default]".to_owned());
                }
                if model.hidden.contains(&column.name) || ty.contains("laravel::crypt::Encrypted<") {
                    lines.push("    #[serde(skip)]".to_owned());
                }
                let field = ident(&column.name);
                if field.starts_with("r#")
                    || ["query", "find", "create", "update", "delete"].contains(&field.as_str())
                {
                    lines.push(format!("    #[column({})]", rust_string(&column.name)));
                    lines.push(format!("    pub {}_column: {ty},", column.name));
                } else {
                    lines.push(format!("    pub {field}: {ty},"));
                }
            }
        }
        None => notes.push(format!(
            "{name}: no migration creates table `{}`; add its fields by hand",
            model.table
        )),
    }
    for relation in &model.relations {
        let related = class_basename(&relation.related).to_owned();
        if probe
            .model(&relation.related)
            .is_none_or(|m| !tables.contains_key(&m.table))
        {
            notes.push(format!(
                "{name}::{}: related model {related} isn't in app/Models",
                relation.name
            ));
            continue;
        }
        let field = crate::morphs::relation_field(model, relation, tables);
        let table = tables.get(&model.table);
        let morph_of = |related: &str| {
            groups.iter().find(|g| {
                g.child == related
                    && relation.foreign_key.as_deref() == Some(&format!("{}_id", g.morph))
            })
        };
        let (attr, wrapper, args) = match relation.kind.as_str() {
            "MorphMany" | "MorphOne" if morph_of(&related).is_some() => {
                let group = morph_of(&related).expect("checked");
                let args = vec![format!("{related}::{}", group.morph)];
                if relation.kind == "MorphMany" {
                    ("morph_many", format!("MorphMany<{related}>"), args)
                } else {
                    ("morph_one", format!("MorphOne<Option<{related}>>"), args)
                }
            }
            "MorphTo" if own.iter().any(|g| relation.foreign_key.as_deref() == Some(&format!("{}_id", g.morph))) => {
                continue;
            }
            "HasManyThrough" if crate::morphs::pivot_through(model, relation, probe).is_some() => {
                let pivot = crate::morphs::pivot_through(model, relation, probe).expect("checked");
                let mut args = vec![
                    format!("table = {}", rust_string(&pivot.table)),
                    format!("foreign_join_key = {}", rust_string(&pivot.foreign)),
                    format!("related_join_key = {}", rust_string(&pivot.related)),
                ];
                let mut filters = pivot.extra.clone();
                if let Some((column, value)) = &pivot.filter {
                    filters.push(format!("laravel::db::col({}).eq({})", rust_string(column), rust_string(value)));
                }
                if !filters.is_empty() {
                    args.push(format!("filter = {}", filters.join(" & ")));
                }
                ("belongs_to_many", format!("BelongsToMany<{related}>"), args)
            }
            "HasManyThrough" if crate::morphs::through(model, relation, probe, tables).is_some() => {
                let (first, middle, second) = crate::morphs::through(model, relation, probe, tables).expect("checked");
                if middle != name {
                    uses.insert(format!("super::{middle}"));
                }
                (
                    "has_many_through",
                    format!("HasManyThrough<{related}>"),
                    vec![format!("{name}::{first}"), format!("{middle}::{second}")],
                )
            }
            "BelongsTo" => {
                let fk = relation.foreign_key.clone().unwrap_or_default();
                let Some(column) = table.and_then(|t| t.column(&fk)) else {
                    notes.push(format!(
                        "{name}::{}: foreign key `{fk}` isn't a column of `{}`; port by hand",
                        relation.name, model.table
                    ));
                    continue;
                };
                let nullable = column.nullable;
                let mut args = Vec::new();
                if fk != format!("{field}_id") {
                    args.push(format!("foreign_key = {}", rust_string(&fk)));
                }
                if relation.owner_key.as_deref().is_some_and(|k| k != "id") {
                    args.push(format!(
                        "owner_key = {}",
                        rust_string(relation.owner_key.as_deref().unwrap_or_default())
                    ));
                }
                let ty = if nullable {
                    format!("BelongsTo<Option<{related}>>")
                } else {
                    format!("BelongsTo<{related}>")
                };
                ("belongs_to", ty, args)
            }
            "HasMany" | "HasOne" => {
                let fk = relation.foreign_key.clone().unwrap_or_default();
                let mut args = Vec::new();
                if fk != format!("{}_id", snake(&name)) {
                    args.push(format!("foreign_key = {}", rust_string(&fk)));
                }
                if relation.local_key.as_deref().is_some_and(|k| k != "id") {
                    args.push(format!(
                        "local_key = {}",
                        rust_string(relation.local_key.as_deref().unwrap_or_default())
                    ));
                }
                if relation.kind == "HasMany" {
                    ("has_many", format!("HasMany<{related}>"), args)
                } else {
                    ("has_one", format!("HasOne<Option<{related}>>"), args)
                }
            }
            "BelongsToMany" => {
                let mut pair = [snake(&name), snake(&related)];
                pair.sort();
                let mut args = Vec::new();
                let table = relation.pivot_table.clone().unwrap_or_default();
                if table != pair.join("_") {
                    args.push(format!("table = {}", rust_string(&table)));
                }
                if relation
                    .foreign_pivot_key
                    .as_deref()
                    .is_some_and(|k| k != format!("{}_id", snake(&name)))
                {
                    args.push(format!(
                        "foreign_join_key = {}",
                        rust_string(relation.foreign_pivot_key.as_deref().unwrap_or_default())
                    ));
                }
                if relation
                    .related_pivot_key
                    .as_deref()
                    .is_some_and(|k| k != format!("{}_id", snake(&related)))
                {
                    args.push(format!(
                        "related_join_key = {}",
                        rust_string(relation.related_pivot_key.as_deref().unwrap_or_default())
                    ));
                }
                ("belongs_to_many", format!("BelongsToMany<{related}>"), args)
            }
            other => {
                notes.push(format!(
                    "{name}::{}: {other} relationships need porting by hand",
                    relation.name
                ));
                continue;
            }
        };
        let mut args = args;
        if let Some(Ok(Some(_))) = probe.model(&relation.related).map(crate::scopes::of) {
            let scope = format!("{related}::default_scope()");
            match args.iter().position(|a| a.starts_with("filter = ")) {
                Some(i) => args[i] = format!("filter = ({}) & {scope}", &args[i]["filter = ".len()..]),
                None => args.push(format!("filter = {scope}")),
            }
        }
        let wrapper_name = wrapper.split('<').next().unwrap_or_default().to_owned();
        uses.insert(format!("laravel::model::{wrapper_name}"));
        if related != name {
            uses.insert(format!("super::{related}"));
        }
        lines.push(String::new());
        lines.push(if args.is_empty() {
            format!("    #[{attr}]")
        } else {
            format!("    #[{attr}({})]", args.join(", "))
        });
        lines.push(format!("    pub {field}: {wrapper},"));
    }
    let mut morph_enums = Vec::new();
    for group in &own {
        uses.insert("laravel::model::MorphTo".into());
        uses.insert("laravel::model::morph".into());
        let mut variants = Vec::new();
        for (parent, _) in &group.parents {
            if *parent != name {
                uses.insert(format!("super::{parent}"));
            }
            variants.push(format!("    {parent}({parent}),"));
        }
        morph_enums.push(format!("#[morph]\npub enum {} {{\n{}\n}}\n\n", group.enum_name, variants.join("\n")));
        let ty = if group.nullable {
            format!("MorphTo<Option<{}>>", group.enum_name)
        } else {
            format!("MorphTo<{}>", group.enum_name)
        };
        lines.push(String::new());
        lines.push("    #[morph_to]".to_owned());
        lines.push(format!("    pub {}: {ty},", ident(&group.morph)));
    }
    for cast in model.casts.values() {
        if cast.contains('\\') {
            notes.push(format!(
                "{name}: cast `{cast}` needs a #[derive(Enum)] or db::Json type"
            ));
        }
    }
    if !model.appends.is_empty() {
        notes.push(format!(
            "{name}: appended attributes {:?} need porting by hand",
            model.appends
        ));
    }
    if !model.with.is_empty() {
        notes.push(format!(
            "{name}: $with {:?} eager loads by default; add .with(..) where it's queried",
            model.with
        ));
    }
    let mut model_uses: Vec<String> = Vec::new();
    let laravel_model: Vec<String> = uses
        .iter()
        .filter_map(|u| u.strip_prefix("laravel::model::").map(str::to_owned))
        .collect();
    model_uses.push(format!(
        "use laravel::model::{{{}}};",
        laravel_model.join(", ")
    ));
    for u in uses.iter().filter(|u| !u.starts_with("laravel::model::")) {
        model_uses.push(format!("use {u};"));
    }
    if model.authenticatable
        && tables
            .get(&model.table)
            .is_some_and(|t| t.column("remember_token").is_none())
    {
        lines.insert(
            lines.iter().position(String::is_empty).unwrap_or(lines.len()),
            "    #[serde(skip)]\n    pub remember_token: Option<laravel::auth::RememberToken>,".to_owned(),
        );
        notes.push(format!(
            "{name}: Authenticatable needs `remember_token`; added by the lararust compat migration"
        ));
    }
    let mut header = if attrs.is_empty() {
        "#[model]".to_owned()
    } else {
        format!("#[model({})]", attrs.join(", "))
    };
    if model.authenticatable {
        header.push_str("\n#[derive(laravel::auth::Authenticatable)]");
    }
    let scope = match crate::scopes::of(model) {
        Ok(scope) => scope.map(|s| format!("\n{}", s.code(&name))).unwrap_or_default(),
        Err(note) => {
            notes.push(note);
            String::new()
        }
    };
    let code = format!(
        "{}\n\n{}{header}\npub struct {name} {{\n{}\n}}\n{scope}",
        model_uses.join("\n"),
        morph_enums.concat(),
        lines.join("\n")
    );
    Generated {
        file: format!("src/models/{}.rs", snake(&name)),
        code,
        notes,
    }
}

pub fn module_name(model: &Model) -> String {
    snake(&model.short)
}
