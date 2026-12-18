use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use tree_sitter::Node;

use super::scope::{Scope, locals};
use super::{File, method_fn, rust_ident, stmt};

#[derive(Debug, Clone, Default)]
pub struct ClassOut {
    pub name: String,
    pub fqcn: String,
    pub parent: Option<String>,
    pub meta: BTreeMap<String, String>,
    pub methods: Vec<String>,
    pub rust: String,
    pub rust_name: String,
}

pub fn class_ident(name: &str) -> String {
    let ident = rust_ident(name);
    if ident.starts_with(|c: char| c.is_ascii_lowercase() || c == '_') { format!("C{ident}") } else { ident }
}

pub fn translate(file: &File, node: Node) -> ClassOut {
    let name = node
        .child_by_field_name("name")
        .map(|n| file.text(n).to_owned())
        .unwrap_or_default();
    translate_named(file, node, name)
}

pub fn translate_named(file: &File, node: Node, name: String) -> ClassOut {
    let namespace = file.namespace.borrow().clone();
    let fqcn = if namespace.is_empty() { name.clone() } else { format!("{namespace}\\{name}") };
    let parent = node
        .named_children(&mut node.walk())
        .find(|c| c.kind() == "base_clause")
        .and_then(|b| b.named_children(&mut b.walk()).next())
        .map(|n| file.resolve(file.text(n)));
    let meta = attributes(file, node);
    let body = node
        .child_by_field_name("body")
        .or_else(|| node.named_children(&mut node.walk()).find(|c| c.kind() == "declaration_list"));
    let raw_members: Vec<Node> = body
        .map(|b| b.named_children(&mut b.walk()).collect())
        .unwrap_or_default();
    let (members, trait_members, direct_traits) = order_members(file, &raw_members);
    let methods: Vec<Node> = members
        .iter()
        .copied()
        .filter(|m| m.kind() == "method_declaration" && m.child_by_field_name("body").is_some())
        .collect();
    let method_names: BTreeSet<String> = methods
        .iter()
        .filter_map(|m| m.child_by_field_name("name"))
        .map(|n| file.text(n).to_ascii_lowercase())
        .collect();
    let mut scope = Scope::new(file, fqcn.clone(), parent.clone(), method_names.clone());
    scope.privates = methods
        .iter()
        .filter(|m| m.named_children(&mut m.walk()).any(|c| c.kind() == "visibility_modifier" && file.text(c).eq_ignore_ascii_case("private")))
        .filter_map(|m| m.child_by_field_name("name"))
        .map(|n| file.text(n).to_ascii_lowercase())
        .collect();
    scope.private_props = property_visibility(file, &members, &methods)
        .into_iter()
        .filter(|(_, v)| *v == "Private")
        .map(|(n, _)| n)
        .collect();
    let mut params = std::collections::BTreeMap::new();
    for method in &methods {
        let Some(name) = method.child_by_field_name("name") else { continue };
        let mut list = Vec::new();
        if let Some(formal) = method.child_by_field_name("parameters") {
            for param in formal.named_children(&mut formal.walk()) {
                let Some(pname) = param.child_by_field_name("name") else { continue };
                let default = param
                    .child_by_field_name("default_value")
                    .map(|d| super::expr::expr(&scope, d));
                list.push((file.text(pname).trim_start_matches('$').to_owned(), default));
            }
        }
        params.insert(file.text(name).to_ascii_lowercase(), list);
    }
    scope.params = std::rc::Rc::new(params);
    let mut ref_params = std::collections::BTreeMap::new();
    for method in &methods {
        let Some(name) = method.child_by_field_name("name") else { continue };
        let positions: Vec<usize> = method
            .child_by_field_name("parameters")
            .map(|formal| {
                formal
                    .named_children(&mut formal.walk())
                    .enumerate()
                    .filter(|(_, p)| p.child_by_field_name("reference_modifier").is_some())
                    .map(|(i, _)| i)
                    .collect()
            })
            .unwrap_or_default();
        if !positions.is_empty() {
            ref_params.insert(file.text(name).to_ascii_lowercase(), positions);
        }
    }
    let ref_names: Vec<String> = methods
        .iter()
        .filter(|m| m.child_by_field_name("body").is_some())
        .filter_map(|m| m.child_by_field_name("name").map(|n| file.text(n).to_owned()))
        .filter(|n| ref_params.contains_key(&n.to_ascii_lowercase()))
        .collect();
    scope.ref_params = std::rc::Rc::new(ref_params);
    let ident = class_ident(&name);
    let ref_methods = if ref_names.is_empty() { "None".to_owned() } else { format!("Some({ident}::ref_lookup)") };
    let is_enum = node.kind() == "enum_declaration";
    let is_interface = node.kind() == "interface_declaration";
    let is_abstract = node.named_children(&mut node.walk()).any(|c| c.kind() == "abstract_modifier");
    let is_final = node.named_children(&mut node.walk()).any(|c| c.kind() == "final_modifier");
    let all_methods: Vec<Node> = members.iter().copied().filter(|m| m.kind() == "method_declaration").collect();
    let cases: Vec<(String, Option<String>)> = members
        .iter()
        .filter(|m| m.kind() == "enum_case")
        .filter_map(|m| {
            let name = file.text(m.child_by_field_name("name")?).to_owned();
            let value = m.child_by_field_name("value").map(|v| super::expr::expr(&scope, v));
            Some((name, value))
        })
        .collect();
    let mut interfaces: Vec<String> = node
        .named_children(&mut node.walk())
        .filter(|c| c.kind() == "class_interface_clause" || (is_interface && c.kind() == "base_clause"))
        .flat_map(|c| c.named_children(&mut c.walk()).map(|n| file.resolve(file.text(n))).collect::<Vec<_>>())
        .collect();
    if is_enum {
        interfaces.push("UnitEnum".into());
        if cases.iter().any(|(_, v)| v.is_some()) {
            interfaces.push("BackedEnum".into());
        }
    }
    let parent = if is_interface { None } else { parent };
    let mut out = String::new();
    let file_id = file.file_id.as_str();
    let interface_list = interfaces.iter().map(|i| format!("{i:?}")).collect::<Vec<_>>().join(", ");
    let class_readonly = node.named_children(&mut node.walk()).any(|c| c.kind() == "readonly_modifier");
    let mut extra = String::new();
    let props = property_meta(&scope, &members, &trait_members, class_readonly);
    if !props.is_empty() {
        let _ = writeln!(extra, "    properties: &[{}],", props.join(", "));
    }
    let constant_bits = constant_flags(file, &members);
    if !constant_bits.is_empty() {
        let _ = writeln!(extra, "    constant_flags: &[{}],", constant_bits.join(", "));
    }
    let mut origins = Vec::new();
    if let Some(body) = node.child_by_field_name("body") {
        let mut pending: Option<(String, String)> = None;
        for child in body.named_children(&mut body.walk()) {
            match child.kind() {
                "comment" => {
                    pending = file
                        .text(child)
                        .strip_prefix("/*lararust-trait:")
                        .and_then(|rest| rest.strip_suffix("*/"))
                        .and_then(|rest| rest.split_once('|'))
                        .map(|(owner, path)| (owner.to_owned(), path.to_owned()));
                }
                "method_declaration" => {
                    if let (Some((owner, path)), Some(method)) = (pending.take(), child.child_by_field_name("name")) {
                        origins.push(format!("({:?}, {owner:?}, {path:?})", file.text(method).to_ascii_lowercase()));
                    }
                }
                _ => pending = None,
            }
        }
    }
    if !origins.is_empty() {
        let _ = writeln!(extra, "    method_origins: &[{}],", origins.join(", "));
    }
    let member_attrs = member_attribute_arms(&scope, &members);
    if !member_attrs.is_empty() {
        let _ = writeln!(extra, "    member_attributes: Some({ident}::member_attributes_fn),");
    }
    if let Some(backing) = node.named_children(&mut node.walk()).find(|c| c.kind() == "primitive_type") {
        let _ = writeln!(extra, "    enum_backing: Some({:?}),", file.text(backing).to_ascii_lowercase());
    }
    let _ = writeln!(
        out,
        "pub struct {ident};\n\npub static DEF_{ident}: php_rt::ClassDef = php_rt::ClassDef {{\n    parent: {:?},\n    interfaces: &[{interface_list}],\n    traits: &[{}],\n    is_abstract: {is_abstract},\n    is_interface: {is_interface},\n    is_final: {is_final},\n    methods: {ident}::lookup,\n    method_meta: {ident}::meta,\n    method_names: &[{}],\n    property_names: &[{}],\n    property_visibility: &[{}],\n    constant_names: &[{}],\n{extra}    attributes: Some({ident}::attributes_fn),\n    init_props: Some({ident}::init_props),\n    constants: {ident}::constants_fn,\n    statics: {ident}::statics_fn,\n    ref_methods: {ref_methods},\n    file: {file_id:?},\n    ..php_rt::ClassDef::new({fqcn:?})\n}};\n",
        parent.as_deref(),
        quoted(&direct_traits),
        quoted(&all_methods.iter().filter_map(|m| m.child_by_field_name("name")).map(|n| file.text(n).to_owned()).collect::<Vec<_>>()),
        quoted(&property_names(file, &members, &methods)),
        property_visibility(file, &members, &methods)
            .iter()
            .map(|(name, visibility)| format!("({name:?}, php_rt::class::Visibility::{visibility})"))
            .collect::<Vec<_>>()
            .join(", "),
        quoted(&constant_names(file, &members)),
    );
    out.push_str(&reflection_code(&scope, &ident, node, &all_methods, &trait_members, &member_attrs));
    let _ = writeln!(out, "impl {ident} {{");
    if !ref_names.is_empty() {
        let arms: String = ref_names
            .iter()
            .map(|n| format!("            {:?} => Some(Self::{}_refs),\n", n.to_ascii_lowercase(), method_fn(n)))
            .collect();
        let _ = writeln!(
            out,
            "    fn ref_lookup(name: &str) -> Option<php_rt::class::RefMethodFn> {{\n        match name {{\n{arms}            _ => None,\n        }}\n    }}\n"
        );
    }
    let _ = writeln!(out, "    pub const CLASS: &'static str = {fqcn:?};");
    let _ = writeln!(out, "    pub const PARENT: Option<&'static str> = {:?};", parent.as_deref());
    let _ = writeln!(
        out,
        "\n    pub fn register() {{\n        php_rt::class::register_class(&DEF_{ident});\n    }}\n\n    pub async fn create(args: Vec<php_rt::Value>) -> php_rt::Result<php_rt::Value> {{\n        php_rt::class::instantiate(Self::CLASS, args).await\n    }}\n\n    fn constants_fn(name: String) -> php_rt::BoxFuture<'static, php_rt::Result<Option<php_rt::Value>>> {{\n        Box::pin(Self::constant_opt(name))\n    }}\n\n    fn statics_fn(name: String) -> php_rt::BoxFuture<'static, php_rt::Result<Option<php_rt::Value>>> {{\n        Box::pin(Self::static_default(name))\n    }}\n"
    );
    out.push_str(&props_init(&scope, &members));
    out.push_str(&statics(&scope, &members));
    let case_arms: String = cases
        .iter()
        .map(|(name, _)| format!("            {name:?} => Self::case({name:?}).await?,\n"))
        .collect();
    out.push_str(&constants(&scope, &members, &case_arms));
    if is_enum {
        out.push_str(&enum_code(&cases, &ident));
    }
    let mut method_list = Vec::new();
    let mut lookup_arms = String::new();
    if is_enum {
        for (method, function) in [("cases", "enum_cases_fn"), ("from", "enum_from_fn"), ("tryfrom", "enum_try_from_fn")] {
            let _ = writeln!(
                lookup_arms,
                "            {method:?} => Some(php_rt::MethodInfo {{ func: Self::{function}, is_static: true, visibility: php_rt::Visibility::Public, class: Self::CLASS }}),"
            );
        }
    }
    for method in &methods {
        let (code, name) = method_code(&scope, *method);
        out.push_str(&code);
        let modifiers: Vec<String> = method
            .named_children(&mut method.walk())
            .filter(|c| matches!(c.kind(), "static_modifier" | "visibility_modifier"))
            .map(|c| file.text(c).to_ascii_lowercase())
            .collect();
        let is_static = modifiers.iter().any(|m| m == "static");
        let visibility = if modifiers.iter().any(|m| m == "private") {
            "Private"
        } else if modifiers.iter().any(|m| m == "protected") {
            "Protected"
        } else {
            "Public"
        };
        let _ = writeln!(
            lookup_arms,
            "            {:?} => Some(php_rt::MethodInfo {{ func: Self::{}, is_static: {is_static}, visibility: php_rt::Visibility::{visibility}, class: Self::CLASS }}),",
            name.to_ascii_lowercase(),
            method_fn(&name)
        );
        method_list.push(name);
    }
    let _ = writeln!(
        out,
        "    pub fn lookup(name: &str) -> Option<php_rt::MethodInfo> {{\n        match name {{\n{lookup_arms}            _ => None,\n        }}\n    }}\n}}\n"
    );
    let rust_name = class_ident(&name);
    ClassOut { name, fqcn, parent, meta, methods: method_list, rust: out, rust_name }
}

