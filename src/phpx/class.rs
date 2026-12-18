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
    let members: Vec<Node> = body
        .map(|b| b.named_children(&mut b.walk()).collect())
        .unwrap_or_default();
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
    scope.ref_params = std::rc::Rc::new(ref_params);
    let host = &file.host;
    let ident = rust_ident(&name);
    let mut out = String::new();
    let _ = writeln!(
        out,
        "pub struct {ident} {{\n    me: std::sync::Weak<Self>,\n    props: std::sync::RwLock<php_rt::Array>,\n}}\n"
    );
    let _ = writeln!(out, "impl {ident} {{");
    let _ = writeln!(out, "    pub const CLASS: &'static str = {fqcn:?};");
    let _ = writeln!(out, "    pub const PARENT: Option<&'static str> = {:?};", parent.as_deref());
    let construct = if method_names.contains("__construct") {
        "        object.m___construct(args).await?;".to_owned()
    } else if parent.is_some() {
        format!("        {host}::parent_call(&object.this(), Self::PARENT.unwrap_or_default(), \"__construct\", args).await?;")
    } else {
        "        let _ = args;".to_owned()
    };
    let _ = writeln!(
        out,
        "\n    pub async fn create(args: Vec<php_rt::Value>) -> php_rt::Result<php_rt::Value> {{\n        let object = std::sync::Arc::new_cyclic(|me| Self {{ me: me.clone(), props: Default::default() }});\n        object.init_props().await?;\n{construct}\n        Ok(object.this())\n    }}\n"
    );
    let _ = writeln!(
        out,
        "    fn arc(&self) -> std::sync::Arc<Self> {{\n        self.me.upgrade().expect(\"object alive\")\n    }}\n\n    pub fn this(&self) -> php_rt::Value {{\n        php_rt::Value::Object(php_rt::ObjectRef(self.arc()))\n    }}\n"
    );
    out.push_str(&props_init(&scope, &members));
    out.push_str(&statics(&scope, &members));
    let _ = writeln!(
        out,
        "    pub async fn bare() -> php_rt::Result<std::sync::Arc<Self>> {{\n        let object = std::sync::Arc::new_cyclic(|me| Self {{ me: me.clone(), props: Default::default() }});\n        object.init_props().await?;\n        Ok(object)\n    }}\n\n    pub fn entry() -> {host}::ClassEntry {{\n        let mut entry = {host}::ClassEntry::new(Self::CLASS, Self::PARENT, |args| Box::pin(Self::create(args)));\n        entry.statics = |name| Box::pin(Self::static_default(name));\n        entry.constant = |name| Box::pin(Self::constant_opt(name));\n        entry.static_call = |method, args| Box::pin(async move {{\n            let object = Self::bare().await?;\n            php_rt::Object::call(&*object, &method, args).await\n        }});\n        entry\n    }}\n"
    );
    let cases: Vec<(String, Option<String>)> = members
        .iter()
        .filter(|m| m.kind() == "enum_case")
        .filter_map(|m| {
            let name = file.text(m.child_by_field_name("name")?).to_owned();
            let value = m.child_by_field_name("value").map(|v| super::expr::expr(&scope, v));
            Some((name, value))
        })
        .collect();
    let is_enum = node.kind() == "enum_declaration";
    let case_arms: String = cases
        .iter()
        .map(|(name, _)| format!("            {name:?} => Self::case({name:?}).await?,\n"))
        .collect();
    out.push_str(&constants(&scope, &members, &case_arms));
    if is_enum {
        out.push_str(&enum_code(&cases, host));
    }
    let mut method_list = Vec::new();
    for method in &methods {
        let (code, name) = method_code(&scope, *method);
        out.push_str(&code);
        method_list.push(name);
    }
    out.push_str("}\n\n");
    let mut interfaces: Vec<String> = node
        .named_children(&mut node.walk())
        .filter(|c| c.kind() == "class_interface_clause")
        .flat_map(|c| c.named_children(&mut c.walk()).map(|n| file.resolve(file.text(n))).collect::<Vec<_>>())
        .collect();
    if is_enum {
        interfaces.push("UnitEnum".into());
        if cases.iter().any(|(_, v)| v.is_some()) {
            interfaces.push("BackedEnum".into());
        }
    }
    out.push_str(&object_impl(&scope, &ident, &method_list, is_enum, &interfaces));
    ClassOut { name, fqcn, parent, meta, methods: method_list, rust: out }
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
        "    pub async fn static_default(name: String) -> php_rt::Result<Option<php_rt::Value>> {{\n        Ok(match name.as_str() {{\n{arms}            _ => None,\n        }})\n    }}\n\n"
    )
}

