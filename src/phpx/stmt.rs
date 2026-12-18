use std::fmt::Write as _;

use tree_sitter::Node;

use super::expr::{assign_to, expr};
use super::scope::Scope;

pub fn block_inner(scope: &Scope, node: Node, indent: &str) -> String {
    if node.kind() == "colon_block" {
        let mut children: Vec<Node> = node.named_children(&mut node.walk()).collect();
        let mut anchor = node;
        if anchor.next_named_sibling().is_none_or(|n| n.kind() != "text_interpolation")
            && let Some(parent) = anchor.parent().filter(|p| matches!(p.kind(), "else_if_clause" | "else_clause"))
        {
            anchor = parent;
        }
        let mut next = anchor.next_named_sibling();
        while let Some(sibling) = next.filter(|n| n.kind() == "text_interpolation") {
            children.push(sibling);
            next = sibling.next_named_sibling();
        }
        statements(scope, &children, indent)
    } else if node.kind() == "compound_statement" {
        let children: Vec<Node> = node.named_children(&mut node.walk()).collect();
        statements(scope, &children, indent)
    } else {
        statement(scope, node, indent)
    }
}

fn label_name(scope: &Scope, node: Node) -> Option<String> {
    super::expr::inner(node).map(|n| scope.file.text(n).to_owned())
}

fn has_goto(scope: &Scope, node: Node, name: &str) -> bool {
    if node.kind() == "goto_statement" {
        return label_name(scope, node).as_deref() == Some(name);
    }
    let mut cursor = node.walk();
    node.named_children(&mut cursor).any(|child| {
        !matches!(child.kind(), "anonymous_function" | "arrow_function" | "function_definition" | "class_declaration")
            && has_goto(scope, child, name)
    })
}

fn statements(scope: &Scope, children: &[Node], indent: &str) -> String {
    let mut out = String::new();
    let mut index = 0;
    while index < children.len() {
        let child = children[index];
        if child.kind() == "named_label_statement"
            && let Some(name) = label_name(scope, child)
            && children[index + 1..].iter().any(|c| has_goto(scope, *c, &name))
        {
            let inner = scope.in_goto(&name, true);
            let label = &inner.breakables.last().expect("goto label").label;
            let body = statements(&inner, &children[index + 1..], &deeper(indent));
            let _ = writeln!(out, "{indent}'{label}: loop {{
{body}{indent}    #[allow(unreachable_code)]
{indent}    break '{label};
{indent}}}");
            return out;
        }
        if child.kind() == "if_statement"
            && let Some(name) = branch_labels(scope, child).into_iter().find(|name| has_goto(scope, child, name))
            && scope.goto_target(&name).is_none()
        {
            let inner = scope.in_goto_flag(&name);
            let label = &inner.breakables.last().expect("goto label").label;
            let flag = format!("__jump_{}", super::rust_ident(&name));
            let body = statement(&inner, child, &deeper(indent));
            let _ = writeln!(
                out,
                "{indent}let mut {flag} = false;\n{indent}'{label}: loop {{\n{body}{indent}    #[allow(unreachable_code)]\n{indent}    break '{label};\n{indent}}}"
            );
            index += 1;
            continue;
        }
        let forward = children[index + 1..].iter().position(|later| {
            later.kind() == "named_label_statement"
                && label_name(scope, *later).is_some_and(|name| has_goto(scope, child, &name))
        });
        if let Some(offset) = forward
            && let Some(name) = label_name(scope, children[index + 1 + offset])
        {
            let end = index + 1 + offset;
            let inner = scope.in_goto(&name, false);
            let label = &inner.breakables.last().expect("goto label").label;
            let body = statements(&inner, &children[index..end], &deeper(indent));
            let _ = writeln!(out, "{indent}'{label}: {{
{body}{indent}}}");
            index = end;
            continue;
        }
        out.push_str(&statement(scope, child, indent));
        index += 1;
    }
    out
}