enum MemberItem<'a> {
    Member(Node<'a>),
    Segment(Vec<MemberItem<'a>>),
}

fn flatten_members<'a>(items: Vec<MemberItem<'a>>, from_trait: bool, out: &mut Vec<Node<'a>>, traits: &mut BTreeSet<usize>) {
    let mut segments = Vec::new();
    for item in items {
        match item {
            MemberItem::Member(node) => {
                if from_trait {
                    traits.insert(node.id());
                }
                out.push(node);
            }
            MemberItem::Segment(inner) => segments.push(inner),
        }
    }
    for inner in segments {
        flatten_members(inner, true, out, traits);
    }
}

fn order_members<'a>(file: &File, members: &[Node<'a>]) -> (Vec<Node<'a>>, BTreeSet<usize>, Vec<String>) {
    let mut stack: Vec<Vec<MemberItem<'a>>> = vec![Vec::new()];
    let mut direct = Vec::new();
    for member in members {
        if member.kind() == "comment" {
            let text = file.text(*member);
            if let Some(name) = text.strip_prefix("/*@trait ").and_then(|t| t.strip_suffix("*/")) {
                if stack.len() == 1 {
                    direct.push(name.to_owned());
                }
                stack.push(Vec::new());
                continue;
            }
            if text == "/*@endtrait*/" && stack.len() > 1 {
                let inner = stack.pop().unwrap_or_default();
                if let Some(top) = stack.last_mut() {
                    top.push(MemberItem::Segment(inner));
                }
                continue;
            }
        }
        if member.kind() == "use_declaration" && stack.len() == 1 {
            direct.extend(used_traits(file, std::slice::from_ref(member)));
        }
        if let Some(top) = stack.last_mut() {
            top.push(MemberItem::Member(*member));
        }
    }
    while stack.len() > 1 {
        let inner = stack.pop().unwrap_or_default();
        if let Some(top) = stack.last_mut() {
            top.push(MemberItem::Segment(inner));
        }
    }
    let mut out = Vec::new();
    let mut traits = BTreeSet::new();
    flatten_members(stack.pop().unwrap_or_default(), false, &mut out, &mut traits);
    (out, traits, direct)
}

