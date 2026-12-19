use std::collections::BTreeSet;
use std::fmt::Write as _;

use php_rt::builtins::{Kind, REGISTRY};
use tree_sitter::Node;

use super::scope::{Scope, free_variables, locals};
use super::{File, method_fn};

const NULL: &str = "php_rt::Value::Null";

thread_local! {
    static NULLSAFE_LABELS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn chain_receiver(node: Node) -> Option<Node> {
    match node.kind() {
        "member_call_expression" | "nullsafe_member_call_expression" | "member_access_expression" | "nullsafe_member_access_expression" => {
            node.child_by_field_name("object")
        }
        "subscript_expression" => node.named_child(0),
        _ => None,
    }
}

fn chain_has_nullsafe(node: Node) -> bool {
    let mut current = chain_receiver(node);
    while let Some(link) = current {
        if link.kind().starts_with("nullsafe_") {
            return true;
        }
        current = chain_receiver(link);
    }
    false
}

fn is_chain_root(node: Node) -> bool {
    node.parent().is_none_or(|parent| chain_receiver(parent).is_none_or(|receiver| receiver.id() != node.id()))
}

fn nullsafe_exit() -> String {
    NULLSAFE_LABELS.with(|labels| match labels.borrow().last() {
        Some(label) if !label.is_empty() => format!("break '{label} php_rt::Value::Null"),
        _ => NULL.into(),
    })
}

pub fn expr(scope: &Scope, node: Node) -> String {
    if chain_receiver(node).is_some() && is_chain_root(node) && chain_has_nullsafe(node) {
        let label = scope.tmp("nullsafe");
        NULLSAFE_LABELS.with(|labels| labels.borrow_mut().push(label.clone()));
        let inner = expr_kind(scope, node);
        NULLSAFE_LABELS.with(|labels| labels.borrow_mut().pop());
        return format!("{{ '{label}: {{ {inner} }} }}");
    }
    if chain_receiver(node).is_some() && is_chain_root(node) {
        NULLSAFE_LABELS.with(|labels| labels.borrow_mut().push(String::new()));
        let inner = expr_kind(scope, node);
        NULLSAFE_LABELS.with(|labels| labels.borrow_mut().pop());
        return inner;
    }
    expr_kind(scope, node)
}

fn expr_kind(scope: &Scope, node: Node) -> String {
    let file = scope.file;
    match node.kind() {
        "parenthesized_expression" => inner(node).map(|n| expr(scope, n)).unwrap_or_else(|| NULL.into()),
        "dynamic_variable_name" => format!("__vars.get(&{})", dynamic_name(scope, node)),
        "variable_name" => {
            let name = file.text(node);
            if name == "$this" {
                scope.this_value()
            } else if php_rt::sapi::SUPERGLOBALS.contains(&name.trim_start_matches('$')) {
                format!("php_rt::sapi::global({:?}).get()", name.trim_start_matches('$'))
            } else {
                scope.read(name)
            }
        }
        "integer" => integer(file.text(node)),
        "float" => float(file.text(node)),
        "boolean" => format!("php_rt::Value::Bool({})", file.text(node).eq_ignore_ascii_case("true")),
        "null" => NULL.into(),
        "string" => format!("php_rt::Value::from({:?})", string_literal(file, node)),
        "encapsed_string" => interpolated(scope, node),
        "heredoc" | "nowdoc" => heredoc(scope, node),
        "array_creation_expression" => array(scope, node),
        "binary_expression" => binary(scope, node),
        "unary_op_expression" => unary(scope, node),
        "cast_expression" => cast(scope, node),
        "conditional_expression" => conditional(scope, node),
        "assignment_expression" => assignment(scope, node),
        "augmented_assignment_expression" => augmented(scope, node),
        "update_expression" => update(scope, node),
        "function_call_expression" | "member_call_expression" | "nullsafe_member_call_expression" | "scoped_call_expression"
            if is_first_class(node) =>
        {
            first_class(scope, node)
        }
        "function_call_expression" => function_call(scope, node),
        "member_call_expression" => member_call(scope, node, false),
        "nullsafe_member_call_expression" => member_call(scope, node, true),
        "member_access_expression" => member_access(scope, node, false),
        "nullsafe_member_access_expression" => member_access(scope, node, true),
        "scoped_call_expression" => scoped_call(scope, node),
        "class_constant_access_expression" => class_constant(scope, node),
        "object_creation_expression" => object_creation(scope, node),
        "anonymous_function" | "arrow_function" => closure(scope, node),
        "throw_expression" => {
            let value = inner(node).map(|n| expr(scope, n)).unwrap_or_else(|| NULL.into());
            format!("php_rt::throw_value(&{value})?")
        }
        "match_expression" => match_expression(scope, node),
        "scoped_property_access_expression" => {
            let (class, name) = static_target(scope, node);
            format!("{}::static_prop({class}, {name}).await?", file.host)
        }
        "yield_expression" => {
            let text = file.text(node);
            let generator = "__gen";
            if text.trim_start_matches("yield").trim_start().starts_with("from") {
                let source = inner(node).map(|n| expr(scope, n)).unwrap_or_else(|| NULL.into());
                return format!("{generator}.yield_from({source}).await?");
            }
            match inner(node) {
                Some(pair) if pair.kind() == "array_element_initializer" => {
                    let parts: Vec<Node> = pair.named_children(&mut pair.walk()).collect();
                    match parts.as_slice() {
                        [key, value] => format!("{generator}.yield_value(Some({}), {}).await", expr(scope, *key), expr(scope, *value)),
                        [value] => format!("{generator}.yield_value(None, {}).await", expr(scope, *value)),
                        _ => file.unsupported(node, "yield shape"),
                    }
                }
                Some(value) => format!("{generator}.yield_value(None, {}).await", expr(scope, value)),
                None => format!("{generator}.yield_value(None, {NULL}).await"),
            }
        }
        "print_intrinsic" => {
            let value = inner(node).map(|n| expr(scope, n)).unwrap_or_else(|| NULL.into());
            format!("{{ {}::echo(&{value}.try_to_string()?); php_rt::Value::Int(1) }}", file.host)
        }
        "sequence_expression" => {
            let parts: Vec<String> = node.named_children(&mut node.walk()).map(|n| expr(scope, n)).collect();
            match parts.split_last() {
                Some((last, rest)) => format!("{{ {} {last} }}", rest.iter().map(|p| format!("let _ = {p};")).collect::<String>()),
                None => NULL.into(),
            }
        }
        "reference_assignment_expression" => reference_assignment(scope, node),
        "by_ref" => inner(node).map(|n| expr(scope, n)).unwrap_or_else(|| NULL.into()),
        "clone_expression" => {
            let value = inner(node).map(|n| expr(scope, n)).unwrap_or_else(|| NULL.into());
            format!("{value}.clone_value().await?")
        }
        "error_suppression_expression" => {
            let operand = inner(node);
            let inner = operand.map(|n| expr(&scope.quietly(), n)).unwrap_or_else(|| NULL.into());
            let failed = if operand.is_some_and(|n| n.kind() == "function_call_expression") { "php_rt::Value::Bool(false)" } else { NULL };
            let tmp = scope.tmp("quiet");
            format!(
                "{{ let {tmp}: php_rt::Result<php_rt::Value> = async {{ Ok({inner}) }}.await; match {tmp} {{ Ok(v) => v, Err(e) if e.class() == \"ErrorException\" => {failed}, Err(e) => return Err(e) }} }}"
            )
        }
        "subscript_expression" => {
            let parts: Vec<Node> = node.named_children(&mut node.walk()).collect();
            match (parts.first(), parts.get(1)) {
                (Some(base), Some(key)) => {
                    let method = if scope.quiet { "fetch_index" } else { "fetch_index_strict" };
                    let mut key_scope = scope.clone();
                    key_scope.quiet = false;
                    format!("{}.{method}({}).await?", expr(scope, *base), expr(&key_scope, *key))
                }
                _ => file.unsupported(node, "array append used as a value"),
            }
        }
        "name" | "qualified_name" => match file.text(node) {
            "__DIR__" => {
                let dir = std::path::Path::new(&file.file_id).parent().map(|p| p.display().to_string()).unwrap_or_default();
                format!("php_rt::Value::from(php_rt::sapi::path({dir:?}))")
            }
            "__FILE__" => format!("php_rt::Value::from(php_rt::sapi::path({:?}))", file.file_id),
            "__LINE__" => format!("php_rt::Value::Int({})", node.start_position().row + 1),
            "__CLASS__" => format!("php_rt::Value::from({:?})", scope.class),
            "__NAMESPACE__" => format!("php_rt::Value::from({:?})", file.namespace.borrow().as_str()),
            "__FUNCTION__" => format!("php_rt::Value::from({:?})", function_name(scope, node, false)),
            "__METHOD__" => format!("php_rt::Value::from({:?})", function_name(scope, node, true)),
            text => constant(scope, text),
        },
        "require_expression" | "require_once_expression" | "include_expression" | "include_once_expression" => {
            require(scope, node)
        }
        other => file.unsupported(node, &format!("expression {other}")),
    }
}

pub fn truth(value: &str) -> String {
    const PREFIX: &str = "php_rt::Value::Bool(";
    if let Some(rest) = value.strip_prefix(PREFIX)
        && closing_paren(rest) == Some(rest.len() - 1)
    {
        return format!("({})", &rest[..rest.len() - 1]);
    }
    format!("{value}.truthy()")
}

fn closing_paren(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut depth = 0usize;
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'"' => {
                index += 1;
                while index < bytes.len() && bytes[index] != b'"' {
                    if bytes[index] == b'\\' {
                        index += 1;
                    }
                    index += 1;
                }
            }
            b'r' if bytes.get(index + 1).is_some_and(|b| *b == b'#' || *b == b'"') && (index == 0 || !bytes[index - 1].is_ascii_alphanumeric() && bytes[index - 1] != b'_') => {
                let hashes = bytes[index + 1..].iter().take_while(|b| **b == b'#').count();
                let close: Vec<u8> = std::iter::once(b'"').chain(std::iter::repeat_n(b'#', hashes)).collect();
                index += 2 + hashes;
                while index < bytes.len() && !bytes[index..].starts_with(&close) {
                    index += 1;
                }
                index += close.len() - 1;
            }
            b'\'' if bytes.get(index + 2) == Some(&b'\'') => index += 2,
            b'(' => depth += 1,
            b')' => {
                if depth == 0 {
                    return Some(index);
                }
                depth -= 1;
            }
            _ => {}
        }
        index += 1;
    }
    None
}

fn integer(text: &str) -> String {
    let clean = text.replace('_', "");
    let lower = clean.to_ascii_lowercase();
    let parsed = if let Some(hex) = lower.strip_prefix("0x") {
        i64::from_str_radix(hex, 16)
    } else if let Some(bin) = lower.strip_prefix("0b") {
        i64::from_str_radix(bin, 2)
    } else if let Some(oct) = lower.strip_prefix("0o") {
        i64::from_str_radix(oct, 8)
    } else if lower.len() > 1 && lower.starts_with('0') {
        i64::from_str_radix(&lower[1..], 8)
    } else {
        lower.parse::<i64>()
    };
    match parsed {
        Ok(i) => format!("php_rt::Value::Int({i})"),
        Err(_) => format!("php_rt::Value::Float({:?})", clean.parse::<f64>().unwrap_or(0.0)),
    }
}

fn float(text: &str) -> String {
    format!("php_rt::Value::Float({:?})", text.replace('_', "").parse::<f64>().unwrap_or(0.0))
}

pub fn string_literal(file: &File, node: Node) -> String {
    let text = file.text(node);
    let text = text.strip_prefix(['b', 'B']).unwrap_or(text);
    if let Some(inner) = text.strip_prefix('\'').and_then(|t| t.strip_suffix('\'')) {
        let mut out = String::new();
        let mut chars = inner.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\\' && matches!(chars.peek(), Some('\\' | '\'')) {
                out.push(chars.next().unwrap_or_default());
            } else {
                out.push(c);
            }
        }
        out
    } else if let Some(inner) = text.strip_prefix('"').and_then(|t| t.strip_suffix('"')) {
        unescape_double(inner)
    } else {
        text.to_owned()
    }
}