fn leading_label(scope: &Scope, body: Option<Node>) -> Option<String> {
    let body = body?;
    let mut cursor = body.walk();
    let first = body.named_children(&mut cursor).find(|c| c.kind() != "comment")?;
    (first.kind() == "named_label_statement").then(|| label_name(scope, first)).flatten()
}

fn branches(node: Node) -> Vec<(Option<Node>, Option<Node>)> {
    let mut out = vec![(node.child_by_field_name("condition"), node.child_by_field_name("body"))];
    let mut cursor = node.walk();
    for alt in node.children_by_field_name("alternative", &mut cursor) {
        out.push((alt.child_by_field_name("condition"), alt.child_by_field_name("body")));
    }
    out
}

fn branch_labels(scope: &Scope, node: Node) -> Vec<String> {
    branches(node).into_iter().filter_map(|(_, body)| leading_label(scope, body)).collect()
}

fn goto(scope: &Scope, node: Node, indent: &str) -> String {
    let Some(name) = label_name(scope, node) else {
        return format!("{indent}{};\n", scope.file.unsupported(node, "goto"));
    };
    match scope.goto_target(&name) {
        Some((index, true, backward)) => format!("{indent}return Ok(php_rt::Flow::Jump({}));\n", index * 2 + usize::from(backward)),
        Some((index, false, _)) => format!("{indent}{};\n", scope.breakables[index].continue_to),
        None => format!("{indent}{};\n", scope.file.unsupported(node, "goto into a block")),
    }
}

fn deeper(indent: &str) -> String {
    format!("{indent}    ")
}