fn has_hooks(member: &Node) -> bool {
    member.named_children(&mut member.walk()).any(|c| c.kind() == "property_hook_list")
}

fn modifier_bits(file: &File, node: Node, trait_member: bool) -> u32 {
    let mut bits = 0;
    let mut visibility = 1;
    for child in node.named_children(&mut node.walk()) {
        match child.kind() {
            "visibility_modifier" => {
                visibility = match file.text(child).to_ascii_lowercase().as_str() {
                    "private" => 4,
                    "protected" => 2,
                    _ => 1,
                }
            }
            "static_modifier" => bits |= 16,
            "final_modifier" => bits |= 32,
            "abstract_modifier" => bits |= 64,
            "readonly_modifier" => bits |= 128,
            _ => {}
        }
    }
    if trait_member {
        bits |= 1 << 18;
    }
    bits | visibility
}

fn prop_flags(mut bits: u32, typed: bool, has_default: bool, promoted: bool, readonly: bool) -> u32 {
    if readonly {
        bits |= 128;
    }
    if bits & 128 != 0 && bits & 1 != 0 {
        bits |= 2048;
    }
    if has_default || (!typed && !promoted) {
        bits |= 1 << 16;
    }
    if promoted {
        bits |= 1 << 17;
    }
    bits
}

fn type_literal(scope: &Scope, node: Option<Node>) -> String {
    node.map(|t| format!("Some({:?})", resolve_type(scope, scope.file.text(t)))).unwrap_or_else(|| "None".into())
}

fn property_meta(scope: &Scope, members: &[Node], trait_members: &BTreeSet<usize>, class_readonly: bool) -> Vec<String> {
    let file = scope.file;
    let mut out = Vec::new();
    for member in members {
        let from_trait = trait_members.contains(&member.id());
        if member.kind() == "property_declaration" {
            let type_node = member.child_by_field_name("type");
            let bits = modifier_bits(file, *member, from_trait);
            let readonly = class_readonly && bits & 16 == 0;
            for element in member.named_children(&mut member.walk()).filter(|e| e.kind() == "property_element") {
                let Some(name) = element.child_by_field_name("name") else { continue };
                let has_default = element.child_by_field_name("default_value").is_some() || has_hooks(member);
                out.push(format!(
                    "php_rt::class::PropMeta::new({:?}, {}, {})",
                    file.text(name).trim_start_matches('$'),
                    prop_flags(bits, type_node.is_some(), has_default, false, readonly),
                    type_literal(scope, type_node)
                ));
            }
        }
        if member.kind() == "method_declaration"
            && member.child_by_field_name("name").is_some_and(|n| file.text(n).eq_ignore_ascii_case("__construct"))
            && let Some(params) = member.child_by_field_name("parameters")
        {
            for param in params.named_children(&mut params.walk()).filter(|p| p.kind() == "property_promotion_parameter") {
                let Some(name) = param.child_by_field_name("name") else { continue };
                let type_node = param.child_by_field_name("type");
                let bits = modifier_bits(file, param, from_trait);
                out.push(format!(
                    "php_rt::class::PropMeta::new({:?}, {}, {})",
                    file.text(name).trim_start_matches(['&', '$']),
                    prop_flags(bits, type_node.is_some(), false, true, class_readonly),
                    type_literal(scope, type_node)
                ));
            }
        }
    }
    out
}

