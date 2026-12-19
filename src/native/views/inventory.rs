use std::collections::BTreeMap;

use super::super::ast::{self, Expr};
use super::blade::{self, AttrValue, Piece, Token};
use super::discover::Discovered;
use super::expr;

#[derive(Debug, Default)]
pub struct Inventory {
    pub kinds: BTreeMap<String, usize>,
    pub directives: BTreeMap<String, usize>,
    pub helpers: BTreeMap<String, usize>,
    pub components: BTreeMap<String, usize>,
    pub echoes: (usize, usize),
}

pub fn inventory(found: &Discovered, notifications: usize) -> Inventory {
    let mut inv = Inventory::default();
    for (view, kind) in &found.kinds {
        *inv.kinds.entry(kind.clone()).or_default() += 1;
        let Some(source) = found.lib.source(view) else { continue };
        for token in blade::lex(&source) {
            match token {
                Token::Directive(name, args) => {
                    *inv.directives.entry(format!("@{name}")).or_default() += 1;
                    if let Some(args) = args {
                        let subject = match name.as_str() {
                            "foreach" | "forelse" => args.split(" as ").next().unwrap_or_default().to_owned(),
                            "php" => format!("(function () {{ {args}; }})"),
                            _ => format!("f({args})"),
                        };
                        count_php(&subject, &mut inv.helpers);
                    }
                }
                Token::Echo(php) => {
                    inv.echoes.0 += 1;
                    count_php(&php, &mut inv.helpers);
                }
                Token::Raw(php) => {
                    inv.echoes.1 += 1;
                    count_php(&php, &mut inv.helpers);
                }
                Token::Php(code) => {
                    *inv.directives.entry("@php".into()).or_default() += 1;
                    count_php(&format!("(function () {{ {code} }})"), &mut inv.helpers);
                }
                Token::Open(name, attrs) | Token::SelfClosing(name, attrs) => {
                    *inv.components.entry(format!("<x-{name}>")).or_default() += 1;
                    for attr in attrs {
                        match attr.value {
                            AttrValue::Bound(php) | AttrValue::Spread(php) => count_php(&php, &mut inv.helpers),
                            AttrValue::Text(pieces) => {
                                for piece in pieces {
                                    if let Piece::Echo(php) = piece {
                                        count_php(&php, &mut inv.helpers);
                                    }
                                }
                            }
                            AttrValue::Bare => {}
                        }
                    }
                }
                Token::Livewire(tag) => {
                    let name = tag.trim_start_matches('<').split(|c: char| c.is_whitespace() || c == '/' || c == '>').next().unwrap_or_default().to_owned();
                    *inv.components.entry(format!("<{name}>")).or_default() += 1;
                }
                _ => {}
            }
        }
    }
    *inv.kinds.entry("stored notification template (DB)".into()).or_default() += notifications;
    inv
}

fn count_php(php: &str, out: &mut BTreeMap<String, usize>) {
    let Ok(e) = expr::parse(php) else {
        *out.entry("(unparsable PHP)".into()).or_default() += 1;
        return;
    };
    match &e {
        Expr::Call(name, args) if name == "f" && php.starts_with("f(") => args.iter().for_each(|a| walk(&a.value, out)),
        _ => walk(&e, out),
    }
}

fn walk(e: &Expr, out: &mut BTreeMap<String, usize>) {
    let mut bump = |k: String| *out.entry(k).or_default() += 1;
    match e {
        Expr::Call(name, args) => {
            bump(format!("{name}()"));
            args.iter().for_each(|a| walk(&a.value, out));
        }
        Expr::Static(class, name, args) => {
            bump(format!("{}::{name}()", class.rsplit('\\').next().unwrap_or(class)));
            args.iter().for_each(|a| walk(&a.value, out));
        }
        Expr::Method(recv, name, args) => {
            bump(format!("->{name}()"));
            walk(recv, out);
            args.iter().for_each(|a| walk(&a.value, out));
        }
        Expr::Prop(recv, _, _) | Expr::Unary(_, recv) | Expr::Cast(_, recv) | Expr::Index(recv, None) => walk(recv, out),
        Expr::Index(a, Some(b)) | Expr::Binary(_, a, b) | Expr::Assign(a, b) | Expr::AssignOp(_, a, b) => {
            if let Expr::Binary(op, _, _) = e
                && op == "??"
            {
                bump("?? (null coalescing)".into());
            }
            walk(a, out);
            walk(b, out);
        }
        Expr::Ternary(c, t, o) => {
            bump("?: (ternary)".into());
            walk(c, out);
            if let Some(t) = t {
                walk(t, out);
            }
            walk(o, out);
        }
        Expr::Array(items) => items.iter().for_each(|(k, v)| {
            if let Some(k) = k {
                walk(k, out);
            }
            walk(v, out);
        }),
        Expr::Interp(parts) => parts.iter().for_each(|p| {
            if let ast::Part::Expr(e) = p {
                walk(e, out);
            }
        }),
        Expr::New(class, args) => {
            bump(format!("new {class}"));
            args.iter().for_each(|a| walk(&a.value, out));
        }
        Expr::Closure(c) => {
            if let ast::Body::Block(stmts) = &c.body {
                for s in stmts {
                    if let ast::Stmt::Expr(e) | ast::Stmt::Return(Some(e)) = s {
                        walk(e, out);
                    }
                }
            }
        }
        _ => {}
    }
}