pub fn statement(scope: &Scope, node: Node, indent: &str) -> String {
    let file = scope.file;
    match node.kind() {
        "comment" | "empty_statement" | "php_tag" | "php_end_tag" | "named_label_statement" => String::new(),
        "goto_statement" => goto(scope, node, indent),
        "compound_statement" => format!("{indent}{{\n{}{indent}}}\n", block_inner(scope, node, &deeper(indent))),
        "expression_statement" => {
            let Some(inner) = super::expr::inner(node) else { return String::new() };
            let short_echo = node.prev_named_sibling().is_some_and(|prev| {
                let tag = if prev.kind() == "text_interpolation" { prev.named_children(&mut prev.walk()).last() } else { Some(prev) };
                tag.is_some_and(|t| t.kind() == "php_tag" && file.text(t).trim() == "<?=")
            });
            if short_echo {
                return format!("{indent}{}::echo(&{}.try_to_string()?);\n", file.host, expr(scope, inner));
            }
            expression_statement(scope, inner, indent)
        }
        "return_statement" => {
            let value = super::expr::inner(node)
                .map(|e| expr(scope, e))
                .unwrap_or_else(|| "php_rt::Value::Null".into());
            format!("{indent}{};\n", scope.ret(&value))
        }
        "echo_statement" => {
            let mut out = String::new();
            for child in node.named_children(&mut node.walk()) {
                let _ = writeln!(out, "{indent}{}::echo(&{}.try_to_string()?);", file.host, expr(scope, child));
            }
            out
        }
        "if_statement" => if_statement(scope, node, indent),
        "foreach_statement" => foreach_statement(scope, node, indent),
        "while_statement" => while_statement(scope, node, indent),
        "do_statement" => do_statement(scope, node, indent),
        "text_interpolation" | "text" => {
            let text: String = if node.kind() == "text" {
                file.text(node).to_owned()
            } else {
                let children: Vec<Node> = node.children(&mut node.walk()).collect();
                let end_tag = children.iter().find(|c| c.kind() == "php_end_tag");
                let start = end_tag.map_or(node.start_byte(), |t| t.end_byte());
                let end = children.iter().find(|c| c.kind() == "php_tag").map_or(node.end_byte(), |t| t.start_byte());
                let raw = String::from_utf8_lossy(file.src.get(start..end.max(start)).unwrap_or_default()).into_owned();
                if end_tag.is_some() {
                    raw.strip_prefix("\r\n").or_else(|| raw.strip_prefix('\n')).map(str::to_owned).unwrap_or(raw)
                } else {
                    raw
                }
            };
            if text.is_empty() { String::new() } else { format!("{indent}{}::echo({text:?});\n", file.host) }
        }
        "class_declaration" | "interface_declaration" | "trait_declaration" | "enum_declaration" => {
            if matches!(node.kind(), "class_declaration" | "enum_declaration" | "interface_declaration") {
                let mut class = super::class::translate(file, node);
                let variant = format!("variant_{}", file.anonymous.borrow().len());
                class.rust = format!("pub mod {variant} {{\nuse super::*;\n{}}}\n", class.rust);
                class.rust_name = format!("{variant}::{}", class.rust_name);
                let register = format!("{indent}{}::register();\n", class.rust_name);
                file.anonymous.borrow_mut().push(class);
                return register;
            }
            String::new()
        }
        "global_declaration" => {
            let mut out = String::new();
            for variable in node.named_children(&mut node.walk()).filter(|c| c.kind() == "variable_name") {
                let name = file.text(variable).trim_start_matches('$').to_owned();
                if php_rt::sapi::SUPERGLOBALS.contains(&name.as_str()) {
                    continue;
                }
                let location = format!("php_rt::sapi::global(\"GLOBALS\").child(php_rt::Value::from({name:?}))");
                let _ = writeln!(out, "{indent}{}", scope.rebind(&name, &location));
            }
            out
        }
        "for_statement" => for_statement(scope, node, indent),
        "switch_statement" => switch_statement(scope, node, indent),
        "try_statement" => try_statement(scope, node, indent),
        "break_statement" | "continue_statement" => jump(scope, node, indent),
        "unset_statement" => unset(scope, node, indent),
        "function_definition" => {
            let (qualified, ident) = file.function(node, false);
            let refs = file.ref_functions.borrow().iter().find(|(_, i, _)| *i == format!("{ident}_refs")).cloned();
            let mut out = format!("{indent}{}::define_function({qualified:?}, {ident});\n", file.host);
            out.push_str(&format!("{indent}{ident}_meta();\n"));
            if let Some((_, refs_ident, mask)) = refs {
                out.push_str(&format!("{indent}{}::define_function_refs({qualified:?}, {refs_ident}, &[{mask}]);\n", file.host));
            }
            out
        }
        "function_static_declaration" => {
            let mut out = String::new();
            for declaration in node.named_children(&mut node.walk()) {
                let Some(name) = declaration.child_by_field_name("name") else { continue };
                let name = file.text(name).trim_start_matches('$').to_owned();
                let init = declaration
                    .child_by_field_name("value")
                    .map(|v| expr(scope, v))
                    .unwrap_or_else(|| "php_rt::Value::Null".into());
                let site = format!("{}:{}:{name}", scope.class, declaration.start_position().row + 1);
                let location = format!("php_rt::Location::cell({}::static_var({site:?}, || async {{ Ok({init}) }}).await?)", file.host);
                let _ = writeln!(out, "{indent}{}", scope.rebind(&name, &location));
            }
            out
        }
        "const_declaration" => {
            let mut out = String::new();
            let namespace = file.namespace.borrow().clone();
            for element in node.named_children(&mut node.walk()).filter(|e| e.kind() == "const_element") {
                let parts: Vec<Node> = element.named_children(&mut element.walk()).collect();
                let (Some(name), Some(value)) = (parts.first(), parts.last()) else { continue };
                let name = file.text(*name);
                let qualified = if namespace.is_empty() { name.to_owned() } else { format!("{namespace}\\{name}") };
                let _ = writeln!(
                    out,
                    "{indent}php_rt::builtins::runtime::define(&[php_rt::Value::from({qualified:?}), {}])?;",
                    super::expr::expr(scope, *value)
                );
            }
            out
        }
        "exit_statement" => {
            let code = super::expr::inner(node).map(|e| expr(scope, e)).unwrap_or_else(|| "php_rt::Value::Int(0)".into());
            format!("{indent}return Err(php_rt::Error::of(\"LararustExit\", {code}.to_php_string()));\n")
        }
        other => format!("{indent}{};\n", file.unsupported(node, &format!("statement {other}"))),
    }
}