fn constant_flags(file: &File, members: &[Node]) -> Vec<String> {
    let mut out = Vec::new();
    for member in members.iter().filter(|m| m.kind() == "const_declaration") {
        let bits = modifier_bits(file, *member, false);
        if bits == 1 {
            continue;
        }
        for element in member.named_children(&mut member.walk()).filter(|e| e.kind() == "const_element") {
            if let Some(name) = element.named_child(0) {
                out.push(format!("({:?}, {bits})", file.text(name)));
            }
        }
    }
    out
}

fn member_attribute_arms(scope: &Scope, members: &[Node]) -> String {
    let file = scope.file;
    let mut arms = String::new();
    let mut arm = |keys: Vec<String>, items: String| {
        if !items.is_empty() && !keys.is_empty() {
            let pattern = keys.iter().map(|k| format!("{k:?}")).collect::<Vec<_>>().join(" | ");
            let _ = writeln!(arms, "                {pattern} => php_rt::Value::array([{items}]),");
        }
    };
    for member in members {
        match member.kind() {
            "property_declaration" => {
                let keys = member
                    .named_children(&mut member.walk())
                    .filter(|e| e.kind() == "property_element")
                    .filter_map(|e| e.child_by_field_name("name"))
                    .map(|n| format!("${}", file.text(n).trim_start_matches('$')))
                    .collect();
                arm(keys, attribute_items(scope, *member));
            }
            "const_declaration" => {
                let keys = member
                    .named_children(&mut member.walk())
                    .filter(|e| e.kind() == "const_element")
                    .filter_map(|e| e.named_child(0))
                    .map(|n| file.text(n).to_owned())
                    .collect();
                arm(keys, attribute_items(scope, *member));
            }
            "enum_case" => {
                let keys = member.child_by_field_name("name").map(|n| file.text(n).to_owned()).into_iter().collect();
                arm(keys, attribute_items(scope, *member));
            }
            "method_declaration" => {
                let Some(name) = member.child_by_field_name("name").map(|n| file.text(n).to_ascii_lowercase()) else { continue };
                arm(vec![format!("{name}()")], attribute_items(scope, *member));
                let Some(params) = member.child_by_field_name("parameters") else { continue };
                for param in params.named_children(&mut params.walk()) {
                    let Some(pname) = param.child_by_field_name("name") else { continue };
                    let pname = file.text(pname).trim_start_matches(['&', '$']).to_owned();
                    let mut keys = vec![format!("{name}()${pname}")];
                    if param.kind() == "property_promotion_parameter" {
                        keys.push(format!("${pname}"));
                    }
                    arm(keys, attribute_items(scope, param));
                }
            }
            _ => {}
        }
    }
    arms
}

fn attributes(file: &File, node: Node) -> BTreeMap<String, String> {
    let mut meta = BTreeMap::new();
    let Some(list) = node.child_by_field_name("attributes") else {
        return meta;
    };
    let mut stack = vec![list];
    while let Some(n) = stack.pop() {
        if n.kind() == "argument"
            && let (Some(key), Some(value)) = (
                n.child_by_field_name("name"),
                n.named_children(&mut n.walk()).last(),
            )
            && value.kind() == "string"
        {
            meta.insert(file.text(key).to_owned(), super::expr::string_literal(file, value));
        }
        stack.extend(n.named_children(&mut n.walk()));
    }
    meta
}

fn is_static(member: &Node) -> bool {
    member.named_children(&mut member.walk()).any(|c| c.kind() == "static_modifier")
}

fn statics(scope: &Scope, members: &[Node]) -> String {
    let file = scope.file;
    let mut arms = String::new();
    for member in members.iter().filter(|m| m.kind() == "property_declaration" && is_static(m)) {
        let mut cursor = member.walk();
        for element in member.named_children(&mut cursor).filter(|e| e.kind() == "property_element") {
            let Some(name) = element.child_by_field_name("name") else { continue };
            let name = file.text(name).trim_start_matches('$').to_owned();
            let value = element
                .child_by_field_name("default_value")
                .map(|d| super::expr::expr(scope, d))
                .unwrap_or_else(|| "php_rt::Value::Null".into());
            let _ = writeln!(arms, "            {name:?} => Some({value}),");
        }
    }
    format!(
        "    pub async fn static_default(name: String) -> php_rt::Result<Option<php_rt::Value>> {{\n        let ctx = php_rt::Ctx::for_static(Self::CLASS, Self::CLASS);\n        let _ = &ctx;\n        Ok(match name.as_str() {{\n{arms}            _ => None,\n        }})\n    }}\n\n"
    )
}

fn props_init(scope: &Scope, members: &[Node]) -> String {
    let file = scope.file;
    let mut body = String::new();
    for member in members.iter().filter(|m| m.kind() == "property_declaration" && !is_static(m)) {
        let typed = member.child_by_field_name("type").is_some() && !has_hooks(member);
        let mut cursor = member.walk();
        for element in member.named_children(&mut cursor).filter(|e| e.kind() == "property_element") {
            let Some(name) = element.child_by_field_name("name") else { continue };
            if typed && element.child_by_field_name("default_value").is_none() {
                continue;
            }
            let name = file.text(name).trim_start_matches('$').to_owned();
            let value = element
                .child_by_field_name("default_value")
                .map(|d| super::expr::expr(scope, d))
                .unwrap_or_else(|| "php_rt::Value::Null".into());
            if scope.private_props.contains(&name) {
                let _ = writeln!(body, "            let value = {value};\n            php_rt::class::put(&ctx.this, &php_rt::class::prop_key(&ctx.this, Self::CLASS, {name:?}), value);");
            } else {
                let _ = writeln!(body, "            let value = {value};\n            php_rt::class::put(&ctx.this, {name:?}, value);");
            }
        }
    }
    format!(
        "    fn init_props(this: php_rt::Value) -> php_rt::BoxFuture<'static, php_rt::Result<()>> {{\n        Box::pin(async move {{\n            let static_class = this.object().map(|o| o.class().to_owned()).unwrap_or_default();\n            let ctx = php_rt::Ctx {{ this, class: Self::CLASS, static_class: std::sync::Arc::from(static_class.as_str()) }};\n            let _ = &ctx;\n{body}            Ok(())\n        }})\n    }}\n\n"
    )
}

