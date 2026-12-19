use super::super::ast::{Arg, Expr};
use super::super::lower::Gap;
use super::super::views::blade::{self, AttrValue, Piece, Token};
use super::super::views::convert::{Converter, Cursor};
use super::super::views::expr::{parse, string};

pub const LINKS: &str = "__links";

pub fn handles(name: &str) -> bool {
    matches!(
        name,
        "livewire" | "livewirestyles" | "livewirescripts" | "livewirescriptconfig" | "this" | "entangle" | "script" | "endscript" | "assets" | "endassets" | "once" | "endonce"
    )
}

pub fn directive(conv: &mut Converter, c: &mut Cursor, name: &str, args: Option<&str>) -> Result<String, Gap> {
    match name {
        "livewirestyles" => Ok("{{ livewire_styles() }}".into()),
        "livewirescriptconfig" => Ok("{{ livewire_script_config() }}".into()),
        "livewirescripts" => Ok("{{ livewire_scripts() }}".into()),
        "this" => Ok("window.Livewire.find('{{ livewire.id }}')".into()),
        "entangle" => match parse(args.unwrap_or_default())? {
            Expr::Str(property) => Ok(format!("window.Livewire.find('{{{{ livewire.id }}}}').entangle('{}')", property.replace('\'', "\\'"))),
            _ => Err(Gap::Unsupported("@entangle of a computed property name".into())),
        },
        "livewire" => {
            let args = call_args(args.unwrap_or_default())?;
            match args.first().map(|a| &a.value) {
                Some(Expr::Str(name)) if name == LINKS => links(conv, &args[1..]),
                Some(Expr::Str(name)) => {
                    let params = match args.get(1).map(|a| &a.value) {
                        None => Vec::new(),
                        Some(Expr::Array(items)) => {
                            let mut out = Vec::new();
                            for (k, v) in items {
                                let Some(Expr::Str(k)) = k else { return Err(Gap::Unsupported("@livewire parameters without string keys".into())) };
                                out.push((k.clone(), conv.env.expr(v)?.code));
                            }
                            out
                        }
                        Some(_) => return Err(Gap::Unsupported("@livewire with computed parameters".into())),
                    };
                    let key = match args.get(2).map(|a| &a.value) {
                        None => None,
                        Some(Expr::Call(f, inner)) if f == "key" && inner.len() == 1 => Some(conv.env.expr(&inner[0].value)?.code),
                        Some(other) => Some(conv.env.expr(other)?.code),
                    };
                    Ok(mount(name, &params, key))
                }
                _ => Err(Gap::Unsupported("@livewire of a computed component name".into())),
            }
        }
        "script" | "assets" => {
            let end = format!("end{name}");
            while let Some(token) = c.toks.get(c.i) {
                c.i += 1;
                if matches!(token, Token::Directive(n, _) if *n == end) {
                    return Ok(format!("{{{{ livewire_unsupported(\"@{name}\") }}}}"));
                }
            }
            Err(Gap::Unsupported(format!("@{name} without @{end}")))
        }
        "once" => Err(Gap::Unsupported("@once inside a Livewire view".into())),
        other => Err(Gap::Unsupported(format!("unbalanced @{other}"))),
    }
}

pub fn tag(conv: &mut Converter, tag: &str) -> Result<String, Gap> {
    let as_component = tag.replacen("<livewire:", "<x-", 1);
    let (name, attrs) = match blade::lex(&as_component).into_iter().next() {
        Some(Token::SelfClosing(name, attrs)) | Some(Token::Open(name, attrs)) => (name, attrs),
        _ => return Err(Gap::Unsupported(format!("Livewire tag {tag}"))),
    };
    let mut params = Vec::new();
    let mut key = None;
    for attr in attrs {
        let value = match &attr.value {
            AttrValue::Bare => "true".to_owned(),
            AttrValue::Bound(php) => conv.env.php(php)?.code,
            AttrValue::Text(pieces) => match pieces.as_slice() {
                [] => string(""),
                [Piece::Text(t)] => string(t),
                _ => return Err(Gap::Unsupported(format!("echo inside the attribute {} of <livewire:{name}>", attr.name))),
            },
            AttrValue::Spread(_) => return Err(Gap::Unsupported(format!("attribute spread on <livewire:{name}>"))),
        };
        match attr.name.as_str() {
            "wire:key" | "key" => key = Some(value),
            "lazy" | "defer" => return Err(Gap::Unsupported(format!("lazy <livewire:{name}>, which the runtime cannot defer"))),
            other if other.starts_with("wire:") || other.starts_with('@') || other.starts_with("x-") => {
                return Err(Gap::Unsupported(format!("{other} on <livewire:{name}>")));
            }
            other => params.push((camel(other), value)),
        }
    }
    Ok(mount(&name, &params, key))
}

fn mount(name: &str, params: &[(String, String)], key: Option<String>) -> String {
    let map: Vec<String> = params.iter().map(|(k, v)| format!("{}: {v}", string(k))).collect();
    match key {
        Some(key) => format!("{{{{ livewire.mount({}, {{{}}}, {key}) }}}}", string(name), map.join(", ")),
        None => format!("{{{{ livewire.mount({}, {{{}}}) }}}}", string(name), map.join(", ")),
    }
}

fn links(conv: &mut Converter, args: &[Arg]) -> Result<String, Gap> {
    let Some(Expr::Var(var)) = args.first().map(|a| &a.value) else { return Err(Gap::Unsupported("->links() on an expression".into())) };
    let links = super::view::links_var(var);
    let scope = std::collections::BTreeMap::from([("paginator".to_owned(), super::super::views::context::T::Mixed)]);
    let saved = std::mem::replace(&mut conv.env.scopes, vec![scope]);
    let mixed = std::mem::replace(&mut conv.env.mixed_vars, true);
    let result = conv.view(super::view::PAGINATION);
    conv.env.scopes = saved;
    conv.env.mixed_vars = mixed;
    result?;
    Ok(format!("{{% with paginator = {links} %}}{{% include {} %}}{{% endwith %}}", string(super::view::PAGINATION)))
}

fn call_args(args: &str) -> Result<Vec<Arg>, Gap> {
    match parse(&format!("f({args})"))? {
        Expr::Call(_, args) => Ok(args),
        _ => Err(Gap::Unsupported(format!("arguments `{args}`"))),
    }
}

fn camel(name: &str) -> String {
    let mut out = String::new();
    let mut upper = false;
    for c in name.chars() {
        if c == '-' {
            upper = true;
        } else if upper {
            out.extend(c.to_uppercase());
            upper = false;
        } else {
            out.push(c);
        }
    }
    out
}