fn expression_statement(scope: &Scope, node: Node, indent: &str) -> String {
    match node.kind() {
        "assignment_expression" => {
            let (Some(left), Some(right)) = (node.child_by_field_name("left"), node.child_by_field_name("right")) else {
                return String::new();
            };
            let value = expr(scope, right);
            format!("{indent}{}\n", assign_to(scope, left, &value))
        }
        _ => format!("{indent}let _ = {};\n", expr(scope, node)),
    }
}

fn if_statement(scope: &Scope, node: Node, indent: &str) -> String {
    let inner = deeper(indent);
    let jump = branches(node).into_iter().enumerate().find_map(|(index, (_, body))| {
        let name = leading_label(scope, body)?;
        Some((index, scope.jump_flag(&name)?))
    });
    if let Some((target, flag)) = jump {
        let mut out = String::new();
        for (index, (condition, body)) in branches(node).into_iter().enumerate() {
            let test = condition.map(|c| super::expr::truth(&expr(scope, c)));
            let guard = match (index.cmp(&target), test) {
                (std::cmp::Ordering::Less, Some(test)) => format!("!{flag} && {test}"),
                (std::cmp::Ordering::Equal, Some(test)) => format!("{flag} || {test}"),
                (std::cmp::Ordering::Equal, None) => "true".to_owned(),
                (_, Some(test)) => test,
                (_, None) => "true".to_owned(),
            };
            let reset = if index == target { format!("{inner}{flag} = false;\n") } else { String::new() };
            let code = body.map(|b| block_inner(scope, b, &inner)).unwrap_or_default();
            let keyword = if index == 0 { format!("{indent}if") } else { " else if".to_owned() };
            let _ = write!(out, "{keyword} {guard} {{\n{reset}{code}{indent}}}");
        }
        out.push('\n');
        return out;
    }
    let condition = node
        .child_by_field_name("condition")
        .map(|c| expr(scope, c))
        .unwrap_or_else(|| "php_rt::Value::Bool(false)".into());
    let body = node.child_by_field_name("body").map(|b| block_inner(scope, b, &inner)).unwrap_or_default();
    let mut out = format!("{indent}if {} {{\n{body}{indent}}}", super::expr::truth(&condition));
    let mut cursor = node.walk();
    for alt in node.children_by_field_name("alternative", &mut cursor) {
        match alt.kind() {
            "else_if_clause" => {
                let condition = alt
                    .child_by_field_name("condition")
                    .map(|c| expr(scope, c))
                    .unwrap_or_else(|| "php_rt::Value::Bool(false)".into());
                let body = alt.child_by_field_name("body").map(|b| block_inner(scope, b, &inner)).unwrap_or_default();
                let _ = write!(out, " else if {} {{\n{body}{indent}}}", super::expr::truth(&condition));
            }
            "else_clause" => {
                let body = alt.child_by_field_name("body").map(|b| block_inner(scope, b, &inner)).unwrap_or_default();
                let _ = write!(out, " else {{\n{body}{indent}}}");
            }
            _ => {}
        }
    }
    out.push('\n');
    out
}