pub fn unescape_double(s: &str) -> String {
    let mut out: Vec<u8> = Vec::new();
    let push = |out: &mut Vec<u8>, c: char| out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c != '\\' || i + 1 >= chars.len() {
            push(&mut out, c);
            i += 1;
            continue;
        }
        let next = chars[i + 1];
        i += 2;
        match next {
            'n' => out.push(b'\n'),
            't' => out.push(b'\t'),
            'r' => out.push(b'\r'),
            'v' => out.push(b'\x0b'),
            'e' => out.push(b'\x1b'),
            'f' => out.push(b'\x0c'),
            '\\' => out.push(b'\\'),
            '$' => out.push(b'$'),
            '"' => out.push(b'"'),
            'x' => {
                let hex: String = chars[i..].iter().take(2).take_while(|c| c.is_ascii_hexdigit()).collect();
                if hex.is_empty() {
                    out.extend_from_slice(b"\\x");
                } else {
                    i += hex.len();
                    out.push(u8::from_str_radix(&hex, 16).unwrap_or(0));
                }
            }
            'u' if chars.get(i) == Some(&'{') => {
                let code: String = chars[i + 1..].iter().take_while(|c| **c != '}').collect();
                i += code.len() + 2;
                push(&mut out, u32::from_str_radix(&code, 16).ok().and_then(char::from_u32).unwrap_or('\u{fffd}'));
            }
            '0'..='7' => {
                let oct: String = std::iter::once(next)
                    .chain(chars[i..].iter().copied().take(2).take_while(|c| ('0'..='7').contains(c)))
                    .collect();
                i += oct.len() - 1;
                out.push(u16::from_str_radix(&oct, 8).unwrap_or(0) as u8);
            }
            other => {
                push(&mut out, '\\');
                push(&mut out, other);
            }
        }
    }
    php_rt::bytes::from_vec(out)
}

fn interpolated(scope: &Scope, node: Node) -> String {
    let file = scope.file;
    let tmp = scope.tmp("s");
    let mut body = String::new();
    for part in node.named_children(&mut node.walk()) {
        match part.kind() {
            "string_content" => {
                let _ = write!(body, "{tmp}.push_str({:?}); ", file.text(part));
            }
            "escape_sequence" => {
                let _ = write!(body, "php_rt::bytes::push(&mut {tmp}, {:?}); ", unescape_double(file.text(part)));
            }
            _ => {
                let _ = write!(body, "php_rt::bytes::push(&mut {tmp}, &{}.try_to_string()?); ", expr(scope, part));
            }
        }
    }
    format!("php_rt::Value::Str({{ let mut {tmp} = String::new(); {body}{tmp} }})")
}

enum HeredocPiece<'a> {
    Text(String),
    Expr(Node<'a>),
}

fn heredoc(scope: &Scope, node: Node) -> String {
    let file = scope.file;
    let source = file.text(node);
    let base = node.start_byte();
    let Some(body) = node.named_children(&mut node.walk()).find(|c| c.kind() == "heredoc_body" || c.kind() == "nowdoc_body") else {
        return "php_rt::Value::from(\"\")".into();
    };
    let nowdoc = node.kind() == "nowdoc";
    let indent = node
        .named_children(&mut node.walk())
        .find(|c| c.kind() == "heredoc_end")
        .map(|end| {
            let before = &source[..end.start_byte() - base];
            before[before.rfind('\n').map_or(0, |i| i + 1)..].to_owned()
        })
        .filter(|prefix| prefix.chars().all(|c| c == ' ' || c == '\t'))
        .unwrap_or_default();
    let mut pieces: Vec<HeredocPiece> = Vec::new();
    let push_text = |pieces: &mut Vec<HeredocPiece>, text: &str| match pieces.last_mut() {
        Some(HeredocPiece::Text(existing)) => existing.push_str(text),
        _ => pieces.push(HeredocPiece::Text(text.to_owned())),
    };
    let mut cursor = body.start_byte();
    if !nowdoc {
        for child in body.named_children(&mut body.walk()) {
            if matches!(child.kind(), "string_content" | "escape_sequence" | "nowdoc_string") {
                continue;
            }
            let gap = &source[cursor - base..child.start_byte() - base];
            let braced = gap.ends_with('{') && source[child.end_byte() - base..].starts_with('}');
            push_text(&mut pieces, if braced { &gap[..gap.len() - 1] } else { gap });
            pieces.push(HeredocPiece::Expr(child));
            cursor = child.end_byte() + usize::from(braced);
        }
    }
    push_text(&mut pieces, &source[cursor - base..body.end_byte() - base]);
    let count = pieces.len();
    let mut line_start = true;
    let mut parts = Vec::new();
    for (index, piece) in pieces.into_iter().enumerate() {
        match piece {
            HeredocPiece::Expr(child) => {
                line_start = false;
                parts.push(format!("php_rt::bytes::push(&mut __hd, &{}.try_to_string()?);", expr(scope, child)));
            }
            HeredocPiece::Text(mut text) => {
                if index == 0 && let Some(rest) = text.strip_prefix('\n') {
                    text = rest.to_owned();
                }
                if index + 1 == count {
                    let cut = text.rfind('\n').filter(|i| text[i + 1..].chars().all(|c| c == ' ' || c == '\t'));
                    match cut {
                        Some(i) => text.truncate(i),
                        None if text.chars().all(|c| c == ' ' || c == '\t') => text.clear(),
                        None => {}
                    }
                }
                let mut out = String::with_capacity(text.len());
                for (n, line) in text.split('\n').enumerate() {
                    if n > 0 {
                        out.push('\n');
                    }
                    let at_start = n > 0 || line_start;
                    out.push_str(if at_start { line.strip_prefix(indent.as_str()).unwrap_or(line) } else { line });
                }
                line_start = out.ends_with('\n');
                let value = if nowdoc { out } else { unescape_double(&out) };
                if !value.is_empty() {
                    parts.push(format!("php_rt::bytes::push(&mut __hd, {value:?});"));
                }
            }
        }
    }
    if parts.len() <= 1 && !parts.first().is_some_and(|p| p.contains("try_to_string")) {
        let literal = parts.first().and_then(|p| p.strip_prefix("php_rt::bytes::push(&mut __hd, ")).and_then(|p| p.strip_suffix(");"));
        return format!("php_rt::Value::from({})", literal.unwrap_or("\"\""));
    }
    format!("php_rt::Value::Str({{ let mut __hd = String::new(); {} __hd }})", parts.join(" "))
}

const LITERAL_THRESHOLD: usize = 128;

fn literal_json(scope: &Scope, node: Node, count: &mut usize) -> Option<serde_json::Value> {
    let mut variables = BTreeSet::new();
    literal_json_with(scope, node, count, &mut variables).filter(|_| variables.is_empty())
}

fn literal_json_with(scope: &Scope, node: Node, count: &mut usize, variables: &mut BTreeSet<String>) -> Option<serde_json::Value> {
    use serde_json::{Value as Json, json};
    let file = scope.file;
    Some(match node.kind() {
        "variable_name" if file.text(node) != "$this" && !scope.dynamic => {
            let name = file.text(node).trim_start_matches('$').to_owned();
            if php_rt::sapi::SUPERGLOBALS.contains(&name.as_str()) {
                return None;
            }
            variables.insert(name.clone());
            json!({"v": name})
        }
        "integer" => {
            let text = integer(file.text(node));
            match text.strip_prefix("php_rt::Value::Int(").and_then(|t| t.strip_suffix(')')) {
                Some(i) => Json::from(i.parse::<i64>().ok()?),
                None => return None,
            }
        }
        "float" => json!({"f": file.text(node).replace('_', "").parse::<f64>().ok()?}),
        "boolean" => Json::Bool(file.text(node).eq_ignore_ascii_case("true")),
        "null" => Json::Null,
        "string" => Json::String(string_literal(file, node)),
        "encapsed_string" if node.named_children(&mut node.walk()).all(|c| c.kind() == "string_content" || c.kind() == "escape_sequence") => {
            Json::String(string_literal(file, node))
        }
        "name" if file.text(node) == "__DIR__" => {
            let dir = std::path::Path::new(&file.file_id).parent().map(|p| p.display().to_string()).unwrap_or_default();
            json!({"d": dir})
        }
        "unary_op_expression" if file.text(node).starts_with('-') => match literal_json_with(scope, inner(node)?, count, variables)? {
            Json::Number(n) => Json::from(-n.as_i64()?),
            Json::Object(map) if map.contains_key("f") => json!({"f": -map.get("f")?.as_f64()?}),
            _ => return None,
        },
        "binary_expression" if node.child_by_field_name("operator").is_some_and(|o| file.text(o) == ".") => {
            let left = literal_json_with(scope, node.child_by_field_name("left")?, count, variables)?;
            let right = literal_json_with(scope, node.child_by_field_name("right")?, count, variables)?;
            let mut parts = match left {
                Json::Object(map) if map.contains_key("c") => map.get("c")?.as_array()?.clone(),
                other => vec![other],
            };
            parts.push(right);
            json!({"c": parts})
        }
        "array_creation_expression" => {
            let mut pairs = Vec::new();
            for element in node.named_children(&mut node.walk()) {
                if element.kind() != "array_element_initializer" {
                    continue;
                }
                let parts: Vec<Node> = element.named_children(&mut element.walk()).collect();
                *count += 1;
                match parts.as_slice() {
                    [value] if value.kind() != "variadic_unpacking" => pairs.push(json!([null, literal_json_with(scope, *value, count, variables)?])),
                    [key, value] if value.kind() != "by_ref" => {
                        let key = literal_json_with(scope, *key, count, variables)?;
                        if !matches!(key, Json::String(_) | Json::Number(_)) {
                            return None;
                        }
                        pairs.push(json!([key, literal_json_with(scope, *value, count, variables)?]));
                    }
                    _ => return None,
                }
            }
            json!({"a": pairs})
        }
        _ => return None,
    })
}

fn array(scope: &Scope, node: Node) -> String {
    let mut count = 0;
    let mut variables = BTreeSet::new();
    if let Some(json) = literal_json_with(scope, node, &mut count, &mut variables)
        && count >= LITERAL_THRESHOLD
        && !variables.is_empty()
    {
        let text = json.to_string();
        let hashes = "#".repeat((1..).find(|n| !text.contains(&format!("\"{}", "#".repeat(*n)))).unwrap_or(1));
        let bindings: Vec<String> = variables.iter().map(|name| format!("({name:?}, {})", scope.read(name))).collect();
        return format!("php_rt::literal_with(r{hashes}\"{text}\"{hashes}, &[{}])", bindings.join(", "));
    }
    let mut count = 0;
    if let Some(json) = literal_json(scope, node, &mut count)
        && count >= LITERAL_THRESHOLD
    {
        let text = json.to_string();
        let hashes = "#".repeat((1..).find(|n| !text.contains(&format!("\"{}", "#".repeat(*n)))).unwrap_or(1));
        return format!(
            "{{ thread_local! {{ static __LITERAL: php_rt::Value = php_rt::literal(r{hashes}\"{text}\"{hashes}); }} __LITERAL.with(|v| v.clone()) }}"
        );
    }
    let file = scope.file;
    let mut items = Vec::new();
    for element in node.named_children(&mut node.walk()) {
        if element.kind() != "array_element_initializer" {
            continue;
        }
        let parts: Vec<Node> = element.named_children(&mut element.walk()).collect();
        match parts.as_slice() {
            [spread] if spread.kind() == "variadic_unpacking" => {
                let inner = spread.named_child(0).map(|n| expr(scope, n)).unwrap_or_else(|| NULL.into());
                items.push(format!("php_rt::Spread({inner})"));
            }
            [value] => items.push(format!("(None, {})", expr(scope, *value))),
            [key, value] => items.push(format!("(Some({}), {})", expr(scope, *key), expr(scope, *value))),
            _ => return file.unsupported(element, "array element"),
        }
    }
    if items.iter().any(|i| i.starts_with("php_rt::Spread")) {
        let pushes: String = items
            .iter()
            .map(|i| match i.strip_prefix("php_rt::Spread") {
                Some(spread) => format!("__a.spread({spread}).await?; "),
                None => format!("__a.entry{i}; "),
            })
            .collect();
        return format!("{{ let mut __a = php_rt::ArrayBuilder::default(); {pushes}__a.build() }}");
    }
    format!("php_rt::Value::array([{}])", items.join(", "))
}