fn enum_code(cases: &[(String, Option<String>)], ident: &str) -> String {
    let values: String = cases
        .iter()
        .map(|(name, value)| format!("            {name:?} => {},\n", value.clone().unwrap_or_else(|| "php_rt::Value::Null".into())))
        .collect();
    let names: String = cases.iter().map(|(name, _)| format!("{name:?}, ")).collect();
    format!(
        "    pub const CASES: &'static [&'static str] = &[{names}];\n\n    pub async fn case(name: &str) -> php_rt::Result<php_rt::Value> {{\n        let ctx = php_rt::Ctx::for_static(Self::CLASS, Self::CLASS);\n        let _ = &ctx;\n        let value = match name {{\n{values}            _ => return Ok(php_rt::Value::Null),\n        }};\n        let key = format!(\"enum:{{}}::{{name}}\", Self::CLASS);\n        let owned = name.to_owned();\n        let cell = php_rt::class::static_var(&key, || async move {{\n            let object = php_rt::class::bare(&DEF_{ident}).await?;\n            php_rt::class::put(&object, \"name\", php_rt::Value::from(owned));\n            php_rt::class::put(&object, \"value\", value);\n            php_rt::class::put(&object, \"__enum_case\", php_rt::Value::Bool(true));\n            Ok(object)\n        }}).await?;\n        let case = cell.lock().expect(\"enum\").clone();\n        Ok(case)\n    }}\n\n    pub async fn enum_cases() -> php_rt::Result<php_rt::Value> {{\n        let mut out = Vec::new();\n        for name in Self::CASES {{\n            out.push(Self::case(name).await?);\n        }}\n        Ok(php_rt::Value::from(out))\n    }}\n\n    pub async fn enum_from(args: Vec<php_rt::Value>, lenient: bool) -> php_rt::Result<php_rt::Value> {{\n        let wanted = php_rt::arg(&args, 0);\n        for name in Self::CASES {{\n            let case = Self::case(name).await?;\n            if case.prop(\"value\").to_php_string() == wanted.to_php_string() {{\n                return Ok(case);\n            }}\n        }}\n        if lenient {{\n            return Ok(php_rt::Value::Null);\n        }}\n        let shown = match &wanted {{\n            php_rt::Value::Str(s) => format!(\"\\\"{{s}}\\\"\"),\n            other => other.to_php_string(),\n        }};\n        Err(php_rt::Error::of(\"ValueError\", format!(\"{{shown}} is not a valid backing value for enum {{}}\", Self::CLASS)))\n    }}\n\n    fn enum_cases_fn(_: php_rt::Ctx, _: Vec<php_rt::Value>) -> php_rt::BoxFuture<'static, php_rt::Result<php_rt::Value>> {{\n        Box::pin(Self::enum_cases())\n    }}\n\n    fn enum_from_fn(_: php_rt::Ctx, args: Vec<php_rt::Value>) -> php_rt::BoxFuture<'static, php_rt::Result<php_rt::Value>> {{\n        Box::pin(Self::enum_from(args, false))\n    }}\n\n    fn enum_try_from_fn(_: php_rt::Ctx, args: Vec<php_rt::Value>) -> php_rt::BoxFuture<'static, php_rt::Result<php_rt::Value>> {{\n        Box::pin(Self::enum_from(args, true))\n    }}\n\n"
    )
}

fn constants(scope: &Scope, members: &[Node], extra_arms: &str) -> String {
    let file = scope.file;
    let mut arms = String::from(extra_arms);
    for member in members.iter().filter(|m| m.kind() == "const_declaration") {
        let mut cursor = member.walk();
        for element in member.named_children(&mut cursor).filter(|e| e.kind() == "const_element") {
            let parts: Vec<Node> = element.named_children(&mut element.walk()).collect();
            let (Some(name), Some(value)) = (parts.first(), parts.last()) else { continue };
            let _ = writeln!(
                arms,
                "            {:?} => {},",
                file.text(*name),
                super::expr::expr(scope, *value)
            );
        }
    }
    format!(
        "    pub async fn constant_opt(name: String) -> php_rt::Result<Option<php_rt::Value>> {{\n        let ctx = php_rt::Ctx::for_static(Self::CLASS, Self::CLASS);\n        let _ = &ctx;\n        Ok(Some(match name.as_str() {{\n{arms}            _ => return Ok(None),\n        }}))\n    }}\n\n    pub async fn constant(name: &str) -> php_rt::Result<php_rt::Value> {{\n        Ok(Self::constant_opt(name.to_owned()).await?.unwrap_or_default())\n    }}\n\n"
    )
}