fn foreach_statement(scope: &Scope, node: Node, indent: &str) -> String {
    let file = scope.file;
    let parts: Vec<Node> = node
        .named_children(&mut node.walk())
        .filter(|c| c.kind() != "comment")
        .collect();
    let body = node.child_by_field_name("body");
    let iterable = parts.first().copied();
    let binding = parts.get(1).copied().filter(|b| Some(*b) != body);
    let (Some(iterable), Some(binding)) = (iterable, binding) else {
        return format!("{indent}{};\n", file.unsupported(node, "foreach shape"));
    };
    let ref_target = match binding.kind() {
        "by_ref" => Some((None, binding)),
        "pair" => {
            let kv: Vec<Node> = binding.named_children(&mut binding.walk()).collect();
            match (kv.first(), kv.last()) {
                (Some(k), Some(v)) if v.kind() == "by_ref" => Some((Some(*k), *v)),
                _ => None,
            }
        }
        _ => None,
    };
    if let Some((key_node, value_node)) = ref_target {
        return foreach_by_ref(scope, iterable, key_node, value_node, body, indent);
    }
    let label = scope.tmp("loop");
    let key_tmp = scope.tmp("k");
    let value_tmp = scope.tmp("v");
    let mut assigns = String::new();
    let inner = deeper(indent);
    match binding.kind() {
        "pair" => {
            let kv: Vec<Node> = binding.named_children(&mut binding.walk()).collect();
            if let (Some(k), Some(v)) = (kv.first(), kv.last()) {
                if v.kind() == "by_ref" {
                    return format!("{indent}{};\n", file.unsupported(node, "foreach by reference"));
                }
                let _ = writeln!(assigns, "{inner}{}", assign_to(scope, *v, &value_tmp));
                let _ = writeln!(assigns, "{inner}{}", assign_to(scope, *k, &key_tmp));
            }
        }
        "by_ref" => return format!("{indent}{};\n", file.unsupported(node, "foreach by reference")),
        _ => {
            let _ = writeln!(assigns, "{inner}{}", assign_to(scope, binding, &value_tmp));
        }
    }
    let inner_scope = scope.in_breakable(&label, &format!("continue '{label}"));
    let body = body.map(|b| block_inner(&inner_scope, b, &inner)).unwrap_or_default();
    format!(
        "{indent}let mut {label}_iter = php_rt::Iter::new({});\n{indent}'{label}: while let Some(({key_tmp}, {value_tmp})) = {label}_iter.next().await? {{\n{inner}let _ = (&{key_tmp}, &{value_tmp});\n{assigns}{body}{indent}}}\n",
        expr(scope, iterable)
    )
}

fn while_statement(scope: &Scope, node: Node, indent: &str) -> String {
    let label = scope.tmp("loop");
    let condition = node
        .child_by_field_name("condition")
        .map(|c| expr(scope, c))
        .unwrap_or_else(|| "php_rt::Value::Bool(false)".into());
    let inner_scope = scope.in_breakable(&label, &format!("continue '{label}"));
    let body = node
        .child_by_field_name("body")
        .map(|b| block_inner(&inner_scope, b, &deeper(indent)))
        .unwrap_or_default();
    format!("{indent}'{label}: while {} {{\n{body}{indent}}}\n", super::expr::truth(&condition))
}

fn do_statement(scope: &Scope, node: Node, indent: &str) -> String {
    let label = scope.tmp("loop");
    let body_label = scope.tmp("body");
    let inner = deeper(indent);
    let condition = node
        .child_by_field_name("condition")
        .map(|c| expr(scope, c))
        .unwrap_or_else(|| "php_rt::Value::Bool(false)".into());
    let body_scope = scope.in_breakable(&label, &format!("break '{body_label}"));
    let body = node
        .child_by_field_name("body")
        .map(|b| block_inner(&body_scope, b, &deeper(&inner)))
        .unwrap_or_default();
    format!("{indent}'{label}: loop {{\n{inner}'{body_label}: {{\n{body}{inner}}}\n{inner}if !{} {{ break '{label}; }}\n{indent}}}\n", super::expr::truth(&condition))
}