fn props_init(scope: &Scope, members: &[Node]) -> String {
    let file = scope.file;
    let mut body = String::new();
    for member in members.iter().filter(|m| m.kind() == "property_declaration" && !is_static(m)) {
        let mut cursor = member.walk();
        for element in member.named_children(&mut cursor).filter(|e| e.kind() == "property_element") {
            let Some(name) = element.child_by_field_name("name") else { continue };
            let name = file.text(name).trim_start_matches('$').to_owned();
            let value = element
                .child_by_field_name("default_value")
                .map(|d| super::expr::expr(scope, d))
                .unwrap_or_else(|| "php_rt::Value::Null".into());
            let _ = writeln!(
                body,
                "        let value = {value};\n        self.props.write().expect(\"props\").insert_key(php_rt::Key::from_str({name:?}), value);"
            );
        }
    }
    format!("    async fn init_props(&self) -> php_rt::Result<()> {{\n{body}        Ok(())\n    }}\n\n")
}

fn enum_code(cases: &[(String, Option<String>)], host: &str) -> String {
    let values: String = cases
        .iter()
        .map(|(name, value)| format!("            {name:?} => {},\n", value.clone().unwrap_or_else(|| "php_rt::Value::Null".into())))
        .collect();
    let names: String = cases.iter().map(|(name, _)| format!("{name:?}, ")).collect();
    format!(
        "    pub const CASES: &'static [&'static str] = &[{names}];\n\n    pub async fn case(name: &str) -> php_rt::Result<php_rt::Value> {{\n        let value = match name {{\n{values}            _ => return Ok(php_rt::Value::Null),\n        }};\n        let key = format!(\"enum:{{}}::{{name}}\", Self::CLASS);\n        let owned = name.to_owned();\n        let cell = {host}::static_var(&key, || async move {{\n            let object = Self::bare().await?;\n            php_rt::Object::set(&*object, \"name\", php_rt::Value::from(owned))?;\n            php_rt::Object::set(&*object, \"value\", value)?;\n            php_rt::Object::set(&*object, \"__enum_case\", php_rt::Value::Bool(true))?;\n            Ok(object.this())\n        }}).await?;\n        let case = cell.lock().expect(\"enum\").clone();\n        Ok(case)\n    }}\n\n    pub async fn enum_cases() -> php_rt::Result<php_rt::Value> {{\n        let mut out = Vec::new();\n        for name in Self::CASES {{\n            out.push(Self::case(name).await?);\n        }}\n        Ok(php_rt::Value::from(out))\n    }}\n\n    pub async fn enum_from(args: Vec<php_rt::Value>, lenient: bool) -> php_rt::Result<php_rt::Value> {{\n        let wanted = php_rt::arg(&args, 0);\n        for name in Self::CASES {{\n            let case = Self::case(name).await?;\n            if case.prop(\"value\").to_php_string() == wanted.to_php_string() {{\n                return Ok(case);\n            }}\n        }}\n        if lenient {{\n            return Ok(php_rt::Value::Null);\n        }}\n        let shown = match &wanted {{\n            php_rt::Value::Str(s) => format!(\"\\\"{{s}}\\\"\"),\n            other => other.to_php_string(),\n        }};\n        Err(php_rt::Error::of(\"ValueError\", format!(\"{{shown}} is not a valid backing value for enum {{}}\", Self::CLASS)))\n    }}\n\n"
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
        "    pub async fn constant_opt(name: String) -> php_rt::Result<Option<php_rt::Value>> {{\n        Ok(Some(match name.as_str() {{\n{arms}            _ => return Ok(None),\n        }}))\n    }}\n\n    pub async fn constant(name: &str) -> php_rt::Result<php_rt::Value> {{\n        Ok(Self::constant_opt(name.to_owned()).await?.unwrap_or_default())\n    }}\n\n"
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
            "    pub fn {}<'a>(&'a self, args: Vec<php_rt::Value>) -> php_rt::BoxFuture<'a, php_rt::Result<php_rt::Value>> {{\n        Box::pin(async move {{",
            method_fn(&name)
        );
    } else {
        let _ = writeln!(
            out,
            "    pub fn {0}<'a>(&'a self, args: Vec<php_rt::Value>) -> php_rt::BoxFuture<'a, php_rt::Result<php_rt::Value>> {{\n        Box::pin(async move {{\n            let mut args = args;\n            self.{0}_ref(&mut args).await\n        }})\n    }}\n\n    pub fn {0}_ref<'a>(&'a self, args: &'a mut Vec<php_rt::Value>) -> php_rt::BoxFuture<'a, php_rt::Result<php_rt::Value>> {{\n        Box::pin(async move {{",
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
    }
    let coerced = method.child_by_field_name("return_type").and_then(|t| coercible_return_type(file.text(t)));
    out.push_str(&prologue_with(&method_scope, params, body, "            ", &BTreeSet::new()));
    if body.is_some_and(super::scope::contains_yield) {
        let mut generator_scope = method_scope.nested_closure();
        generator_scope.locals = method_scope.locals.clone();
        generator_scope.refs = method_scope.refs.clone();
        let code = body.map(|b| stmt::block_inner(&generator_scope, b, "                ")).unwrap_or_default();
        let _ = writeln!(
            out,
            "            let this = self.arc();\n            let __outcome: php_rt::Result<php_rt::Value> = Ok(php_rt::Generator::create(move |__gen| async move {{\n                let _ = &this;\n{code}                #[allow(unreachable_code)]\n                Ok(php_rt::Value::Null)\n            }}));"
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
                let _ = writeln!(
                    out,
                    "            if args.len() > {position} {{ args[{position}] = {}; }}",
                    method_scope.read(param)
                );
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
                "variadic_parameter" => format!("php_rt::Value::from(args.get({i}..).map(|a| a.to_vec()).unwrap_or_default())"),
                _ => match param.child_by_field_name("default_value") {
                    Some(default) => format!(
                        "match args.get({i}) {{ Some(v) => v.clone(), None => {} }}",
                        super::expr::expr(scope, default)
                    ),
                    None => format!("php_rt::arg(&args, {i})"),
                },
            };
            let _ = writeln!(out, "{indent}{}", scope.declare(&pname, &value));
            if param.kind() == "property_promotion_parameter" {
                let _ = writeln!(
                    out,
                    "{indent}{}.set_prop({pname:?}, {})?;",
                    scope.this_value(),
                    scope.read(&pname)
                );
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

fn object_impl(scope: &Scope, ident: &str, methods: &[String], is_enum: bool, interfaces: &[String]) -> String {
    let host = &scope.file.host;
    let mut arms = String::new();
    if is_enum {
        arms.push_str("                \"cases\" => Self::enum_cases().await,\n                \"from\" => Self::enum_from(args, false).await,\n                \"tryfrom\" => Self::enum_from(args, true).await,\n");
    }
    for m in methods {
        let _ = writeln!(
            arms,
            "                {:?} => self.{}(args).await,",
            m.to_ascii_lowercase(),
            method_fn(m)
        );
    }
    let fallback = if scope.parent.is_some() {
        format!("{host}::parent_call(&self.this(), Self::PARENT.unwrap_or_default(), method, args).await")
    } else {
        format!("Err(php_rt::Error::of(\"BadMethodCallException\", format!(\"Call to undefined method {{}}::{{method}}()\", Self::CLASS)))")
    };
    let interfaces = interfaces.iter().map(|i| format!("{i:?}")).collect::<Vec<_>>().join(", ");
    format!(
        "impl php_rt::Object for {ident} {{\n    fn class(&self) -> &str {{\n        Self::CLASS\n    }}\n\n    fn get(&self, name: &str) -> php_rt::Value {{\n        self.props.read().expect(\"props\").get_key(&php_rt::Key::from_str(name)).cloned().unwrap_or_default()\n    }}\n\n    fn set(&self, name: &str, value: php_rt::Value) -> php_rt::Result<()> {{\n        self.props.write().expect(\"props\").insert_key(php_rt::Key::from_str(name), value);\n        Ok(())\n    }}\n\n    fn call<'a>(&'a self, method: &'a str, args: Vec<php_rt::Value>) -> php_rt::BoxFuture<'a, php_rt::Result<php_rt::Value>> {{\n        Box::pin(async move {{\n            match method.to_ascii_lowercase().as_str() {{\n{arms}                _ => {fallback},\n            }}\n        }})\n    }}\n\n    fn to_array(&self) -> Option<php_rt::Value> {{\n        Some(php_rt::Value::from(self.props.read().expect(\"props\").clone()))\n    }}\n\n    fn instance_of(&self, class: &str) -> bool {{\n        php_rt::object::same_class(Self::CLASS, class) || [{interfaces}].iter().any(|i: &&str| php_rt::object::same_class(i, class))\n    }}\n\n    fn clone_object(&self) -> Option<php_rt::Value> {{\n        let props = self.props.read().expect(\"props\").clone();\n        let copy = std::sync::Arc::new_cyclic(|me| Self {{ me: me.clone(), props: std::sync::RwLock::new(props) }});\n        Some(copy.this())\n    }}\n}}\n"
    )
}