fn method_code(scope: &Scope, method: Node) -> (String, String) {
    let file = scope.file;
    let name = method
        .child_by_field_name("name")
        .map(|n| file.text(n).to_owned())
        .unwrap_or_default();
    let mut out = String::new();
    let by_ref = scope.ref_params.get(&name.to_ascii_lowercase()).cloned().unwrap_or_default();
    if by_ref.is_empty() {
        let _ = writeln!(
            out,
            "    pub fn {}(ctx: php_rt::Ctx, args: Vec<php_rt::Value>) -> php_rt::BoxFuture<'static, php_rt::Result<php_rt::Value>> {{\n        Box::pin(async move {{",
            method_fn(&name)
        );
    } else {
        let _ = writeln!(
            out,
            "    pub fn {0}(ctx: php_rt::Ctx, args: Vec<php_rt::Value>) -> php_rt::BoxFuture<'static, php_rt::Result<php_rt::Value>> {{\n        Box::pin(async move {{\n            let mut args = args;\n            Self::{0}_ref(ctx, &mut args).await\n        }})\n    }}\n\n    pub fn {0}_refs(ctx: php_rt::Ctx, args: Vec<php_rt::Value>) -> php_rt::BoxFuture<'static, php_rt::Result<(php_rt::Value, Vec<php_rt::Value>)>> {{\n        Box::pin(async move {{\n            let mut args = args;\n            let result = Self::{0}_ref(ctx, &mut args).await?;\n            Ok((result, args))\n        }})\n    }}\n\n    pub fn {0}_ref<'a>(ctx: php_rt::Ctx, args: &'a mut Vec<php_rt::Value>) -> php_rt::BoxFuture<'a, php_rt::Result<php_rt::Value>> {{\n        Box::pin(async move {{",
            method_fn(&name)
        );
    }
    let params = method.child_by_field_name("parameters");
    let body = method.child_by_field_name("body");
    let mut method_scope = scope.clone();
    method_scope.locals = param_names(file, params);
    if let Some(body) = body {
        locals(file, body, &mut method_scope.locals);
        super::scope::by_ref_captures(file, body, &mut method_scope.refs);
        method_scope.dynamic = super::scope::needs_dynamic(file, body);
    }
    if method_scope.dynamic {
        let names = super::scope::ordered_locals(file, params, body);
        let _ = writeln!(
            out,
            "            let __vars = php_rt::VarTable::new();\n            __vars.reserve(&[{}]);",
            names.iter().map(|n| format!("{n:?}")).collect::<Vec<_>>().join(", ")
        );
    }
    let coerced = method.child_by_field_name("return_type").and_then(|t| coercible_return_type(file.text(t)));
    let _ = writeln!(
        out,
        "            let __frame = php_rt::frames::enter(ctx.class, {name:?}, {:?}, {}, &ctx.this);",
        file.file_id,
        method.start_position().row + 1
    );
    out.push_str(&prologue_with(&method_scope, params, body, "            ", &BTreeSet::new()));
    let ref_param_names: Vec<String> = params
        .map(|p| p.named_children(&mut p.walk()).filter_map(|c| c.child_by_field_name("name")).map(|n| file.text(n).trim_start_matches('$').to_owned()).collect())
        .unwrap_or_default();
    let mut rooted = BTreeSet::new();
    for position in &by_ref {
        if let Some(param) = ref_param_names.get(*position)
            && method_scope.is_ref(param)
            && !method_scope.dynamic
        {
            let _ = writeln!(out, "            let __root_{0} = __ref_{0}.clone();", super::rust_ident(param));
            rooted.insert(param.clone());
        }
    }
    if body.is_some_and(super::scope::contains_yield) {
        let mut generator_scope = method_scope.nested_closure();
        generator_scope.locals = method_scope.locals.clone();
        generator_scope.refs = method_scope.refs.clone();
        let code = body.map(|b| stmt::block_inner(&generator_scope, b, "                ")).unwrap_or_default();
        let _ = writeln!(
            out,
            "            let __outcome: php_rt::Result<php_rt::Value> = Ok(php_rt::Generator::create(move |__gen| async move {{\n                let _ = &ctx;\n{code}                #[allow(unreachable_code)]\n                Ok(php_rt::Value::Null)\n            }}));"
        );
    } else {
        out.push_str("            let __outcome: php_rt::Result<php_rt::Value> = async {\n");
        if let Some(body) = body {
            out.push_str(&stmt::block_inner(&method_scope, body, "            "));
        }
        out.push_str("            #[allow(unreachable_code)]\n            Ok(php_rt::Value::Null)\n            }.await;\n");
    }
    if !by_ref.is_empty() {
        let names: Vec<String> = params
            .map(|p| p.named_children(&mut p.walk()).filter_map(|c| c.child_by_field_name("name")).map(|n| file.text(n).to_owned()).collect())
            .unwrap_or_default();
        for position in &by_ref {
            if let Some(param) = names.get(*position) {
                let plain = param.trim_start_matches('$');
                let value = if rooted.contains(plain) { format!("__root_{}.get()", super::rust_ident(plain)) } else { method_scope.read(param) };
                let _ = writeln!(out, "            if args.len() > {position} {{ args[{position}] = {value}; }}");
            }
        }
    }
    match coerced {
        Some(spec) => {
            let function = format!("{}::{name}", scope.class);
            let _ = writeln!(out, "            php_rt::coerce_return(__outcome, {spec:?}, {function:?})");
        }
        None => out.push_str("            __outcome\n"),
    }
    out.push_str("        })\n    }\n\n");
    (out, name)
}

fn coercible_return_type(text: &str) -> Option<String> {
    let spec = text.trim().trim_start_matches(':').trim().to_owned();
    let scalar = ["string", "int", "float", "bool", "array", "null", "false", "true"];
    let valid = !spec.is_empty()
        && spec.split('|').all(|part| scalar.contains(&part.trim_start_matches('?').to_ascii_lowercase().as_str()));
    valid.then_some(spec)
}

pub fn param_names(file: &File, params: Option<Node>) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    if let Some(params) = params {
        for param in params.named_children(&mut params.walk()) {
            if let Some(name) = param.child_by_field_name("name") {
                names.insert(file.text(name).trim_start_matches('$').to_owned());
            }
        }
    }
    names
}

pub fn prologue_with(
    scope: &Scope,
    params: Option<Node>,
    body: Option<Node>,
    indent: &str,
    skip: &BTreeSet<String>,
) -> String {
    let file = scope.file;
    let mut out = String::new();
    let mut declared = skip.clone();
    if let Some(params) = params {
        let mut cursor = params.walk();
        for (i, param) in params.named_children(&mut cursor).enumerate() {
            let Some(name) = param.child_by_field_name("name") else { continue };
            let pname = file.text(name).trim_start_matches('$').to_owned();
            let value = match param.kind() {
                "variadic_parameter" => format!("php_rt::named::variadic_args(&args, {i})"),
                _ => match param.child_by_field_name("default_value") {
                    Some(default) => format!(
                        "match args.get({i}) {{ Some(v) => v.clone(), None => {} }}",
                        super::expr::expr(scope, default)
                    ),
                    None => format!("php_rt::arg(&args, {i})"),
                },
            };
            let value = match param.child_by_field_name("type").map(|t| file.text(t).trim().to_owned()) {
                Some(spec)
                    if param.kind() != "variadic_parameter"
                        && param.child_by_field_name("reference_modifier").is_none()
                        && spec.split('|').any(|part| matches!(part.trim().trim_start_matches('?').to_ascii_lowercase().as_str(), "int" | "float" | "string" | "bool")) =>
                {
                    format!("php_rt::coerce::coerce_param({value}, {spec:?})")
                }
                _ => value,
            };
            let _ = writeln!(out, "{indent}{}", scope.declare(&pname, &value));
            if param.kind() == "property_promotion_parameter" {
                let key = if scope.private_props.contains(pname.trim_start_matches('$')) {
                    format!("&php_rt::class::prop_key(&{}, Self::CLASS, {:?})", scope.this_value(), pname.trim_start_matches('$'))
                } else {
                    format!("{pname:?}")
                };
                let _ = writeln!(out, "{indent}php_rt::class::put(&{}, {key}, {});", scope.this_value(), scope.read(&pname));
            }
            declared.insert(pname);
        }
    }
    let mut names = BTreeSet::new();
    if let Some(body) = body {
        locals(file, body, &mut names);
    }
    for name in names.difference(&declared) {
        let _ = writeln!(out, "{indent}{}", scope.declare(name, "php_rt::Value::Null"));
    }
    out
}