fn for_statement(scope: &Scope, node: Node, indent: &str) -> String {
    let label = scope.tmp("loop");
    let next = scope.tmp("next");
    let inner = deeper(indent);
    let sequence = |field: &str| -> Vec<Node> {
        node.child_by_field_name(field)
            .map(|n| {
                if n.kind() == "sequence_expression" {
                    n.named_children(&mut n.walk()).collect()
                } else {
                    vec![n]
                }
            })
            .unwrap_or_default()
    };
    let init: String = sequence("initialize")
        .into_iter()
        .map(|n| expression_statement(scope, n, indent))
        .collect();
    let update: String = sequence("update")
        .into_iter()
        .map(|n| expression_statement(scope, n, &inner))
        .collect();
    let condition = sequence("condition")
        .last()
        .map(|c| format!("{}.truthy()", expr(scope, *c)))
        .unwrap_or_else(|| "true".into());
    let inner_scope = scope.in_breakable(&label, &format!("break '{next}"));
    let body = match node.child_by_field_name("body") {
        Some(b) => block_inner(&inner_scope, b, &deeper(&inner)),
        None => {
            let mut cursor = node.walk();
            let mut loose = Vec::new();
            if cursor.goto_first_child() {
                loop {
                    let child = cursor.node();
                    if child.is_named() && cursor.field_name().is_none() && child.kind() != "comment" {
                        loose.push(child);
                    }
                    if !cursor.goto_next_sibling() {
                        break;
                    }
                }
            }
            statements(&inner_scope, &loose, &deeper(&inner))
        }
    };
    format!(
        "{init}{indent}'{label}: loop {{\n{inner}if !({condition}) {{ break; }}\n{inner}'{next}: {{\n{body}{inner}}}\n{update}{indent}}}\n"
    )
}

fn switch_statement(scope: &Scope, node: Node, indent: &str) -> String {
    let file = scope.file;
    let label = scope.tmp("switch");
    let subject = scope.tmp("subject");
    let matched = scope.tmp("matched");
    let inner = deeper(indent);
    let condition = node
        .child_by_field_name("condition")
        .map(|c| expr(scope, c))
        .unwrap_or_else(|| "php_rt::Value::Null".into());
    let inner_scope = scope.in_breakable(&label, &format!("break '{label}"));
    let mut out = format!(
        "{indent}'{label}: loop {{\n{inner}let {subject} = {condition};\n{inner}let mut {matched} = false;\n"
    );
    let mut default_body = None;
    if let Some(block) = node.child_by_field_name("body") {
        for case in block.named_children(&mut block.walk()) {
            let statements: Vec<Node> = case
                .named_children(&mut case.walk())
                .filter(|c| Some(*c) != case.child_by_field_name("value"))
                .collect();
            let body: String = statements
                .iter()
                .map(|s| statement(&inner_scope, *s, &deeper(&inner)))
                .collect();
            match case.kind() {
                "case_statement" => {
                    let value = case
                        .child_by_field_name("value")
                        .map(|v| expr(scope, v))
                        .unwrap_or_else(|| "php_rt::Value::Null".into());
                    let _ = writeln!(
                        out,
                        "{inner}if {matched} || {subject}.loose_eq(&{value}) {{\n{inner}    {matched} = true;\n{body}{inner}}}"
                    );
                }
                "default_statement" => {
                    default_body = Some(body.clone());
                    let _ = writeln!(out, "{inner}if {matched} {{\n{body}{inner}}}");
                }
                "comment" | "php_tag" | "php_end_tag" | "text_interpolation" | "text" => {}
                other => {
                    let _ = writeln!(out, "{inner}{};", file.unsupported(case, &format!("switch {other}")));
                }
            }
        }
    }
    if let Some(body) = default_body {
        let _ = writeln!(out, "{inner}{{\n{body}{inner}}}");
    }
    let _ = writeln!(out, "{inner}break '{label};\n{indent}}}");
    out
}

