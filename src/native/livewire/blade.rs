use super::super::ast::{Arg, Expr};
use super::super::lower::Gap;
use super::super::views::blade::Token;
use super::super::views::convert::{Converter, Cursor};
use super::super::views::expr::{parse, string};

pub const LINKS: &str = "__links";

pub fn handles(name: &str) -> bool {
    matches!(
        name,
        "island" | "this" | "entangle" | "script" | "endscript" | "assets" | "endassets" | "once" | "endonce"
    )
}

pub fn directive(conv: &mut Converter, c: &mut Cursor, name: &str, args: Option<&str>) -> Result<String, Gap> {
    match name {
        "this" => Ok("window.Livewire.find('{{ livewire.id }}')".into()),
        "entangle" => match parse(args.unwrap_or_default())? {
            Expr::Str(property) => Ok(format!("window.Livewire.find('{{{{ livewire.id }}}}').entangle('{}')", property.replace('\'', "\\'"))),
            Expr::Method(attrs, wire, wargs) if wire == "wire" && matches!(&*attrs, Expr::Var(v) if v == "attributes") => {
                let [Arg { value: Expr::Str(name), .. }] = wargs.as_slice() else { return Err(Gap::Unsupported("@entangle of a computed wire directive".into())) };
                let directive = format!("attrs.wire({})", string(name));
                Ok(format!("window.Livewire.find('{{{{ livewire.id }}}}').entangle('{{{{ {directive}.value }}}}'){{{{ \".live\" if \"live\" in {directive}.modifiers else \"\" }}}}"))
            }
            _ => Err(Gap::Unsupported("@entangle of a computed property name".into())),
        },
        "island" => {
            let args = call_args(args.unwrap_or_default())?;
            match args.first().map(|a| &a.value) {
                Some(Expr::Str(name)) if name == LINKS => links(conv, &args[1..]),
                _ => Err(Gap::Unsupported("@island".into())),
            }
        }
        "script" if conv.env.lowerer.is_some() => Ok(format!("{{% set livewire_script_key = {} %}}{{% set livewire_script %}}", string(&block_key(conv, c)))),
        "endscript" if conv.env.lowerer.is_some() => Ok("{% endset %}{{ livewire.script(livewire_script_key, livewire_script) }}".into()),
        "once" if conv.env.lowerer.is_some() => Ok(format!("{{% if livewire.once({}) %}}", string(&block_key(conv, c)))),
        "endonce" if conv.env.lowerer.is_some() => Ok("{% endif %}".into()),
        "once" => Err(Gap::Unsupported("@once outside a Livewire view".into())),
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
        other => Err(Gap::Unsupported(format!("unbalanced @{other}"))),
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

fn block_key(conv: &Converter, c: &Cursor) -> String {
    format!("{}-{}", conv.stack.last().map_or("", String::as_str), c.i)
}