fn quoted(items: &[String]) -> String {
    items.iter().map(|i| format!("{i:?}")).collect::<Vec<_>>().join(", ")
}

fn used_traits(file: &File, members: &[Node]) -> Vec<String> {
    members
        .iter()
        .filter(|m| m.kind() == "use_declaration")
        .flat_map(|m| {
            m.named_children(&mut m.walk())
                .filter(|n| matches!(n.kind(), "name" | "qualified_name"))
                .map(|n| file.resolve(file.text(n)))
                .collect::<Vec<_>>()
        })
        .collect()
}

fn property_names(file: &File, members: &[Node], methods: &[Node]) -> Vec<String> {
    let mut names: Vec<String> = members
        .iter()
        .filter(|m| m.kind() == "property_declaration")
        .flat_map(|m| {
            m.named_children(&mut m.walk())
                .filter(|e| e.kind() == "property_element")
                .filter_map(|e| e.child_by_field_name("name"))
                .map(|n| file.text(n).trim_start_matches('$').to_owned())
                .collect::<Vec<_>>()
        })
        .collect();
    for method in methods {
        if method.child_by_field_name("name").is_some_and(|n| file.text(n).eq_ignore_ascii_case("__construct"))
            && let Some(params) = method.child_by_field_name("parameters")
        {
            for param in params.named_children(&mut params.walk()).filter(|p| p.kind() == "property_promotion_parameter") {
                if let Some(name) = param.child_by_field_name("name") {
                    names.push(file.text(name).trim_start_matches('$').to_owned());
                }
            }
        }
    }
    names
}

fn visibility_of(file: &File, node: Node) -> Option<&'static str> {
    let mut cursor = node.walk();
    let modifier = node.named_children(&mut cursor).find(|c| c.kind() == "visibility_modifier")?;
    match file.text(modifier).to_ascii_lowercase().as_str() {
        "private" => Some("Private"),
        "protected" => Some("Protected"),
        _ => None,
    }
}

fn property_visibility(file: &File, members: &[Node], methods: &[Node]) -> Vec<(String, &'static str)> {
    let mut out = Vec::new();
    for member in members.iter().filter(|m| m.kind() == "property_declaration") {
        let Some(visibility) = visibility_of(file, *member) else { continue };
        for element in member.named_children(&mut member.walk()).filter(|e| e.kind() == "property_element") {
            if let Some(name) = element.child_by_field_name("name") {
                out.push((file.text(name).trim_start_matches('$').to_owned(), visibility));
            }
        }
    }
    for method in methods {
        if method.child_by_field_name("name").is_some_and(|n| file.text(n).eq_ignore_ascii_case("__construct"))
            && let Some(params) = method.child_by_field_name("parameters")
        {
            for param in params.named_children(&mut params.walk()).filter(|p| p.kind() == "property_promotion_parameter") {
                if let (Some(name), Some(visibility)) = (param.child_by_field_name("name"), visibility_of(file, param)) {
                    out.push((file.text(name).trim_start_matches('$').to_owned(), visibility));
                }
            }
        }
    }
    out
}

fn constant_names(file: &File, members: &[Node]) -> Vec<String> {
    members
        .iter()
        .filter(|m| matches!(m.kind(), "const_declaration" | "enum_case"))
        .flat_map(|m| {
            if m.kind() == "enum_case" {
                return m.child_by_field_name("name").map(|n| file.text(n).to_owned()).into_iter().collect::<Vec<_>>();
            }
            m.named_children(&mut m.walk())
                .filter(|e| e.kind() == "const_element")
                .filter_map(|e| e.named_child(0))
                .map(|n| file.text(n).to_owned())
                .collect()
        })
        .collect()
}

const BUILTIN_TYPES: &[&str] = &[
    "int", "float", "string", "bool", "array", "callable", "iterable", "object", "mixed", "void", "null", "never",
    "false", "true", "static", "self", "parent",
];

pub fn resolve_type(scope: &Scope, text: &str) -> String {
    let mut out = String::new();
    let mut token = String::new();
    let flush = |token: &mut String, out: &mut String| {
        if token.is_empty() {
            return;
        }
        let lower = token.to_ascii_lowercase();
        if BUILTIN_TYPES.contains(&lower.as_str()) {
            out.push_str(&lower);
        } else {
            out.push_str(&scope.file.resolve(token));
        }
        token.clear();
    };
    for c in text.chars() {
        if c.is_alphanumeric() || c == '_' || c == '\\' {
            token.push(c);
        } else {
            flush(&mut token, &mut out);
            if !c.is_whitespace() {
                out.push(c);
            }
        }
    }
    flush(&mut token, &mut out);
    out
}

fn implicitly_nullable(type_name: String, default: Option<&str>) -> String {
    let null_default = default.is_some_and(|d| d.trim().eq_ignore_ascii_case("null"));
    let nullable = type_name.starts_with('?') || type_name == "mixed" || type_name.split('|').any(|p| p == "null");
    if !null_default || nullable {
        return type_name;
    }
    if type_name.contains('|') || type_name.contains('&') {
        let wrapped = if type_name.contains('&') && !type_name.contains('|') { format!("({type_name})") } else { type_name };
        format!("{wrapped}|null")
    } else {
        format!("?{type_name}")
    }
}