fn try_statement(scope: &Scope, node: Node, indent: &str) -> String {
    let file = scope.file;
    let inner = deeper(indent);
    let result = scope.tmp("try");
    let handled = scope.tmp("handled");
    let error = scope.tmp("err");
    let body_scope = scope.in_try();
    let body = node
        .child_by_field_name("body")
        .map(|b| block_inner(&body_scope, b, &deeper(&inner)))
        .unwrap_or_default();
    let mut out = format!(
        "{indent}let {result}: php_rt::Result<php_rt::Flow> = async {{\n{body}{inner}    #[allow(unreachable_code)]\n{inner}    Ok(php_rt::Flow::Normal)\n{indent}}}.await;\n"
    );
    let _ = writeln!(out, "{indent}let {handled}: php_rt::Result<php_rt::Flow> = match {result} {{");
    let _ = writeln!(out, "{inner}Ok(flow) => Ok(flow),");
    let mut finally = String::new();
    for clause in node.named_children(&mut node.walk()) {
        match clause.kind() {
            "catch_clause" => {
                let classes: Vec<String> = clause
                    .child_by_field_name("type")
                    .map(|t| t.named_children(&mut t.walk()).map(|n| file.resolve(file.text(n))).collect())
                    .unwrap_or_default();
                let test = if classes.is_empty() {
                    "true".to_owned()
                } else {
                    classes.iter().map(|c| format!("{error}.is({c:?})")).collect::<Vec<_>>().join(" || ")
                };
                let catch_scope = scope.in_try();
                let bind = clause
                    .child_by_field_name("name")
                    .map(|n| format!("{}{}\n", deeper(&inner), catch_scope.write(file.text(n), &format!("php_rt::Value::from_error(&{error})"))))
                    .unwrap_or_default();
                let body = clause
                    .child_by_field_name("body")
                    .map(|b| block_inner(&catch_scope, b, &deeper(&deeper(&inner))))
                    .unwrap_or_default();
                let _ = writeln!(
                    out,
                    "{inner}Err({error}) if {test} => async {{\n{bind}{body}{inner}    #[allow(unreachable_code)]\n{inner}    Ok(php_rt::Flow::Normal)\n{inner}}}.await,"
                );
            }
            "finally_clause" => {
                if let Some(b) = clause.named_child(0) {
                    finally = block_inner(scope, b, indent);
                }
            }
            _ => {}
        }
    }
    let _ = writeln!(out, "{inner}Err({error}) => Err({error}),\n{indent}}};");
    out.push_str(&finally);
    let _ = writeln!(out, "{indent}match {handled} {{");
    let _ = writeln!(out, "{inner}Ok(php_rt::Flow::Return(value)) => {},", scope.ret("value"));
    let _ = writeln!(out, "{inner}Ok(php_rt::Flow::Normal) => {{}}");
    let _ = writeln!(out, "{inner}{}Ok(php_rt::Flow::Jump(_)) => {{}}", scope.jump_arms());
    let _ = writeln!(out, "{inner}Err({error}) => return Err({error}),\n{indent}}}");
    out
}

fn jump(scope: &Scope, node: Node, indent: &str) -> String {
    let file = scope.file;
    let levels = super::expr::inner(node)
        .and_then(|n| file.text(n).parse::<usize>().ok())
        .unwrap_or(1);
    let is_continue = node.kind() == "continue_statement";
    match scope.jump_index(levels) {
        Some((index, true)) => {
            let id = index * 2 + usize::from(is_continue);
            format!("{indent}return Ok(php_rt::Flow::Jump({id}));\n")
        }
        Some((index, false)) => {
            let target = &scope.breakables[index];
            if is_continue {
                format!("{indent}{};\n", target.continue_to)
            } else {
                format!("{indent}{{ {} break '{}; }}\n", target.before_break, target.label)
            }
        }
        None => format!("{indent}{};\n", file.unsupported(node, "break/continue out of range")),
    }
}