fn binary(scope: &Scope, node: Node) -> String {
    let file = scope.file;
    let (Some(left), Some(right), Some(op)) = (
        node.child_by_field_name("left"),
        node.child_by_field_name("right"),
        node.child_by_field_name("operator"),
    ) else {
        return file.unsupported(node, "binary expression");
    };
    let op = file.text(op).to_ascii_lowercase();
    if op == "instanceof" {
        let class = match right.kind() {
            "name" | "qualified_name" => format!("{:?}", resolve_class(scope, file.text(right))),
            _ => format!("&{}.to_php_string()", expr(scope, right)),
        };
        return format!("php_rt::Value::Bool({}::instance_of(&{}, {class}))", file.host, expr(scope, left));
    }
    let l = if op == "??" { expr(&scope.quietly(), left) } else { expr(scope, left) };
    let r = expr(scope, right);
    match op.as_str() {
        "+" => format!("{l}.add(&{r})?"),
        "-" => format!("{l}.sub(&{r})?"),
        "*" => format!("{l}.mul(&{r})?"),
        "/" => format!("{l}.div(&{r})?"),
        "%" => format!("{l}.rem(&{r})?"),
        "**" => format!("{l}.pow(&{r})?"),
        "." => format!("{l}.concat(&{r})?"),
        "==" => format!("php_rt::Value::Bool({l}.loose_eq(&{r}))"),
        "!=" | "<>" => format!("php_rt::Value::Bool(!{l}.loose_eq(&{r}))"),
        "===" => format!("php_rt::Value::Bool({l}.strict_eq(&{r}))"),
        "!==" => format!("php_rt::Value::Bool(!{l}.strict_eq(&{r}))"),
        "<" => format!("php_rt::Value::Bool({l}.lt(&{r}))"),
        "<=" => format!("php_rt::Value::Bool({l}.le(&{r}))"),
        ">" => format!("php_rt::Value::Bool({l}.gt(&{r}))"),
        ">=" => format!("php_rt::Value::Bool({l}.ge(&{r}))"),
        "<=>" => format!("php_rt::Value::Int({l}.spaceship(&{r}))"),
        "&&" | "and" => format!("php_rt::Value::Bool({} && {})", truth(&l), truth(&r)),
        "||" | "or" => format!("php_rt::Value::Bool({} || {})", truth(&l), truth(&r)),
        "xor" => format!("php_rt::Value::Bool({} ^ {})", truth(&l), truth(&r)),
        "??" => {
            let tmp = scope.tmp("c");
            format!("{{ let {tmp} = {l}; if {tmp}.is_null() {{ {r} }} else {{ {tmp} }} }}")
        }
        "&" => format!("php_rt::Value::Int({l}.to_int() & {r}.to_int())"),
        "|" => format!("php_rt::Value::Int({l}.to_int() | {r}.to_int())"),
        "^" => format!("php_rt::Value::Int({l}.to_int() ^ {r}.to_int())"),
        "<<" => format!("php_rt::Value::Int({l}.to_int().wrapping_shl({r}.to_int() as u32))"),
        ">>" => format!("php_rt::Value::Int({l}.to_int().wrapping_shr({r}.to_int() as u32))"),
        other => file.unsupported(node, &format!("operator {other}")),
    }
}

fn unary(scope: &Scope, node: Node) -> String {
    let file = scope.file;
    let operator = node.child_by_field_name("operator").map(|o| file.text(o)).unwrap_or_default();
    let Some(argument) = node.child_by_field_name("argument").or_else(|| inner(node)) else {
        return file.unsupported(node, "unary expression");
    };
    let value = expr(scope, argument);
    match operator {
        "!" => format!("php_rt::Value::Bool(!{})", truth(&value)),
        "-" => format!("{value}.neg()?"),
        "+" => format!("{value}.add(&php_rt::Value::Int(0))?"),
        "~" => format!("php_rt::Value::Int(!{value}.to_int())"),
        "@" => value,
        other => file.unsupported(node, &format!("unary {other}")),
    }
}

fn cast(scope: &Scope, node: Node) -> String {
    let file = scope.file;
    let kind = node
        .child_by_field_name("type")
        .map(|t| file.text(t).to_ascii_lowercase())
        .unwrap_or_default();
    let value = node.child_by_field_name("value").map(|v| expr(scope, v)).unwrap_or_else(|| NULL.into());
    match kind.trim() {
        "int" | "integer" => format!("php_rt::Value::Int({value}.to_int())"),
        "float" | "double" | "real" => format!("php_rt::Value::Float({value}.to_float())"),
        "bool" | "boolean" => format!("php_rt::Value::Bool({value}.truthy())"),
        "string" | "binary" => format!("php_rt::Value::Str({value}.try_to_string()?)"),
        "array" => format!("php_rt::Value::Array({value}.to_array())"),
        "object" => format!("{}::to_object({value})", file.host),
        other => file.unsupported(node, &format!("cast {other}")),
    }
}

fn conditional(scope: &Scope, node: Node) -> String {
    let condition = node.child_by_field_name("condition").map(|c| expr(scope, c)).unwrap_or_else(|| NULL.into());
    let alternative = node.child_by_field_name("alternative").map(|c| expr(scope, c)).unwrap_or_else(|| NULL.into());
    match node.child_by_field_name("body") {
        Some(body) => format!("if {} {{ {} }} else {{ {alternative} }}", truth(&condition), expr(scope, body)),
        None => {
            let tmp = scope.tmp("c");
            format!("{{ let {tmp} = {condition}; if {tmp}.truthy() {{ {tmp} }} else {{ {alternative} }} }}")
        }
    }
}

fn assignment(scope: &Scope, node: Node) -> String {
    let (Some(left), Some(right)) = (node.child_by_field_name("left"), node.child_by_field_name("right")) else {
        return scope.file.unsupported(node, "assignment");
    };
    let tmp = scope.tmp("a");
    let value = expr(scope, right);
    format!("{{ let {tmp} = {value}; {} {tmp} }}", assign_to(scope, left, &format!("{tmp}.clone()")))
}

fn augmented(scope: &Scope, node: Node) -> String {
    let file = scope.file;
    let (Some(left), Some(right), Some(op)) = (
        node.child_by_field_name("left"),
        node.child_by_field_name("right"),
        node.child_by_field_name("operator"),
    ) else {
        return file.unsupported(node, "compound assignment");
    };
    let current = expr(scope, left);
    let rhs = expr(scope, right);
    let tmp = scope.tmp("a");
    let op = file.text(op);
    let computed = match op {
        "+=" => format!("{current}.add(&{rhs})?"),
        "-=" => format!("{current}.sub(&{rhs})?"),
        "*=" => format!("{current}.mul(&{rhs})?"),
        "/=" => format!("{current}.div(&{rhs})?"),
        "%=" => format!("{current}.rem(&{rhs})?"),
        "**=" => format!("{current}.pow(&{rhs})?"),
        ".=" => format!("{current}.concat(&{rhs})?"),
        "|=" => format!("php_rt::Value::Int({current}.to_int() | {rhs}.to_int())"),
        "&=" => format!("php_rt::Value::Int({current}.to_int() & {rhs}.to_int())"),
        "^=" => format!("php_rt::Value::Int({current}.to_int() ^ {rhs}.to_int())"),
        "<<=" => format!("php_rt::Value::Int({current}.to_int().wrapping_shl({rhs}.to_int() as u32))"),
        ">>=" => format!("php_rt::Value::Int({current}.to_int().wrapping_shr({rhs}.to_int() as u32))"),
        "??=" => {
            let current = expr(&scope.quietly(), left);
            let existing = scope.tmp("c");
            return format!(
                "{{ let {existing} = {current}; if {existing}.is_null() {{ let {tmp} = {rhs}; {} {tmp} }} else {{ {existing} }} }}",
                assign_to(scope, left, &format!("{tmp}.clone()"))
            );
        }
        other => return file.unsupported(node, &format!("operator {other}")),
    };
    format!("{{ let {tmp} = {computed}; {} {tmp} }}", assign_to(scope, left, &format!("{tmp}.clone()")))
}

fn update(scope: &Scope, node: Node) -> String {
    let file = scope.file;
    let Some(argument) = node.child_by_field_name("argument") else {
        return file.unsupported(node, "update expression");
    };
    let operator = node.child_by_field_name("operator").map(|o| file.text(o)).unwrap_or("++");
    let prefix = node.child(0).is_some_and(|c| !c.is_named());
    let method = if operator == "++" { "add" } else { "sub" };
    let old = scope.tmp("old");
    let new = scope.tmp("new");
    let current = expr(scope, argument);
    let assign = assign_to(scope, argument, &format!("{new}.clone()"));
    let result = if prefix { new.clone() } else { old.clone() };
    format!(
        "{{ let {old} = {current}; let {new} = if {old}.is_null() && {:?} == \"add\" {{ php_rt::Value::Int(1) }} else {{ {old}.{method}(&php_rt::Value::Int(1))? }}; {assign} {result} }}",
        method
    )
}

pub fn assign_to(scope: &Scope, left: Node, value: &str) -> String {
    let file = scope.file;
    match left.kind() {
        "variable_name" => scope.write(file.text(left), value),
        "dynamic_variable_name" => format!("{{ let __written = {value}; __vars.cell(&{}).set(__written)?; }}", dynamic_name(scope, left)),
        "member_access_expression" | "nullsafe_member_access_expression" => {
            let object_node = left.child_by_field_name("object");
            let object = object_node.map(|o| expr(scope, o)).unwrap_or_else(|| NULL.into());
            let name = property_name(scope, left);
            if object_node.is_some_and(|o| file.text(o) == "$this") {
                format!("{object}.set_prop(&{name}, {value})?;")
            } else {
                format!("{object}.set_prop_in(&{name}, {value}, ctx.class).await?;")
            }
        }
        "subscript_expression" => {
            let mut pre = Vec::new();
            let mut post = Vec::new();
            let parts: Vec<Node> = left.named_children(&mut left.walk()).collect();
            let Some(base) = parts.first() else {
                return format!("{};", file.unsupported(left, "assignment target"));
            };
            let tmp = scope.tmp("v");
            let key = match parts.get(1) {
                Some(key) => format!("Some({})", expr(scope, *key)),
                None => "None".to_owned(),
            };
            let key_tmp = scope.tmp("key");
            let target = place(scope, *base, &mut pre, &mut post);
            post.reverse();
            format!(
                "{{ let {tmp} = {value}; let {key_tmp} = {key}; {} let __written = php_rt::set_index({target}, {key_tmp}, {tmp}); {} __written?; }}",
                joined_pre(&pre, true),
                post.join(" ")
            )
        }
        "scoped_property_access_expression" => {
            let (class, name) = static_target(scope, left);
            format!("{}::static_prop_set({class}, {name}, {value}).await?;", file.host)
        }
        "list_literal" | "array_creation_expression" => destructure(scope, left, value),
        "parenthesized_expression" => match inner(left) {
            Some(inner) => assign_to(scope, inner, value),
            None => format!("{};", file.unsupported(left, "assignment target")),
        },
        _ => format!("{};", file.unsupported(left, "assignment target")),
    }
}

fn destructure(scope: &Scope, left: Node, value: &str) -> String {
    let tmp = scope.tmp("list");
    let mut out = format!("{{ let {tmp} = {value}; ");
    let mut position = 0;
    let children: Vec<Node> = left.children(&mut left.walk()).collect();
    let mut i = 0;
    while i < children.len() {
        let element = children[i];
        i += 1;
        if !element.is_named() && scope.file.text(element) == "," {
            position += 1;
            continue;
        }
        if !element.is_named() || element.kind() == "comment" {
            continue;
        }
        if children.get(i).is_some_and(|n| !n.is_named() && scope.file.text(*n) == "=>") {
            if let Some(target) = children[i + 1..].iter().find(|n| n.is_named() && n.kind() != "comment") {
                out.push_str(&assign_to(scope, *target, &format!("{tmp}.fetch_index({}).await?", expr(scope, element))));
                out.push(' ');
                i = children.iter().position(|n| n.id() == target.id()).map_or(children.len(), |p| p + 1);
            }
            continue;
        }
        let target = if element.kind() == "array_element_initializer" {
            element.named_children(&mut element.walk()).filter(|n| n.kind() != "comment").collect::<Vec<_>>()
        } else {
            vec![element]
        };
        match target.as_slice() {
            [target] => {
                out.push_str(&assign_to(scope, *target, &format!("{tmp}.fetch_index({position}).await?")));
            }
            [key, target] => out.push_str(&assign_to(scope, *target, &format!("{tmp}.fetch_index({}).await?", expr(scope, *key)))),
            _ => {}
        }
        out.push(' ');
    }
    out.push('}');
    out
}