pub fn param_meta(scope: &Scope, formal: Option<Node>) -> (Vec<String>, String) {
    let file = scope.file;
    let mut params = Vec::new();
    let mut default_arms = String::new();
    let Some(formal) = formal else { return (params, default_arms) };
    for (index, param) in formal.named_children(&mut formal.walk()).filter(|p| p.child_by_field_name("name").is_some()).enumerate() {
        let pname = param.child_by_field_name("name").map(|n| file.text(n).trim_start_matches(['&', '$']).to_owned()).unwrap_or_default();
        let default = param.child_by_field_name("default_value");
        let type_name = param
            .child_by_field_name("type")
            .map(|t| format!("Some({:?})", implicitly_nullable(resolve_type(scope, file.text(t)), default.map(|d| file.text(d)))))
            .unwrap_or_else(|| "None".into());
        if let Some(default) = default {
            let _ = writeln!(default_arms, "                {index} => {},", super::expr::expr(scope, default));
        }
        let by_ref = param.child_by_field_name("reference_modifier").is_some()
            || param.child_by_field_name("name").is_some_and(|n| n.kind() == "by_ref");
        params.push(format!(
            "php_rt::class::ParamMeta {{ name: {pname:?}, type_name: {type_name}, by_ref: {by_ref}, variadic: {}, has_default: {}, promoted: {} }}",
            param.kind() == "variadic_parameter",
            default.is_some(),
            param.kind() == "property_promotion_parameter"
        ));
    }
    (params, default_arms)
}

fn reflection_code(scope: &Scope, ident: &str, class: Node, methods: &[Node], trait_members: &BTreeSet<usize>, member_attrs: &str) -> String {
    let file = scope.file;
    let mut arms = String::new();
    let mut defaults = String::new();
    for method in methods {
        let Some(name) = method.child_by_field_name("name").map(|n| file.text(n).to_owned()) else { continue };
        let (params, default_arms) = param_meta(scope, method.child_by_field_name("parameters"));
        let only_null = default_arms.lines().all(|arm| arm.trim_end().ends_with("=> php_rt::Value::Null,"));
        let function = if only_null { "php_rt::class::null_defaults".to_owned() } else { format!("Self::defaults_{}", rust_ident(&name.to_ascii_lowercase())) };
        if !only_null {
            let function = function.trim_start_matches("Self::");
            let _ = writeln!(
            defaults,
            "    fn {function}(index: usize) -> php_rt::BoxFuture<'static, php_rt::Result<php_rt::Value>> {{\n        Box::pin(async move {{\n            let ctx = php_rt::Ctx::for_static(Self::CLASS, Self::CLASS);\n            let _ = &ctx;\n            Ok(match index {{\n{default_arms}                _ => php_rt::Value::Null,\n            }})\n        }})\n    }}\n"
            );
        }
        let return_type = method
            .child_by_field_name("return_type")
            .map(|t| format!("Some({:?})", resolve_type(scope, file.text(t))))
            .unwrap_or_else(|| "None".into());
        let is_abstract = method.child_by_field_name("body").is_none();
        let flags = modifier_bits(file, *method, trait_members.contains(&method.id())) | if is_abstract { 64 } else { 0 };
        let _ = writeln!(
            arms,
            "            {:?} => Some(php_rt::class::MethodMeta {{ name: {name:?}, params: &[{}], return_type: {return_type}, defaults: Some({function}), is_abstract: {is_abstract}, flags: {flags} }}),",
            name.to_ascii_lowercase(),
            params.join(", "),
        );
    }
    let attributes = attribute_items(scope, class);
    let attributes_body = if attributes.trim().is_empty() {
        "php_rt::class::no_attributes()".to_owned()
    } else {
        format!(
            "Box::pin(async move {{\n            let ctx = php_rt::Ctx::for_static({ident}::CLASS, {ident}::CLASS);\n            let _ = &ctx;\n            Ok(php_rt::Value::array([{attributes}]))\n        }})"
        )
    };
    let member_fn = if member_attrs.is_empty() {
        String::new()
    } else {
        format!(
            "    fn member_attributes_fn(key: String) -> php_rt::BoxFuture<'static, php_rt::Result<php_rt::Value>> {{\n        Box::pin(async move {{\n            let ctx = php_rt::Ctx::for_static(Self::CLASS, Self::CLASS);\n            let _ = &ctx;\n            Ok(match key.as_str() {{\n{member_attrs}                _ => php_rt::Value::from(php_rt::Array::new()),\n            }})\n        }})\n    }}\n\n"
        )
    };
    format!(
        "impl {ident} {{\n    pub fn meta(name: &str) -> Option<php_rt::class::MethodMeta> {{\n        match name {{\n{arms}            _ => None,\n        }}\n    }}\n\n{defaults}{member_fn}    fn attributes_fn() -> php_rt::BoxFuture<'static, php_rt::Result<php_rt::Value>> {{\n        {attributes_body}\n    }}\n}}\n\n"
    )
}

pub fn attribute_items(scope: &Scope, node: Node) -> String {
    let file = scope.file;
    let Some(list) = node.child_by_field_name("attributes") else { return String::new() };
    let mut items = Vec::new();
    let mut stack = vec![list];
    while let Some(node) = stack.pop() {
        if node.kind() == "attribute" {
            let name = node
                .named_children(&mut node.walk())
                .find(|c| matches!(c.kind(), "name" | "qualified_name"))
                .map(|n| file.resolve(file.text(n)))
                .unwrap_or_default();
            let mut args = Vec::new();
            if let Some(arguments) = node.named_children(&mut node.walk()).find(|c| c.kind() == "arguments") {
                for argument in arguments.named_children(&mut arguments.walk()).filter(|a| a.kind() == "argument") {
                    let key = argument.child_by_field_name("name").map(|n| format!("Some(php_rt::Value::from({:?}))", file.text(n)));
                    let value = argument
                        .named_children(&mut argument.walk())
                        .filter(|c| Some(*c) != argument.child_by_field_name("name"))
                        .last()
                        .map(|v| super::expr::expr(scope, v))
                        .unwrap_or_else(|| "php_rt::Value::Null".into());
                    args.push(format!("({}, {value})", key.unwrap_or_else(|| "None".into())));
                }
            }
            items.push(format!(
                "(None, php_rt::Value::array([(None, php_rt::Value::from({name:?})), (None, php_rt::Value::array([{}]))]))",
                args.join(", ")
            ));
            continue;
        }
        stack.extend(node.named_children(&mut node.walk()));
    }
    items.reverse();
    items.join(", ")
}