fn unset(scope: &Scope, node: Node, indent: &str) -> String {
    let file = scope.file;
    let mut out = String::new();
    for target in node.named_children(&mut node.walk()) {
        match target.kind() {
            "variable_name" if scope.dynamic => {
                let _ = writeln!(out, "{indent}__vars.unset({:?});", file.text(target).trim_start_matches('$'));
            }
            "variable_name" => {
                let _ = writeln!(out, "{indent}{}", scope.write(file.text(target), "php_rt::Value::Null"));
            }
            "dynamic_variable_name" => {
                let _ = writeln!(out, "{indent}__vars.unset(&{});", super::expr::dynamic_name(scope, target));
            }
            "subscript_expression" => {
                let parts: Vec<Node> = target.named_children(&mut target.walk()).collect();
                if let (Some(base), Some(key)) = (parts.first(), parts.get(1)) {
                    let key_tmp = scope.tmp("key");
                    let mut pre = Vec::new();
                    let mut post = Vec::new();
                    let target = super::expr::place(scope, *base, &mut pre, &mut post);
                    post.reverse();
                    let unset_code = format!(
                        "{{ let {key_tmp} = {}; {} php_rt::unset_index({target}, {key_tmp})?; {} }}",
                        expr(scope, *key),
                        super::expr::joined_pre(&pre, false),
                        post.join(" ")
                    );
                    if base.kind() == "subscript_expression" {
                        let probe = expr(&scope.quietly(), *base);
                        let _ = writeln!(out, "{indent}if !{probe}.is_null() {unset_code}");
                    } else {
                        let _ = writeln!(out, "{indent}{unset_code}");
                    }
                }
            }
            "member_access_expression" | "nullsafe_member_access_expression" => {
                let object_node = target.child_by_field_name("object");
                let object = object_node.map(|o| expr(scope, o)).unwrap_or_else(|| "php_rt::Value::Null".into());
                let name = super::expr::property_name(scope, target);
                if object_node.is_some_and(|o| file.text(o) == "$this") {
                    let _ = writeln!(out, "{indent}{object}.unset_prop(&{name})?;");
                } else {
                    let _ = writeln!(out, "{indent}{object}.unset_prop_in(&{name}, ctx.class).await?;");
                }
            }
            _ => {
                let _ = writeln!(out, "{indent}{};", file.unsupported(target, "unset target"));
            }
        }
    }
    out
}

fn foreach_by_ref(
    scope: &Scope,
    iterable: Node,
    key_node: Option<Node>,
    value_node: Node,
    body: Option<Node>,
    indent: &str,
) -> String {
    let file = scope.file;
    let name = file.text(value_node).trim_start_matches(['&', ' ']).trim_start_matches('$').to_owned();
    let cell = format!("__ref_{}", super::rust_ident(&name));
    let label = scope.tmp("loop");
    let body_label = scope.tmp("body");
    let key = scope.tmp("k");
    let keys = scope.tmp("keys");
    let inner = deeper(indent);
    let mut pre = Vec::new();
    let mut post = Vec::new();
    let target = super::expr::place(scope, iterable, &mut pre, &mut post);
    post.reverse();
    let written = scope.tmp("w");
    let writeback = format!(
        "{{ let {written} = {cell}.get(); {} *{target}.index_mut({key}.clone())? = {written}; {} }}",
        super::expr::joined_pre(&pre, false),
        post.join(" ")
    );
    let mut body_scope = scope.in_breakable_with(&label, &format!("break '{body_label}"), &writeback);
    body_scope.refs.insert(name.clone());
    let key_assign = key_node
        .map(|k| format!("{inner}{}\n", super::expr::assign_to(&body_scope, k, &format!("{key}.clone()"))))
        .unwrap_or_default();
    let body = body.map(|b| block_inner(&body_scope, b, &deeper(&inner))).unwrap_or_default();
    format!(
        "{indent}let {keys}: Vec<php_rt::Value> = {}.iter().into_iter().map(|(k, _)| k).collect();\n{indent}'{label}: for {key} in {keys} {{\n{inner}let mut {cell} = php_rt::Location::new({}.index({key}.clone()));\n{key_assign}{inner}'{body_label}: {{\n{body}{inner}}}\n{inner}{writeback}\n{indent}}}\n",
        expr(scope, iterable),
        expr(&scope.quietly(), iterable),
    )
}