pub fn place(scope: &Scope, node: Node, pre: &mut Vec<String>, post: &mut Vec<String>) -> String {
    let file = scope.file;
    match node.kind() {
        "variable_name" if file.text(node) == "$this" => {
            let tmp = scope.tmp("t");
            pre.push(format!("let mut {tmp} = {};", scope.this_value()));
            format!("(&mut {tmp})")
        }
        "variable_name" => scope.place_var(file.text(node)),
        "dynamic_variable_name" => format!("(&mut *__vars.cell(&{}).lock()?)", dynamic_name(scope, node)),
        "subscript_expression" => {
            let parts: Vec<Node> = node.named_children(&mut node.walk()).collect();
            let Some(base) = parts.first() else {
                return file.unsupported(node, "subscript target");
            };
            let base = place(scope, *base, pre, post);
            match parts.get(1) {
                Some(key) => {
                    let tmp = scope.tmp("k");
                    let slot = scope.tmp("slot");
                    pre.push(format!("let {tmp} = {}; let mut {slot} = php_rt::dim_take({base}, &{tmp})?;", expr(scope, *key)));
                    post.push(format!("if let Some(__written) = {slot}.take() {{ php_rt::set_index({base}, Some({tmp}.clone()), __written)?; }}"));
                    format!("php_rt::dim_slot({base}, {tmp}.clone(), &mut {slot})?")
                }
                None => format!("{base}.push_mut()?"),
            }
        }
        "member_access_expression" | "nullsafe_member_access_expression" => {
            let object = scope.tmp("o");
            let prop = scope.tmp("p");
            let name = scope.tmp("n");
            pre.push(format!(
                "let {object} = {}; let {name} = {}; let mut {prop} = {object}.fetch(&{name}).await?;",
                node.child_by_field_name("object").map(|o| expr(scope, o)).unwrap_or_else(|| NULL.into()),
                property_name(scope, node)
            ));
            pre.push(format!("{RELEASE}{object}.release_prop(&{name});"));
            post.push(format!("{object}.set_prop(&{name}, {prop})?;"));
            format!("(&mut {prop})")
        }
        "scoped_property_access_expression" => {
            let (class, name) = static_target(scope, node);
            let cell = scope.tmp("cell");
            pre.push(format!("let {cell} = {}::static_prop_cell({class}, {name}).await?;", file.host));
            format!("(&mut *{cell}.lock().expect(\"static\"))")
        }
        _ => {
            let tmp = scope.tmp("t");
            pre.push(format!("let mut {tmp} = {};", expr(scope, node)));
            format!("(&mut {tmp})")
        }
    }
}

pub fn inner(node: Node) -> Option<Node> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor).find(|n| n.kind() != "comment")
}

fn static_target(scope: &Scope, node: Node) -> (String, String) {
    let file = scope.file;
    let class = node
        .child_by_field_name("scope")
        .map(|c| match c.kind() {
            _ if file.text(c).eq_ignore_ascii_case("static") => "&ctx.static_class.clone()".to_owned(),
            "name" | "qualified_name" | "relative_scope" => format!("{:?}", resolve_class(scope, file.text(c))),
            _ => format!("&php_rt::class::scope_name(&{})", expr(scope, c)),
        })
        .unwrap_or_else(|| format!("{:?}", scope.class));
    let name = node
        .child_by_field_name("name")
        .map(|n| format!("{:?}", file.text(n).trim_start_matches('$')))
        .unwrap_or_else(|| "\"\"".into());
    (class, name)
}

pub fn property_name(scope: &Scope, node: Node) -> String {
    let file = scope.file;
    let on_this = node.child_by_field_name("object").is_some_and(|o| file.text(o) == "$this");
    match node.child_by_field_name("name") {
        Some(name) if name.kind() == "name" && on_this && scope.private_props.contains(file.text(name)) => {
            format!("php_rt::class::prop_key(&ctx.this, ctx.class, {:?})", file.text(name))
        }
        Some(name) if name.kind() == "name" => format!("{:?}.to_owned()", file.text(name)),
        Some(name) => format!("{}.to_php_string()", expr(scope, name)),
        None => "String::new()".into(),
    }
}

fn arguments<'t>(scope: &Scope, node: Option<Node<'t>>) -> (Vec<String>, Vec<Node<'t>>, bool) {
    let mut values = Vec::new();
    let mut nodes = Vec::new();
    let mut flagged = false;
    let Some(node) = node else { return (values, nodes, flagged) };
    for argument in node.named_children(&mut node.walk()) {
        if argument.kind() != "argument" {
            continue;
        }
        let inner: Vec<Node> = argument
            .named_children(&mut argument.walk())
            .filter(|c| Some(*c) != argument.child_by_field_name("name"))
            .collect();
        let Some(value) = inner.last() else { continue };
        if value.kind() == "variadic_unpacking" {
            let inner = value.named_child(0).map(|n| expr(scope, n)).unwrap_or_else(|| NULL.into());
            values.push(format!("{SPREAD}{inner}"));
        } else {
            values.push(expr(scope, *value));
        }
        if argument.child_by_field_name("name").is_some() {
            flagged = true;
        }
        nodes.push(*value);
    }
    (values, nodes, flagged)
}

fn argument_names(scope: &Scope, node: Option<Node>) -> Vec<Option<String>> {
    let Some(node) = node else { return Vec::new() };
    node.named_children(&mut node.walk())
        .filter(|a| a.kind() == "argument")
        .map(|a| a.child_by_field_name("name").map(|n| scope.file.text(n).to_owned()))
        .collect()
}

fn own_method_args(scope: &Scope, method: &str, args_node: Option<Node>, values: &[String]) -> String {
    let names = argument_names(scope, args_node);
    let Some(params) = scope.params.get(&method.to_ascii_lowercase()) else {
        return vec_args(values);
    };
    if names.iter().all(Option::is_none) {
        return vec_args(values);
    }
    let mut slots: Vec<Option<String>> = vec![None; params.len()];
    for (i, (name, value)) in names.iter().zip(values).enumerate() {
        let index = match name {
            Some(name) => params.iter().position(|(p, _)| p == name),
            None => Some(i),
        };
        if let Some(index) = index.filter(|i| *i < slots.len()) {
            slots[index] = Some(value.clone());
        }
    }
    let last = slots.iter().rposition(Option::is_some).map_or(0, |i| i + 1);
    let filled: Vec<String> = slots[..last]
        .iter()
        .zip(params)
        .map(|(slot, (_, default))| {
            slot.clone()
                .or_else(|| default.clone())
                .unwrap_or_else(|| NULL.into())
        })
        .collect();
    vec_args(&filled)
}

#[derive(Clone, Copy, PartialEq)]
enum Dispatch {
    This,
    SelfScope,
    StaticScope,
}

fn own_call(scope: &Scope, method: &str, args_node: Option<Node>, values: &[String], nodes: &[Node], dispatch: Dispatch) -> String {
    if values.iter().any(|v| v.starts_with(SPREAD))
        && let Some(named) = named_arguments(scope, args_node)
    {
        let class = match dispatch {
            Dispatch::StaticScope => "&ctx.static_class.clone()".to_owned(),
            _ => "Self::CLASS".to_owned(),
        };
        let ordered = format!("php_rt::reflection::order_named({class}, {method:?}, {named}).await?");
        return match dispatch {
            Dispatch::This => format!("ctx.this.call({method:?}, {ordered}).await?"),
            Dispatch::SelfScope => format!("php_rt::class::call_in(&ctx, Self::CLASS, {method:?}, {ordered}).await?"),
            Dispatch::StaticScope => format!("php_rt::class::call_in(&ctx, &ctx.static_class.clone(), {method:?}, {ordered}).await?"),
        };
    }
    let args = own_method_args(scope, method, args_node, values);
    let named = argument_names(scope, args_node).iter().any(Option::is_some);
    let lower = method.to_ascii_lowercase();
    let positions = scope.ref_params.get(&lower).cloned().unwrap_or_default();
    let params = scope.params.get(&lower).cloned().unwrap_or_default();
    let slot_nodes: Vec<(usize, Node)> = argument_names(scope, args_node)
        .into_iter()
        .zip(nodes.iter())
        .enumerate()
        .filter_map(|(i, (name, node))| match name {
            Some(name) => params.iter().position(|(p, _)| *p == name).map(|slot| (slot, *node)),
            None => Some((i, *node)),
        })
        .collect();
    if positions.is_empty() || (named && params.is_empty()) {
        let function = method_fn(method);
        return match dispatch {
            _ if scope.privates.contains(&lower) && values.iter().any(|v| v.starts_with(SPREAD)) => {
                format!("Self::{function}(ctx.clone(), php_rt::named::resolve_method(Self::CLASS, {method:?}, {args}).await?).await?")
            }
            _ if scope.privates.contains(&lower) => format!("Self::{function}(ctx.clone(), {args}).await?"),
            Dispatch::This => format!("ctx.this.call({method:?}, {args}).await?"),
            Dispatch::SelfScope => format!("php_rt::class::call_in(&ctx, Self::CLASS, {method:?}, {args}).await?"),
            Dispatch::StaticScope => format!("php_rt::class::call_in(&ctx, &ctx.static_class.clone(), {method:?}, {args}).await?"),
        };
    }
    let tmp_args = scope.tmp("args");
    let tmp_result = scope.tmp("result");
    let mut writebacks = String::new();
    for position in positions {
        if let Some((_, node)) = slot_nodes.iter().find(|(slot, _)| *slot == position)
            && matches!(node.kind(), "variable_name" | "subscript_expression" | "member_access_expression" | "scoped_property_access_expression")
        {
            writebacks.push_str(&assign_to(scope, *node, &format!("{tmp_args}[{position}].clone()")));
            writebacks.push(' ');
        }
    }
    format!(
        "{{ let mut {tmp_args} = {args}; let {tmp_result} = Self::{}_ref(ctx.clone(), &mut {tmp_args}).await?; {writebacks}{tmp_result} }}",
        method_fn(method)
    )
}

fn named_arguments(scope: &Scope, node: Option<Node>) -> Option<String> {
    let file = scope.file;
    let node = node?;
    if !node.named_children(&mut node.walk()).any(|a| a.kind() == "argument" && a.child_by_field_name("name").is_some()) {
        return None;
    }
    let mut pairs = Vec::new();
    let mut any = false;
    for argument in node.named_children(&mut node.walk()) {
        if argument.kind() != "argument" {
            continue;
        }
        let value = argument
            .named_children(&mut argument.walk())
            .filter(|c| Some(*c) != argument.child_by_field_name("name"))
            .last()?;
        match argument.child_by_field_name("name") {
            Some(name) => {
                any = true;
                pairs.push(format!("__a.entry(Some(php_rt::Value::from({:?})), {}); ", file.text(name), expr(scope, value)));
            }
            None if value.kind() == "variadic_unpacking" => {
                let inner = inner(value).map(|n| expr(scope, n)).unwrap_or_else(|| NULL.into());
                pairs.push(format!("__a.spread({inner}).await?; "));
            }
            None => pairs.push(format!("__a.entry(None, {}); ", expr(scope, value))),
        }
    }
    any.then(|| format!("{{ let mut __a = php_rt::ArrayBuilder::default(); {}__a.build() }}", pairs.concat()))
}

const SPREAD: &str = "\u{0}spread:";
const RELEASE: &str = "\u{0}release:";

pub fn joined_pre(pre: &[String], release: bool) -> String {
    let mut kept: Vec<&str> = pre.iter().filter(|p| !p.starts_with(RELEASE)).map(String::as_str).collect();
    if release {
        kept.extend(pre.iter().filter_map(|p| p.strip_prefix(RELEASE)));
    }
    kept.join(" ")
}

fn vec_args(values: &[String]) -> String {
    if !values.iter().any(|v| v.starts_with(SPREAD)) {
        return format!("vec![{}]", values.join(", "));
    }
    let mut body = String::from("{ let mut __args: Vec<php_rt::Value> = Vec::new(); ");
    for value in values {
        match value.strip_prefix(SPREAD) {
            Some(spread) => body.push_str(&format!("__args.extend(php_rt::spread_args(&{spread}).await?); ")),
            None => body.push_str(&format!("__args.push({value}); ")),
        }
    }
    body.push_str("__args }");
    body
}

fn slice_args(values: &[String]) -> String {
    if values.iter().any(|v| v.starts_with(SPREAD)) {
        format!("&{}[..]", vec_args(values))
    } else {
        format!("&[{}]", values.join(", "))
    }
}

fn qualified_function(scope: &Scope, raw: &str, fully_qualified: bool) -> String {
    let file = scope.file;
    let namespace = file.namespace.borrow().clone();
    let imported = if fully_qualified { None } else { file.function_uses.borrow().get(&raw.to_ascii_lowercase()).cloned() };
    match imported {
        Some(full) => full,
        None if fully_qualified || namespace.is_empty() => raw.to_owned(),
        None => format!("{namespace}\\{raw}"),
    }
}

fn function_call(scope: &Scope, node: Node) -> String {
    let file = scope.file;
    let Some(function) = node.child_by_field_name("function") else {
        return file.unsupported(node, "call");
    };
    let args_node = node.child_by_field_name("arguments");
    let raw_name = file.text(function).trim_start_matches('\\').to_ascii_lowercase();
    let quiet_call = matches!(raw_name.as_str(), "isset" | "empty");
    let (values, nodes, flagged) = if quiet_call {
        arguments(&scope.quietly(), args_node)
    } else {
        arguments(scope, args_node)
    };
    if !matches!(function.kind(), "name" | "qualified_name") {
        let leading = values.iter().take_while(|v| !v.starts_with(SPREAD)).count();
        if nodes.iter().take(leading).any(|n| is_place(scope, *n)) {
            let quiet = scope.quietly();
            let args: Vec<String> = values
                .iter()
                .enumerate()
                .map(|(index, value)| match nodes.get(index) {
                    Some(node) if index < leading && is_place(scope, *node) => expr(&quiet, *node),
                    _ => value.clone(),
                })
                .collect();
            let result = scope.tmp("ref_result");
            let updated = scope.tmp("ref_args");
            let mask = scope.tmp("ref_mask");
            let mut writes = String::new();
            for (index, node) in nodes.iter().enumerate().take(leading) {
                if is_place(scope, *node) {
                    let _ = write!(
                        writes,
                        "if {mask}.get({index}).copied().unwrap_or(false) {{ {} }} ",
                        assign_to(scope, *node, &format!("{updated}[{index}].clone()"))
                    );
                }
            }
            return format!(
                "{{ let ({result}, {updated}, {mask}) = php_rt::invoke_refs(&{}, {}).await?; {writes}{result} }}",
                expr(scope, function),
                vec_args(&args)
            );
        }
        if let Some(named) = named_arguments(scope, args_node) {
            return format!("php_rt::invoke(&{}, php_rt::named::from_array({named})).await?", expr(scope, function));
        }
        return format!("php_rt::invoke(&{}, {}).await?", expr(scope, function), vec_args(&values));
    }
    let written = file.text(function);
    let fully_qualified = written.starts_with('\\');
    let raw = written.trim_start_matches('\\');
    let namespaced = raw.contains('\\')
        || (!fully_qualified && file.function_uses.borrow().get(&raw.to_ascii_lowercase()).is_some_and(|full| full.contains('\\')));
    let name = if namespaced { String::new() } else { raw.to_ascii_lowercase() };
    match name.as_str() {
        "isset" => {
            let checks: Vec<String> = values.iter().map(|v| format!("!{v}.is_null()")).collect();
            return format!("php_rt::Value::Bool({})", if checks.is_empty() { "false".into() } else { checks.join(" && ") });
        }
        "empty" => return format!("php_rt::Value::Bool(!{}.truthy())", values.first().cloned().unwrap_or_else(|| NULL.into())),
        "func_get_args" => return "php_rt::Value::from(args.clone())".into(),
        "func_num_args" => return "php_rt::Value::Int(args.len() as i64)".into(),
        "assert" => return "php_rt::Value::Bool(true)".into(),
        "die" | "exit" => {
            let value = values.first().cloned().unwrap_or_else(|| "php_rt::Value::Int(0)".into());
            return format!(
                "{{ let __exit = {value}; if let php_rt::Value::Str(text) = &__exit {{ {}::echo(text); }} return Err(php_rt::Error::of(\"LararustExit\", if matches!(__exit, php_rt::Value::Str(_)) {{ \"0\".to_owned() }} else {{ __exit.to_php_string() }})) }}",
                file.host
            );
        }
        "get_called_class" if values.is_empty() => return "php_rt::Value::from(&*ctx.static_class)".into(),
        "get_object_vars" if values.len() == 1 => {
            return format!(
                "match php_rt::class::visible_props(&{}, ctx.class) {{ Some(v) => v, None => php_rt::builtins::get_object_vars(&[{}])? }}",
                values[0], values[0]
            );
        }
        "func_get_arg" if values.len() == 1 => {
            return format!("args.get({}.to_int() as usize).cloned().unwrap_or_default()", values[0]);
        }
        "extract" if scope.dynamic => {
            let flags = values.get(1).cloned().unwrap_or_else(|| "php_rt::Value::Int(0)".into());
            return format!(
                "__vars.extract(&{}, {flags}.to_int() == 1)?",
                values.first().cloned().unwrap_or_else(|| NULL.into())
            );
        }
        "compact" if scope.dynamic => return format!("__vars.compact(&[{}])", values.join(", ")),
        "get_defined_vars" if scope.dynamic => return "__vars.defined()".into(),
        "eval" if scope.dynamic && values.len() == 1 => {
            return format!("{}::eval(&ctx, &__vars, &{}.to_php_string()).await?", file.host, values[0]);
        }
        "once" if values.len() == 1 => {
            let position = node.start_position();
            let site = format!("{}:{}:{}", file.file_id, position.row, position.column);
            return format!("{}::once(&{}, {site:?}, {}).await?", file.host, scope.this_value(), values[0]);
        }
        "compact" => {
            let pairs: Vec<String> = nodes
                .iter()
                .filter(|n| n.kind() == "string")
                .map(|n| {
                    let name = string_literal(file, *n);
                    format!("(Some(php_rt::Value::from({name:?})), {})", scope.read(&name))
                })
                .collect();
            return format!("php_rt::Value::array([{}])", pairs.join(", "));
        }
        _ => {}
    }
    if flagged {
        if let Some(named) = named_arguments(scope, args_node) {
            let target = if REGISTRY.iter().any(|(n, _)| *n == name) { name.clone() } else { qualified_function(scope, raw, fully_qualified) };
            return format!("{}::function_named({target:?}, {named}).await?", file.host);
        }
    }
    let Some((_, kind)) = REGISTRY.iter().find(|(n, _)| *n == name) else {
        let qualified = qualified_function(scope, raw, fully_qualified);
        let bare = qualified.rsplit('\\').next().unwrap_or(&qualified).to_owned();
        if let Some(code) = ref_call(scope, &bare, &nodes, &values, |args| format!("{}::function_refs({qualified:?}, {args})", file.host)) {
            return code;
        }
        return format!("{}::function({qualified:?}, {}).await?", file.host, vec_args(&values));
    };
    let path = format!("php_rt::builtins::{name}");
    let slice = |v: &[String]| slice_args(v);
    match kind {
        Kind::Plain => format!("{path}({})?", slice(&values)),
        Kind::Async => format!("{path}({}).await?", slice(&values)),
        Kind::RefFirst | Kind::AsyncRefFirst => {
            let Some(first) = nodes.first() else {
                return file.unsupported(node, "by-reference builtin without target");
            };
            let mut pre = Vec::new();
            let mut post = Vec::new();
            let target = place(scope, *first, &mut pre, &mut post);
            post.reverse();
            let tmp = scope.tmp("r");
            let rest = scope.tmp("args");
            let rest_value = if values[1..].iter().any(|v| v.starts_with(SPREAD)) {
                vec_args(&values[1..])
            } else {
                format!("[{}]", values[1..].join(", "))
            };
            if matches!(kind, Kind::AsyncRefFirst) {
                let held = scope.tmp("held");
                format!(
                    "{{ let {rest} = {rest_value}; {} let mut {held} = std::mem::take({target}); let {tmp} = {path}(&mut {held}, &{rest}).await; *{target} = {held}; let {tmp} = {tmp}?; {} {tmp} }}",
                    joined_pre(&pre, false),
                    post.join(" ")
                )
            } else {
                format!(
                    "{{ let {rest} = {rest_value}; {} let {tmp} = {path}({target}, &{rest})?; {} {tmp} }}",
                    joined_pre(&pre, false),
                    post.join(" ")
                )
            }
        }
        Kind::OutSecond => match nodes.get(1) {
            Some(target_node) => {
                let mut pre = Vec::new();
                let mut post = Vec::new();
                let target = place(scope, *target_node, &mut pre, &mut post);
                post.reverse();
                let tmp = scope.tmp("r");
                format!("{{ {} let {tmp} = {path}({}, {target})?; {} {tmp} }}", joined_pre(&pre, false), slice(&values[..1]), post.join(" "))
            }
            None => file.unsupported(node, "output builtin without target"),
        },
        Kind::Outs(positions) => {
            let mut pre = Vec::new();
            let mut post = Vec::new();
            let mut args = values.clone();
            let slots = scope.tmp("outs");
            let mut takes = Vec::new();
            let mut puts = Vec::new();
            for (slot, position) in positions.iter().enumerate() {
                let Some(target_node) = nodes.get(*position) else { continue };
                let target = place(scope, *target_node, &mut pre, &mut post);
                takes.push(format!("{slots}[{slot}] = std::mem::take({target});"));
                puts.push(format!("*{target} = std::mem::take(&mut {slots}[{slot}]);"));
                args[*position] = NULL.into();
            }
            post.reverse();
            let tmp = scope.tmp("r");
            format!(
                "{{ {} let mut {slots} = vec![php_rt::Value::Null; {}]; {} let {tmp} = {path}({}, &mut {slots}); {} let {tmp} = {tmp}?; {} {tmp} }}",
                joined_pre(&pre, false),
                positions.len(),
                takes.join(" "),
                slice(&args),
                puts.join(" "),
                post.join(" ")
            )
        }
        Kind::Matches => match nodes.get(2) {
            Some(matches) => {
                let mut pre = Vec::new();
                let mut post = Vec::new();
                let target = place(scope, *matches, &mut pre, &mut post);
                post.reverse();
                let tmp = scope.tmp("r");
                let mut rest: Vec<String> = values[..2].to_vec();
                rest.extend(values[3..].iter().cloned());
                format!("{{ {} let {tmp} = {path}({}, Some({target}))?; {} {tmp} }}", joined_pre(&pre, false), slice(&rest), post.join(" "))
            }
            None => format!("{path}({}, None)?", slice(&values)),
        },
    }
}

fn is_place(scope: &Scope, node: Node) -> bool {
    match node.kind() {
        "variable_name" => scope.file.text(node) != "$this",
        "member_access_expression" | "subscript_expression" | "scoped_property_access_expression" => true,
        "parenthesized_expression" => inner(node).is_some_and(|n| is_place(scope, n)),
        _ => false,
    }
}

fn ref_call(scope: &Scope, method: &str, nodes: &[Node], values: &[String], call: impl Fn(&str) -> String) -> Option<String> {
    if !scope.file.ref_methods.contains(&method.to_ascii_lowercase()) {
        return None;
    }
    any_ref_call(scope, nodes, values, call)
}

fn any_ref_call(scope: &Scope, nodes: &[Node], values: &[String], call: impl Fn(&str) -> String) -> Option<String> {
    if values.iter().any(|v| v.starts_with(SPREAD))
        || values.iter().any(|v| v.starts_with(SPREAD))
        || !nodes.iter().any(|n| is_place(scope, *n))
    {
        return None;
    }
    let quiet = scope.quietly();
    let args: Vec<String> = nodes
        .iter()
        .zip(values)
        .map(|(node, value)| if is_place(scope, *node) { expr(&quiet, *node) } else { value.clone() })
        .collect();
    let result = scope.tmp("ref_result");
    let updated = scope.tmp("ref_args");
    let mask = scope.tmp("ref_mask");
    let mut writes = String::new();
    for (index, node) in nodes.iter().enumerate() {
        if is_place(scope, *node) {
            let _ = write!(
                writes,
                "if {mask}.get({index}).copied().unwrap_or(false) {{ {} }} ",
                assign_to(scope, *node, &format!("{updated}[{index}].clone()"))
            );
        }
    }
    Some(format!(
        "{{ let ({result}, {updated}, {mask}) = {}.await?; {writes}{result} }}",
        call(&format!("vec![{}]", args.join(", ")))
    ))
}

fn member_call(scope: &Scope, node: Node, nullsafe: bool) -> String {
    let file = scope.file;
    let Some(object) = node.child_by_field_name("object") else {
        return file.unsupported(node, "method call");
    };
    let args_node = node.child_by_field_name("arguments");
    let (values, nodes, _) = arguments(scope, args_node);
    let name_node = node.child_by_field_name("name");
    let static_name = name_node.filter(|n| n.kind() == "name").map(|n| file.text(n).to_owned());
    if file.text(object) == "$this"
        && let Some(name) = &static_name
        && scope.methods.contains(&name.to_ascii_lowercase())
    {
        return own_call(scope, name, args_node, &values, &nodes, Dispatch::This);
    }
    let method = match (&static_name, name_node) {
        (Some(name), _) => format!("{name:?}"),
        (None, Some(n)) => format!("&{}.to_php_string()", expr(scope, n)),
        (None, None) => "\"\"".into(),
    };
    let target = expr(scope, object);
    if let Some(named) = named_arguments(scope, args_node) {
        let tmp = scope.tmp("named_target");
        let call = format!(
            "{{ let {tmp} = {target}; let __named = php_rt::reflection::order_named(&{tmp}.object().map(|o| o.class().to_owned()).unwrap_or_default(), &{method}, {named}).await?; {tmp}.call_in(&{method}, __named, ctx.class).await? }}"
        );
        return if nullsafe {
            format!("{{ let __probe = {target}; if __probe.is_null() {{ {} }} else {call} }}", nullsafe_exit())
        } else {
            call
        };
    }
    if let Some(name) = &static_name
        && let Some(code) = ref_call(scope, name, &nodes, &values, |args| {
            format!("php_rt::class::call_method_refs(&{target}, {name:?}, {args}, ctx.class)")
        })
    {
        return code;
    }
    if static_name.is_none()
        && !nullsafe
        && let Some(code) = any_ref_call(scope, &nodes, &values, |args| {
            format!("async {{ let __target = {target}; let __method: String = ({method}).to_string(); php_rt::class::call_method_refs(&__target, &__method, {args}, ctx.class).await }}")
        })
    {
        return code;
    }
    let call = if file.text(object) == "$this" { format!(".call({method}, {})", vec_args(&values)) } else { format!(".call_in({method}, {}, ctx.class)", vec_args(&values)) };
    if nullsafe {
        let tmp = scope.tmp("o");
        format!("{{ let {tmp} = {target}; if {tmp}.is_null() {{ {} }} else {{ {tmp}{call}.await? }} }}", nullsafe_exit())
    } else {
        format!("{target}{call}.await?")
    }
}

fn member_access(scope: &Scope, node: Node, nullsafe: bool) -> String {
    let object = node.child_by_field_name("object").map(|o| expr(scope, o)).unwrap_or_else(|| NULL.into());
    let mut name_scope = scope.clone();
    name_scope.quiet = false;
    let name = property_name(&name_scope, node);
    let on_this = node.child_by_field_name("object").is_some_and(|o| scope.file.text(o) == "$this");
    let (quiet, strict) = if on_this {
        (format!(".fetch(&{name})"), format!(".fetch_strict(&{name})"))
    } else {
        (format!(".fetch_in(&{name}, ctx.class)"), format!(".fetch_strict_in(&{name}, ctx.class)"))
    };
    if nullsafe {
        let tmp = scope.tmp("o");
        format!("{{ let {tmp} = {object}; if {tmp}.is_null() {{ {} }} else {{ {tmp}{quiet}.await? }} }}", nullsafe_exit())
    } else if scope.quiet {
        format!("{object}{quiet}.await?")
    } else {
        format!("{object}{strict}.await?")
    }
}

fn resolve_class(scope: &Scope, name: &str) -> String {
    match name.to_ascii_lowercase().as_str() {
        "self" | "static" => scope.class.clone(),
        "parent" => scope.parent.clone().unwrap_or_default(),
        _ => scope.file.resolve(name),
    }
}

fn scoped_call(scope: &Scope, node: Node) -> String {
    let file = scope.file;
    let host = &file.host;
    let (Some(class), Some(name)) = (node.child_by_field_name("scope"), node.child_by_field_name("name")) else {
        return file.unsupported(node, "static call");
    };
    let args_node = node.child_by_field_name("arguments");
    let (values, nodes, _) = arguments(scope, args_node);
    let class_text = file.text(class);
    if name.kind() != "name" {
        let method = format!("&{}.to_php_string()", expr(scope, name));
        let class_value = match class_text.to_ascii_lowercase().as_str() {
            "self" => Some("Self::CLASS.to_owned()".to_owned()),
            "static" => Some("ctx.static_class.to_string()".to_owned()),
            _ if matches!(class.kind(), "name" | "qualified_name" | "relative_scope") => Some(format!("{:?}.to_owned()", resolve_class(scope, class_text))),
            "parent" => None,
            _ => Some(format!("php_rt::class::scope_name(&{}).to_string()", expr(scope, class))),
        };
        if let Some(class_value) = class_value
            && let Some(code) = any_ref_call(scope, &nodes, &values, |args| {
                format!("async {{ let __class: String = {class_value}; let __method: String = ({method}).to_string(); {host}::scoped_call_refs(&ctx, &__class, &__method, {args}).await }}")
            })
        {
            return code;
        }
        let args = vec_args(&values);
        return match class_text.to_ascii_lowercase().as_str() {
            "self" => format!("php_rt::class::call_in(&ctx, Self::CLASS, {method}, {args}).await?"),
            "static" => format!("php_rt::class::call_in(&ctx, &ctx.static_class.clone(), {method}, {args}).await?"),
            "parent" => format!("{host}::call_parent(&ctx, {:?}, {method}, {args}).await?", scope.parent.clone().unwrap_or_default()),
            _ if matches!(class.kind(), "name" | "qualified_name" | "relative_scope") => {
                format!("{host}::scoped_call(&ctx, {:?}, {method}, {args}).await?", resolve_class(scope, class_text))
            }
            _ => format!(
                "{host}::scoped_call(&ctx, &{{ let __scope = {}; match &__scope {{ php_rt::Value::Object(o) => o.class().to_owned(), other => other.to_php_string() }} }}, {method}, {args}).await?",
                expr(scope, class)
            ),
        };
    }
    let method = file.text(name);
    match class_text.to_ascii_lowercase().as_str() {
        "self" if scope.methods.contains(&method.to_ascii_lowercase()) => {
            own_call(scope, method, args_node, &values, &nodes, Dispatch::SelfScope)
        }
        "static" if scope.methods.contains(&method.to_ascii_lowercase()) => {
            own_call(scope, method, args_node, &values, &nodes, Dispatch::StaticScope)
        }
        "self" => ref_call(scope, method, &nodes, &values, |args| format!("{host}::scoped_call_refs(&ctx, Self::CLASS, {method:?}, {args})"))
            .unwrap_or_else(|| format!("{host}::scoped_call(&ctx, Self::CLASS, {method:?}, {}).await?", vec_args(&values))),
        "static" => ref_call(scope, method, &nodes, &values, |args| {
            format!("{host}::scoped_call_refs(&ctx, &ctx.static_class.clone(), {method:?}, {args})")
        })
        .unwrap_or_else(|| format!("{host}::scoped_call(&ctx, &ctx.static_class.clone(), {method:?}, {}).await?", vec_args(&values))),
        "parent" => format!(
            "{host}::call_parent(&ctx, {:?}, {method:?}, {}).await?",
            scope.parent.clone().unwrap_or_default(),
            vec_args(&values)
        ),
        _ => {
            let class = if matches!(class.kind(), "name" | "qualified_name" | "relative_scope") {
                format!("{:?}", resolve_class(scope, class_text))
            } else {
                format!("&php_rt::class::scope_name(&{})", expr(scope, class))
            };
            if host_signature(&resolve_class(scope, class_text), method).is_none()
                && let Some(named) = named_arguments(scope, args_node)
            {
                return format!(
                    "{{ let __class: String = ({class}).to_string(); let __named = php_rt::reflection::order_named(&__class, {method:?}, {named}).await?; {host}::scoped_call(&ctx, &__class, {method:?}, __named).await? }}"
                );
            }
            let ordered = match host_signature(&resolve_class(scope, class_text), method) {
                Some(params) if argument_names(scope, args_node).iter().any(Option::is_some) => {
                    reorder_named(&argument_names(scope, args_node), &values, params)
                }
                _ => values.clone(),
            };
            if ordered == values
                && let Some(code) = ref_call(scope, method, &nodes, &values, |args| format!("{host}::scoped_call_refs(&ctx, {class}, {method:?}, {args})"))
            {
                return code;
            }
            format!("{host}::scoped_call(&ctx, {class}, {method:?}, {}).await?", vec_args(&ordered))
        }
    }
}

type Signature = &'static [(&'static str, &'static str)];

fn host_signature(class: &str, method: &str) -> Option<Signature> {
    let class = class.trim_start_matches('\\');
    let method = method.to_ascii_lowercase();
    match (class, method.as_str()) {
        ("App\\Helpers\\ExtensionHelper", "addpayment") => Some(&[
            ("invoice", "php_rt::Value::Null"),
            ("gateway", "php_rt::Value::Null"),
            ("amount", "php_rt::Value::Null"),
            ("fee", "php_rt::Value::Null"),
            ("transactionId", "php_rt::Value::Null"),
            ("status", "php_rt::Value::from(\"succeeded\")"),
            ("isCreditTransaction", "php_rt::Value::Bool(false)"),
        ]),
        ("App\\Helpers\\ExtensionHelper", "addprocessingpayment" | "addfailedpayment") => Some(&[
            ("invoice", "php_rt::Value::Null"),
            ("gateway", "php_rt::Value::Null"),
            ("amount", "php_rt::Value::Null"),
            ("fee", "php_rt::Value::Null"),
            ("transactionId", "php_rt::Value::Null"),
        ]),
        ("App\\Helpers\\ExtensionHelper", "makebillingagreement") => Some(&[
            ("user", "php_rt::Value::Null"),
            ("gateway", "php_rt::Value::Null"),
            ("name", "php_rt::Value::Null"),
            ("externalReference", "php_rt::Value::Null"),
            ("type", "php_rt::Value::Null"),
            ("expiry", "php_rt::Value::Null"),
        ]),
        ("Illuminate\\Support\\Str", "password") => Some(&[
            ("length", "php_rt::Value::Int(32)"),
            ("letters", "php_rt::Value::Bool(true)"),
            ("numbers", "php_rt::Value::Bool(true)"),
            ("symbols", "php_rt::Value::Bool(true)"),
            ("spaces", "php_rt::Value::Bool(false)"),
        ]),
        _ => None,
    }
}

fn reorder_named(names: &[Option<String>], values: &[String], params: Signature) -> Vec<String> {
    let mut slots: Vec<Option<String>> = vec![None; params.len()];
    for (i, (name, value)) in names.iter().zip(values).enumerate() {
        let index = match name {
            Some(name) => params.iter().position(|(p, _)| p == name),
            None => Some(i),
        };
        if let Some(index) = index.filter(|i| *i < slots.len()) {
            slots[index] = Some(value.clone());
        }
    }
    let last = slots.iter().rposition(Option::is_some).map_or(0, |i| i + 1);
    slots[..last]
        .iter()
        .zip(params)
        .map(|(slot, (_, default))| slot.clone().unwrap_or_else(|| (*default).to_owned()))
        .collect()
}

fn function_name(scope: &Scope, node: Node, method: bool) -> String {
    let file = scope.file;
    let mut current = node.parent();
    while let Some(n) = current {
        match n.kind() {
            "anonymous_function" | "anonymous_function_creation_expression" | "arrow_function" => return "{closure}".into(),
            "method_declaration" => {
                let name = n.child_by_field_name("name").map(|x| file.text(x)).unwrap_or_default();
                return if method && !scope.class.is_empty() { format!("{}::{name}", scope.class) } else { name.to_owned() };
            }
            "function_definition" => {
                let name = n.child_by_field_name("name").map(|x| file.text(x)).unwrap_or_default();
                let namespace = file.namespace.borrow();
                return if namespace.is_empty() { name.to_owned() } else { format!("{}\\{name}", namespace.as_str()) };
            }
            _ => current = n.parent(),
        }
    }
    String::new()
}

fn class_constant(scope: &Scope, node: Node) -> String {
    let file = scope.file;
    let parts: Vec<Node> = node.named_children(&mut node.walk()).collect();
    let (Some(class), Some(name)) = (parts.first(), parts.last()) else {
        return file.unsupported(node, "class constant");
    };
    let constant = file.text(*name);
    let class_text = file.text(*class);
    let lower = class_text.to_ascii_lowercase();
    if !matches!(class.kind(), "name" | "qualified_name" | "relative_scope") {
        let value = expr(scope, *class);
        let class_name = format!("{{ let __scope = {value}; match &__scope {{ php_rt::Value::Object(o) => o.class().to_owned(), other => other.to_php_string() }} }}");
        if constant.eq_ignore_ascii_case("class") {
            return format!("php_rt::Value::from({class_name})");
        }
        return format!("{}::class_const(&{class_name}, {constant:?}).await?", file.host);
    }
    if constant.eq_ignore_ascii_case("class") {
        if lower == "static" {
            return "php_rt::Value::from(&*ctx.static_class)".into();
        }
        return format!("php_rt::Value::from({:?})", resolve_class(scope, class_text));
    }
    if lower == "self" && !scope.class.is_empty() {
        return format!("php_rt::class::class_constant(Self::CLASS, {constant:?}).await?.unwrap_or_default()");
    }
    if lower == "static" {
        return format!("php_rt::class::class_constant(&ctx.static_class.clone(), {constant:?}).await?.unwrap_or_default()");
    }
    format!("{}::class_const({:?}, {constant:?}).await?", file.host, resolve_class(scope, class_text))
}

fn object_creation(scope: &Scope, node: Node) -> String {
    let file = scope.file;
    let children: Vec<Node> = node.named_children(&mut node.walk()).collect();
    let args_node = children.iter().find(|c| c.kind() == "arguments").copied();
    let (values, _, _) = arguments(scope, args_node);
    let Some(class) = children.iter().find(|c| c.kind() != "arguments") else {
        return file.unsupported(node, "new");
    };
    if let Some(named) = named_arguments(scope, args_node)
        && class.kind() != "anonymous_class"
    {
        let class_name = match class.kind() {
            "name" | "qualified_name" => match file.text(*class).to_ascii_lowercase().as_str() {
                "self" => "Self::CLASS.to_owned()".to_owned(),
                "static" => "ctx.static_class.to_string()".to_owned(),
                _ => format!("{:?}.to_owned()", resolve_class(scope, file.text(*class))),
            },
            _ => format!("{}.to_php_string()", expr(scope, *class)),
        };
        return format!("php_rt::reflection::instantiate_named(&{class_name}, {named}).await?");
    }
    match class.kind() {
        "name" | "qualified_name" => {
            let text = file.text(*class);
            match text.to_ascii_lowercase().as_str() {
                "self" => return format!("php_rt::class::instantiate(Self::CLASS, {}).await?", vec_args(&values)),
                "static" => return format!("php_rt::class::instantiate(&ctx.static_class.clone(), {}).await?", vec_args(&values)),
                _ => {}
            }
            let fqcn = resolve_class(scope, text);
            let short = fqcn.rsplit('\\').next().unwrap_or(&fqcn);
            if short.ends_with("Exception") || short.ends_with("Error") || short == "Throwable" {
                format!("{}::new_object({fqcn:?}, {}).await?", file.host, vec_args(&values))
            } else {
                format!("{}::new_object({fqcn:?}, {}).await?", file.host, vec_args(&values))
            }
        }
        "anonymous_class" => {
            let name = file.anonymous_class(*class);
            let anon_args = class
                .named_children(&mut class.walk())
                .find(|c| c.kind() == "arguments");
            let (anon_values, _, _) = arguments(scope, anon_args);
            format!("{name}::create({}).await?", vec_args(&anon_values))
        }
        _ => format!("{}::new_object(&{}.to_php_string(), {}).await?", file.host, expr(scope, *class), vec_args(&values)),
    }
}

fn closure(scope: &Scope, node: Node) -> String {
    let file = scope.file;
    let params = node.child_by_field_name("parameters");
    let body = node.child_by_field_name("body");
    let mut param_names = BTreeSet::new();
    if let Some(params) = params {
        for p in params.named_children(&mut params.walk()) {
            if let Some(n) = p.child_by_field_name("name") {
                param_names.insert(file.text(n).trim_start_matches('$').to_owned());
            }
        }
    }
    let mut captures = BTreeSet::new();
    if node.kind() == "arrow_function" {
        if let Some(body) = body {
            if body.kind() == "variable_name" {
                captures.insert(file.text(body).trim_start_matches('$').to_owned());
            }
            free_variables(file, body, &mut captures);
        }
        captures.retain(|c| !param_names.contains(c) && scope.locals.contains(c));
    } else if let Some(uses) = node.named_children(&mut node.walk()).find(|c| c.kind() == "anonymous_function_use_clause") {
        for used in uses.named_children(&mut uses.walk()) {
            if !matches!(used.kind(), "variable_name" | "by_ref") {
                continue;
            }
            captures.insert(file.text(used).trim_start_matches(['&', ' ']).trim_start_matches('$').to_owned());
        }
    }
    let by_ref_names: BTreeSet<String> = node
        .named_children(&mut node.walk())
        .filter(|c| c.kind() == "anonymous_function_use_clause")
        .flat_map(|u| {
            u.named_children(&mut u.walk())
                .filter(|v| v.kind() == "by_ref")
                .map(|v| file.text(v).trim_start_matches(['&', ' ']).trim_start_matches('$').to_owned())
                .collect::<Vec<_>>()
        })
        .collect();
    let mut inner_scope = scope.nested_closure();
    inner_scope.dynamic = body.is_some_and(|b| super::scope::needs_dynamic(file, b));
    let mut inner_locals = BTreeSet::new();
    if let Some(body) = body {
        locals(file, body, &mut inner_locals);
    }
    inner_locals.extend(param_names.iter().cloned());
    inner_locals.extend(captures.iter().cloned());
    inner_scope.locals = inner_locals;
    let mut inner_refs = BTreeSet::new();
    if let Some(body) = body {
        super::scope::by_ref_captures(file, body, &mut inner_refs);
    }
    inner_refs.extend(captures.iter().filter(|c| scope.refs.contains(*c) || by_ref_names.contains(*c)).cloned());
    inner_scope.refs = inner_refs;
    let outer_captures: String = captures
        .iter()
        .map(|c| {
            if scope.refs.contains(c) || scope.dynamic && by_ref_names.contains(c) {
                format!("let __cap_{0} = {1}.clone(); ", super::rust_ident(c), scope.location(c))
            } else {
                format!("let __cap_{0} = {1}; ", super::rust_ident(c), scope.read(c))
            }
        })
        .collect();
    let inner_captures: String = captures
        .iter()
        .map(|c| format!("let __cap_{0} = __cap_{0}.clone(); ", super::rust_ident(c)))
        .collect();
    let rebind: String = captures
        .iter()
        .map(|c| {
            if scope.refs.contains(c) || scope.dynamic && by_ref_names.contains(c) {
                if inner_scope.dynamic {
                    format!("{}\n", inner_scope.rebind(c, &format!("__cap_{}", super::rust_ident(c))))
                } else {
                    format!("let mut __ref_{0} = __cap_{0};\n", super::rust_ident(c))
                }
            } else {
                format!("{}\n", inner_scope.declare(c, &format!("__cap_{}", super::rust_ident(c))))
            }
        })
        .collect();
    let mut declared = param_names.clone();
    declared.extend(captures.iter().cloned());
    let enclosing = function_name(scope, node, true);
    let closure_name = if enclosing.is_empty() || enclosing == "{closure}" {
        "{closure}".to_owned()
    } else {
        format!("{{closure:{enclosing}():{}}}", node.start_position().row + 1)
    };
    let prologue = format!(
        "let __frame = php_rt::frames::enter(ctx.class, {closure_name:?}, {:?}, {}, &ctx.this); {}",
        scope.file.file_id,
        node.start_position().row + 1,
        super::class::prologue_with(&inner_scope, params, body, "", &declared)
    );
    let ordered_params: Vec<(String, bool)> = params
        .map(|p| {
            p.named_children(&mut p.walk())
                .filter_map(|c| {
                    let name = c.child_by_field_name("name")?;
                    Some((file.text(name).trim_start_matches('$').to_owned(), c.child_by_field_name("reference_modifier").is_some()))
                })
                .collect()
        })
        .unwrap_or_default();
    let has_ref_params = ordered_params.iter().any(|(_, r)| *r);
    let body_code = match body {
        Some(b) if node.kind() == "arrow_function" && (b.kind() == "yield_expression" || super::scope::contains_yield(b)) => {
            let mut generator_scope = inner_scope.nested_closure();
            generator_scope.locals = inner_scope.locals.clone();
            generator_scope.refs = inner_scope.refs.clone();
            format!(
                "Ok(php_rt::Generator::create(move |__gen| async move {{\nlet _ = &ctx;\nlet _ = {};\n#[allow(unreachable_code)]\nOk(php_rt::Value::Null)\n}}))\n",
                expr(&generator_scope, b)
            )
        }
        Some(b) if node.kind() == "arrow_function" && has_ref_params => {
            let value = expr(&inner_scope, b);
            let returned: Vec<String> = ordered_params.iter().map(|(n, _)| inner_scope.read(n)).collect();
            format!("let __arrow = {value};\nOk((__arrow, vec![{}]))\n", returned.join(", "))
        }
        Some(b) if node.kind() == "arrow_function" => format!("Ok({})\n", expr(&inner_scope, b)),
        Some(b) if has_ref_params => {
            let returned: Vec<String> = ordered_params.iter().map(|(n, _)| inner_scope.read(n)).collect();
            format!(
                "let __outcome: php_rt::Result<php_rt::Value> = async {{\n{}#[allow(unreachable_code)]\nOk(php_rt::Value::Null)\n}}.await;\nOk((__outcome?, vec![{}]))\n",
                super::stmt::block_inner(&inner_scope, b, ""),
                returned.join(", ")
            )
        }
        Some(b) if super::scope::contains_yield(b) => {
            let mut generator_scope = inner_scope.nested_closure();
            generator_scope.locals = inner_scope.locals.clone();
            generator_scope.refs = inner_scope.refs.clone();
            generator_scope.dynamic = inner_scope.dynamic;
            format!(
                "Ok(php_rt::Generator::create(move |__gen| async move {{\nlet _ = &ctx;\n{}#[allow(unreachable_code)]\nOk(php_rt::Value::Null)\n}}))\n",
                super::stmt::block_inner(&generator_scope, b, "")
            )
        }
        Some(b) => format!(
            "{}#[allow(unreachable_code)]\nOk(php_rt::Value::Null)\n",
            super::stmt::block_inner(&inner_scope, b, "")
        ),
        None => "Ok(php_rt::Value::Null)\n".into(),
    };
    let constructor = if has_ref_params { "closure_ref_ctx" } else { "closure_ctx" };
    let is_static = node.child_by_field_name("static_modifier").is_some()
        || node.named_children(&mut node.walk()).any(|c| c.kind() == "static_modifier");
    let bound = if is_static {
        "php_rt::Ctx { this: php_rt::Value::Null, class: ctx.class, static_class: ctx.static_class.clone() }".to_owned()
    } else {
        scope.arc()
    };
    let vars = if inner_scope.dynamic { "let __vars = php_rt::VarTable::new();\n" } else { "" };
    let signature = closure_signature(&inner_scope, node);
    format!(
        "{{ {outer_captures}php_rt::Value::{constructor}({bound}, {is_static}, move |ctx: php_rt::Ctx, args: Vec<php_rt::Value>| {{ {inner_captures}async move {{\nlet _ = &ctx;\n{vars}{rebind}{prologue}{body_code}}} }}){signature} }}"
    )
}

fn closure_signature(scope: &Scope, node: Node) -> String {
    let file = scope.file;
    let (params, default_arms) = super::class::param_meta(scope, node.child_by_field_name("parameters"));
    let return_type = node.child_by_field_name("return_type").map(|t| super::class::resolve_type(scope, file.text(t)));
    if params.is_empty() && return_type.is_none() {
        return String::new();
    }
    let mut out = format!(".with_signature(&[{}], {return_type:?})", params.join(", "));
    if !default_arms.lines().all(|arm| arm.trim_end().ends_with("=> php_rt::Value::Null,")) {
        let _ = write!(
            out,
            ".with_defaults(move |ctx: php_rt::Ctx, __index: usize| async move {{ let _ = &ctx; let __default: php_rt::Result<php_rt::Value> = Ok(match __index {{\n{default_arms}_ => php_rt::Value::Null }}); __default }})"
        );
    }
    out
}

fn match_expression(scope: &Scope, node: Node) -> String {
    let file = scope.file;
    let subject = node.child_by_field_name("condition").map(|c| expr(scope, c)).unwrap_or_else(|| NULL.into());
    let tmp = scope.tmp("m");
    let mut out = format!("{{ let {tmp} = {subject}; ");
    let mut default = format!(
        "return Err(php_rt::Error::of(\"UnhandledMatchError\", format!(\"Unhandled match case {{}}\", {tmp}.to_json())))"
    );
    let mut first = true;
    if let Some(block) = node.child_by_field_name("body") {
        for arm in block.named_children(&mut block.walk()) {
            let result = arm
                .child_by_field_name("return_expression")
                .map(|r| expr(scope, r))
                .unwrap_or_else(|| NULL.into());
            match arm.kind() {
                "match_conditional_expression" => {
                    let conditions: Vec<String> = arm
                        .child_by_field_name("conditional_expressions")
                        .map(|list| {
                            list.named_children(&mut list.walk())
                                .map(|c| format!("{tmp}.strict_eq(&{})", expr(scope, c)))
                                .collect()
                        })
                        .unwrap_or_default();
                    let keyword = if first { "if" } else { "else if" };
                    let _ = write!(out, "{keyword} {} {{ {result} }} ", conditions.join(" || "));
                    first = false;
                }
                "match_default_expression" => default = result,
                "comment" => {}
                other => {
                    file.unsupported(arm, &format!("match arm {other}"));
                }
            }
        }
    }
    if first {
        let _ = write!(out, "{{ {default} }} }}");
    } else {
        let _ = write!(out, "else {{ {default} }} }}");
    }
    out
}

fn constant(scope: &Scope, name: &str) -> String {
    let bare = name.trim_start_matches('\\');
    match bare.to_ascii_uppercase().as_str() {
        "PHP_EOL" => "php_rt::Value::from(\"\\n\")".into(),
        "PHP_INT_MAX" => "php_rt::Value::Int(i64::MAX)".into(),
        "PHP_INT_MIN" => "php_rt::Value::Int(i64::MIN)".into(),
        "PHP_INT_SIZE" => "php_rt::Value::Int(8)".into(),
        "PHP_FLOAT_EPSILON" => "php_rt::Value::Float(f64::EPSILON)".into(),
        "M_PI" => "php_rt::Value::Float(std::f64::consts::PI)".into(),
        "NAN" => "php_rt::Value::Float(f64::NAN)".into(),
        "INF" => "php_rt::Value::Float(f64::INFINITY)".into(),
        "TRUE" => "php_rt::Value::Bool(true)".into(),
        "FALSE" => "php_rt::Value::Bool(false)".into(),
        "NULL" => NULL.into(),
        upper => match php_rt::constant(upper) {
            Some(value) => format!("php_rt::Value::Int({value})"),
            None => {
                let namespace = scope.file.namespace.borrow().clone();
                let lookup = if name.starts_with('\\') || name.contains('\\') || namespace.is_empty() {
                    bare.to_owned()
                } else {
                    format!("{namespace}\\{bare}")
                };
                format!("{}::constant({lookup:?})", scope.file.host)
            }
        },
    }
}


fn static_path(scope: &Scope, node: Node) -> Option<String> {
    let file = scope.file;
    match node.kind() {
        "string" | "encapsed_string" => Some(string_literal(file, node)),
        "name" if file.text(node) == "__DIR__" => {
            let dir = std::path::Path::new(&file.file_id).parent().map(|p| p.display().to_string()).unwrap_or_default();
            Some(dir)
        }
        "parenthesized_expression" => static_path(scope, inner(node)?),
        "function_call_expression" => {
            let name = file.text(node.child_by_field_name("function")?).trim_start_matches('\\').to_ascii_lowercase();
            let prefix = match name.as_str() {
                "base_path" => "",
                "app_path" => "app/",
                "database_path" => "database/",
                "resource_path" => "resources/",
                "config_path" => "config/",
                "public_path" => "public/",
                _ => return None,
            };
            let args = node.child_by_field_name("arguments")?;
            let argument = args.named_children(&mut args.walk()).find(|a| a.kind() == "argument");
            let rest = match argument {
                Some(a) => static_path(scope, a.named_child(0)?)?,
                None => String::new(),
            };
            Some(format!("{prefix}{}", rest.trim_start_matches('/')))
        }
        "binary_expression" if node.child_by_field_name("operator").is_some_and(|o| file.text(o) == ".") => {
            let left = static_path(scope, node.child_by_field_name("left")?)?;
            let right = static_path(scope, node.child_by_field_name("right")?)?;
            Some(format!("{left}{right}"))
        }
        _ => None,
    }
}

fn normalize_path(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

fn require(scope: &Scope, node: Node) -> String {
    let file = scope.file;
    let Some(target) = inner(node).and_then(|t| static_path(scope, t)) else {
        let path = inner(node).map(|t| expr(scope, t)).unwrap_or_else(|| NULL.into());
        let once = matches!(node.kind(), "require_once_expression" | "include_once_expression");
        let function = if once { "require_once_in" } else { "require_file_in" };
        let vars = if scope.dynamic { "&__vars" } else { "&php_rt::VarTable::new()" };
        return format!("{}::{function}(&ctx, {vars}, &{path}.to_php_string()).await?", file.host);
    };
    let path = normalize_path(&target);
    let once = matches!(node.kind(), "require_once_expression" | "include_once_expression");
    if file.runtime_requires || scope.dynamic {
        let function = if once { "require_once_in" } else { "require_file_in" };
        let vars = if scope.dynamic { "&__vars" } else { "&php_rt::VarTable::new()" };
        return format!("{}::{function}(&ctx, {vars}, {path:?}).await?", file.host);
    }
    format!("file_{}(vec![]).await?", super::rust_ident(&path))
}

fn location_of(scope: &Scope, node: Node) -> Option<String> {
    let file = scope.file;
    match node.kind() {
        "variable_name" if file.text(node) != "$this" => Some(scope.location(file.text(node))).map(|l| format!("{l}.clone()")),
        "subscript_expression" => {
            let parts: Vec<Node> = node.named_children(&mut node.walk()).collect();
            let base = location_of(scope, *parts.first()?)?;
            Some(match parts.get(1) {
                Some(key) => format!("{base}.child({})", expr(scope, *key)),
                None => format!("{base}.append()?"),
            })
        }
        "member_access_expression" => {
            let object = expr(scope, node.child_by_field_name("object")?);
            let name = property_name(scope, node);
            Some(format!("php_rt::Location::prop(&{object}, &{name})?"))
        }
        "scoped_property_access_expression" => {
            let (class, name) = static_target(scope, node);
            Some(format!("php_rt::Location::cell({}::static_prop_cell({class}, {name}).await?)", file.host))
        }
        "parenthesized_expression" => location_of(scope, inner(node)?),
        _ => None,
    }
}

fn reference_assignment(scope: &Scope, node: Node) -> String {
    let file = scope.file;
    let (Some(left), Some(right)) = (node.child_by_field_name("left"), node.child_by_field_name("right")) else {
        return file.unsupported(node, "reference assignment");
    };
    if left.kind() != "variable_name" {
        let tmp = scope.tmp("r");
        return format!("{{ let {tmp} = {}; {} {tmp} }}", expr(scope, right), assign_to(scope, left, &format!("{tmp}.clone()")));
    }
    let target = location_of(scope, right).unwrap_or_else(|| format!("php_rt::Location::new({})", expr(scope, right)));
    let name = file.text(left);
    format!("{{ {} {} }}", scope.rebind(name, &target), scope.read(name))
}

fn is_first_class(node: Node) -> bool {
    node.child_by_field_name("arguments").is_some_and(|args| {
        let children: Vec<Node> = args.named_children(&mut args.walk()).collect();
        children.len() == 1 && children[0].kind() == "variadic_placeholder"
    })
}

fn first_class(scope: &Scope, node: Node) -> String {
    let file = scope.file;
    let host = &file.host;
    let target = scope.tmp("target");
    let origin;
    let (setup, call) = match node.kind() {
        "function_call_expression" => {
            let Some(function) = node.child_by_field_name("function") else {
                return file.unsupported(node, "first-class callable");
            };
            if matches!(function.kind(), "name" | "qualified_name") {
                let written = file.text(function);
                let bare = written.trim_start_matches('\\').to_owned();
                let namespace = file.namespace.borrow().clone();
                let raw = match file.function_uses.borrow().get(&bare.to_ascii_lowercase()) {
                    Some(full) if !written.starts_with('\\') => full.clone(),
                    _ if written.starts_with('\\') || bare.contains('\\') || namespace.is_empty() => bare.clone(),
                    _ if REGISTRY.iter().any(|(n, _)| n.eq_ignore_ascii_case(&bare)) => bare.clone(),
                    _ => format!("{namespace}\\{bare}"),
                };
                origin = format!("php_rt::Value::from({raw:?})");
                (String::new(), format!("{host}::function({raw:?}, args).await"))
            } else {
                origin = target.clone();
                (format!("let {target} = {};", expr(scope, function)), format!("php_rt::invoke(&{target}, args).await"))
            }
        }
        "scoped_call_expression" => {
            let (Some(class), Some(name)) = (node.child_by_field_name("scope"), node.child_by_field_name("name")) else {
                return file.unsupported(node, "first-class callable");
            };
            let class_expr = match file.text(class).to_ascii_lowercase().as_str() {
                "static" => "ctx.static_class.to_string()".to_owned(),
                _ => format!("{:?}.to_owned()", resolve_class(scope, file.text(class))),
            };
            origin = format!("php_rt::Value::from(format!(\"{{}}::{}\", {target}))", file.text(name));
            (
                format!("let {target} = {class_expr};"),
                format!("{host}::scoped_call(&ctx, &{target}, {:?}, args).await", file.text(name)),
            )
        }
        _ => {
            let (Some(object), Some(name)) = (node.child_by_field_name("object"), node.child_by_field_name("name")) else {
                return file.unsupported(node, "first-class callable");
            };
            origin = format!("php_rt::Value::from(vec![{target}.clone(), php_rt::Value::from({:?})])", file.text(name));
            (
                format!("let {target} = {};", expr(scope, object)),
                format!("{target}.call({:?}, args).await", file.text(name)),
            )
        }
    };
    let rebind = if setup.is_empty() { String::new() } else { format!("let {target} = {target}.clone(); ") };
    let origin = if origin == target { format!("{target}.clone()") } else { origin };
    format!(
        "{{ {setup} let __origin = {origin}; php_rt::Value::closure_ctx(ctx.clone(), false, move |ctx: php_rt::Ctx, args: Vec<php_rt::Value>| {{ let _ = &ctx; {rebind}async move {{ {call} }} }}).with_origin(__origin) }}"
    )
}

pub fn dynamic_name(scope: &Scope, node: Node) -> String {
    match inner(node) {
        Some(inner) => format!("{}.to_php_string()", expr(scope, inner)),
        None => "String::new()".into(),
    }
}
