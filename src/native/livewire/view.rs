use std::collections::{BTreeMap, BTreeSet};

use super::super::lower::Gap;
use super::super::schema::Schema;
use super::super::views::blade::balanced;
use super::super::views::component::Library;
use super::super::views::context::{self, Source, T};
use super::super::views::expr::{Facts, Sigs};

pub const PAGINATION: &str = "components.pagination";
pub const PREFIX: &str = "livewire.";
const OPEN_MARK: &str = "<!--[if BLOCK]><![endif]-->";
const CLOSE_MARK: &str = "<!--[if ENDBLOCK]><![endif]-->";
const OPENINGS: &[&str] = &["if", "unless", "error", "isset", "auth", "guest", "switch", "foreach", "forelse", "while", "for"];
const CLOSINGS: &[&str] = &["endif", "endunless", "enderror", "endisset", "endempty", "endauth", "endguest", "endswitch", "endforeach", "endforelse", "endwhile", "endfor"];

pub fn links_var(var: &str) -> String {
    format!("{}_links", crate::naming::snake(var))
}

pub struct Root {
    pub php: String,
    pub ty: T,
    pub arg: String,
}

pub struct Converted {
    pub ambient: context::Tree,
    pub outputs: BTreeMap<String, String>,
    pub code: String,
    pub call: String,
    pub view: String,
}

pub struct Views<'a> {
    pub lib: &'a Library,
    pub marked: BTreeMap<String, String>,
    pub schema: &'a Schema,
    pub sigs: &'a Sigs,
    pub facts: &'a Facts,
}

impl<'a> Views<'a> {
    pub fn new(lib: &'a Library, schema: &'a Schema, sigs: &'a Sigs, facts: &'a Facts) -> Self {
        let mut marked = BTreeMap::new();
        for view in lib.files.keys().chain(lib.sources.keys()) {
            if let Some(source) = lib.source(view) {
                let source = if view == PAGINATION { pagination(&source) } else { breadcrumbs(&source) };
                marked.insert(view.clone(), markers(&source));
            }
        }
        Views { lib, marked, schema, sigs, facts }
    }

    pub fn binds(&self, view: &str, property: &str) -> bool {
        let pattern = format!(r#"wire:model(\.[\w.-]+)?="{}""#, regex::escape(property));
        self.marked.get(view).is_some_and(|source| regex::Regex::new(&pattern).is_ok_and(|r| r.is_match(source)))
    }

    pub fn binds_checkbox(&self, view: &str, property: &str) -> bool {
        let model = format!(r#"wire:model(\.[\w.-]+)?="{}""#, regex::escape(property));
        let patterns = [format!(r"<x-form\.checkbox\b[^>]*{model}"), format!(r#"<input\b[^>]*type="checkbox"[^>]*{model}"#), format!(r#"<input\b[^>]*{model}[^>]*type="checkbox""#)];
        self.marked.get(view).is_some_and(|source| patterns.iter().any(|p| regex::Regex::new(p).is_ok_and(|r| r.is_match(source))))
    }

    pub fn uses_cart_items(&self, view: &str) -> bool {
        self.marked.get(view).is_some_and(|source| source.contains("Cart::items()"))
    }

    pub fn convert(&self, view: &str, roots: &[Root], this_names: &BTreeSet<String>, paginated: &BTreeSet<String>, lowerer: Option<super::super::views::expr::Lowerer<'_>>) -> Result<Converted, Gap> {
        let source = self.marked.get(view).ok_or_else(|| Gap::Unbound(format!("view {view}")))?;
        let source = component_source(source, this_names, paginated);
        let mut sources = self.marked.clone();
        sources.insert(view.to_owned(), source);
        let lib = Library { files: self.lib.files.clone(), sources, jinja: self.lib.jinja.clone(), classes: self.lib.classes.clone() };
        let typed: BTreeMap<String, T> = roots.iter().map(|r| (crate::naming::snake(&r.php), r.ty.clone())).collect();
        let closure = super::super::views::convert_lowered(&lib, self.schema, self.sigs, &[view.to_owned()], &typed, &BTreeSet::new(), BTreeMap::new(), false, self.facts, lowerer)?;
        let name = format!("{PREFIX}{view}");
        let emitted = context::emit(&name, &closure.tree, self.schema)?;
        let mut args = Vec::new();
        let mut needs_user = false;
        for (key, &id) in &closure.tree.roots {
            let node = &closure.tree.nodes[id];
            if !closure.tree.used.contains(key) && !matches!(node.source, Source::Settings) {
                continue;
            }
            if matches!(node.source, Source::Fixed | Source::Settings | Source::Ambient) {
                continue;
            }
            if let Source::Lowered(code, _) = &node.source {
                let records = matches!(&node.ty, super::super::views::context::T::List(inner) if matches!(**inner, super::super::views::context::T::Model(..)));
                args.push(if records { format!("&{code}") } else { code.clone() });
                continue;
            }
            needs_user |= uses_user(&closure.tree, id);
            let root = roots.iter().find(|r| crate::naming::snake(&r.php) == *key).ok_or_else(|| Gap::Untyped(format!("${key}")))?;
            args.push(root.arg.clone());
        }
        if (needs_user || emitted.needs_user) && !emitted.params.iter().any(|k| k == "auth_user") {
            args.push("auth_user".into());
        }
        if emitted.needs_session {
            args.push("session".into());
        }
        let outputs = closure.outputs.into_iter().map(|(v, text)| (format!("{PREFIX}{v}"), prefix_includes(&text))).collect();
        let call = format!("{}::load({}).await?", context::struct_name(&name), args.join(", "));
        Ok(Converted { ambient: ambient_of(&closure.tree), outputs, code: emitted.code, call, view: name })
    }
}

impl Views<'_> {
    pub fn page(&self) -> Result<Converted, Gap> {
        let name = "livewire_page";
        let mut sources = self.lib.sources.clone();
        sources.insert(name.to_owned(), "@include('layouts.app', ['slot' => $slot, 'title' => $title, 'sidebar' => $sidebar, 'description' => null, 'image' => $image])".to_owned());
        let lib = Library { files: self.lib.files.clone(), sources, jinja: self.lib.jinja.clone(), classes: self.lib.classes.clone() };
        let roots = BTreeMap::from([
            ("slot".to_owned(), T::Html),
            ("title".to_owned(), T::Opt(Box::new(T::Str))),
            ("sidebar".to_owned(), T::Bool),
            ("image".to_owned(), T::Opt(Box::new(T::Str))),
        ]);
        let closure = super::super::views::convert_root(&lib, self.schema, self.sigs, &[name.to_owned()], &roots, &BTreeSet::new(), BTreeMap::new(), false, self.facts)?;
        let emitted = context::emit(name, &closure.tree, self.schema)?;
        let mut args = Vec::new();
        for (key, &id) in &closure.tree.roots {
            let node = &closure.tree.nodes[id];
            if matches!(node.source, Source::Fixed | Source::Settings | Source::Ambient) || !closure.tree.used.contains(key) {
                continue;
            }
            args.push(match key.as_str() {
                "slot" => "String::new()".to_owned(),
                "title" => "layout.title.clone()".to_owned(),
                "sidebar" => "layout.sidebar".to_owned(),
                "image" => "layout.image.clone()".to_owned(),
                other => return Err(Gap::Untyped(format!("layout root ${other}"))),
            });
        }
        if emitted.code.contains("auth_user: Option<&crate::models::User>") {
            args.push("auth_user".into());
        }
        Ok(Converted { ambient: ambient_of(&closure.tree), outputs: closure.outputs, code: emitted.code, call: format!("{}::load({}).await?", context::struct_name(name), args.join(", ")), view: name.to_owned() })
    }
}

fn ambient_of(tree: &context::Tree) -> context::Tree {
    let mut out = context::Tree::default();
    if let Some(&id) = tree.roots.get("ambient") {
        context::merge(tree, id, &mut out, None, "ambient");
    }
    out
}

fn uses_user(tree: &context::Tree, id: usize) -> bool {
    tree.nodes[id].children.values().any(|&c| match &tree.nodes[c].source {
        Source::Accessor(sig, _) => sig.ambient,
        _ => uses_user(tree, c),
    })
}

fn prefix_includes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find("{% ") {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let tag = ["{% include \"", "{% extends \"", "{% import \"", "{% from \""].into_iter().find(|t| rest.starts_with(t));
        match tag {
            Some(tag) => {
                out.push_str(tag);
                out.push_str(PREFIX);
                rest = &rest[tag.len()..];
            }
            None => {
                out.push_str("{% ");
                rest = &rest[3..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn component_source(source: &str, this_names: &BTreeSet<String>, paginated: &BTreeSet<String>) -> String {
    let mut out = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(i) = rest.find("$this->") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 7..];
        let name: String = after.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        let call = after[name.len()..].trim_start().starts_with('(');
        if !call && this_names.contains(&name) {
            out.push('$');
            out.push_str(&name);
            rest = &after[name.len()..];
        } else {
            out.push_str("$this->");
            rest = after;
        }
    }
    out.push_str(rest);
    let mut text = out;
    for user in ["\\Illuminate\\Support\\Facades\\Auth::user()", "\\Auth::user()", "Auth::user()", "auth()->user()"] {
        text = text.replace(user, "$authUser");
    }
    for items in ["\\App\\Classes\\Cart::items()", "Cart::items()"] {
        text = text.replace(items, "$cartItems");
    }
    for var in paginated {
        for (from, to) in [
            (format!("{{{{ ${var}->links() }}}}"), format!("@island('{}', ${var})", super::blade::LINKS)),
            (format!("{{{{ ${var}->links(data: ['scrollTo' => false]) }}}}"), format!("@island('{}', ${var})", super::blade::LINKS)),
        ] {
            text = text.replace(&from, &to);
        }
    }
    text
}

fn breadcrumbs(source: &str) -> String {
    let (Some(start), Some(end)) = (source.find("@php"), source.find("@endphp")) else { return source.to_owned() };
    let block = &source[start..end];
    if !block.contains("function findBreadcrumb(") || !block.contains("Navigation::getLinks()") {
        return source.to_owned();
    }
    format!("{}@php $breadcrumbs = \\App\\Classes\\Navigation::breadcrumbs(); {}", &source[..start], &source[end..])
}

fn pagination(source: &str) -> String {
    let mut text = source.to_owned();
    for (from, to) in [
        ("$paginator->hasPages()", "$paginator->has_pages"),
        ("$paginator->onFirstPage()", "$paginator->on_first_page"),
        ("$paginator->onLastPage()", "$paginator->on_last_page"),
        ("$paginator->currentPage()", "$paginator->current_page"),
        ("$paginator->lastPage()", "$paginator->last_page"),
        ("$elements", "$paginator->elements"),
        ("is_array($element)", "$element != '...'"),
        ("@foreach ($element as $page => $url)", "@foreach ($element as $page)"),
        ("abs($paginator->current_page - $page) <= 1", "($paginator->current_page - $page <= 1 && $page - $paginator->current_page <= 1)"),
    ] {
        text = text.replace(from, to);
    }
    text
}

pub fn markers(source: &str) -> String {
    let ignored = ignored_ranges(source);
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    let bytes = source.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'@' || (i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_')) {
            i += 1;
            continue;
        }
        let start = i;
        let name: String = source[i + 1..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        if name.is_empty() {
            i += 1;
            continue;
        }
        let mut end = i + 1 + name.len();
        let spaces = source[end..].chars().take_while(|c| *c == ' ' || *c == '\t').count();
        let mut args = None;
        if source[end + spaces..].starts_with('(')
            && let Some(close) = balanced(&source[end + spaces..])
        {
            args = Some(source[end + spaces + 1..end + spaces + close].to_owned());
            end += spaces + close + 1;
        }
        i = end;
        if ignored.iter().any(|(a, b)| start >= *a && start < *b) || inside_tag(&source[..start]) {
            continue;
        }
        let lower = name.to_ascii_lowercase();
        if OPENINGS.contains(&lower.as_str()) || (lower == "empty" && args.is_some()) {
            edits.push((start, start, OPEN_MARK.to_owned()));
        } else if CLOSINGS.contains(&lower.as_str()) {
            let skip = usize::from(source[end..].starts_with('\n'));
            edits.push((end, end + skip, CLOSE_MARK.to_owned()));
        } else if lower == "break" || lower == "continue" {
            let replacement = match &args {
                Some(cond) if !cond.trim().chars().all(|c| c.is_ascii_digit() || c == '-') => format!("@if({cond}){CLOSE_MARK}@{lower}{{{{-- --}}}}@endif"),
                Some(n) => format!("{CLOSE_MARK}@{lower}({n})"),
                None => format!("{CLOSE_MARK}@{lower}"),
            };
            edits.push((start, end, replacement));
        }
    }
    let mut out = source.to_owned();
    for (from, to, text) in edits.into_iter().rev() {
        out.replace_range(from..to, &text);
    }
    out
}

fn ignored_ranges(source: &str) -> Vec<(usize, usize)> {
    let lower = source.to_ascii_lowercase();
    let mut out = Vec::new();
    for tag in ["script", "style"] {
        let mut from = 0;
        while let Some(i) = lower[from..].find(&format!("<{tag}")) {
            let start = from + i;
            let end = lower[start..].find(&format!("</{tag}>")).map_or(lower.len(), |j| start + j);
            out.push((start, end));
            from = end.max(start + 1);
        }
    }
    out
}

fn inside_tag(before: &str) -> bool {
    let mut search = before.len();
    while let Some(pos) = before[..search].rfind('<') {
        let segment = &before[pos..];
        let rest = &segment[1..];
        if rest.starts_with('?') || rest.starts_with("!--") {
            search = pos;
            continue;
        }
        let valid = {
            let r = rest.strip_prefix('/').unwrap_or(rest);
            r.starts_with(|c: char| c.is_ascii_alphabetic()) || r.starts_with("{{") || r.starts_with("{!!") || (rest.starts_with('!') && rest[1..].starts_with(|c: char| c.is_ascii_alphabetic()))
        };
        if !valid {
            search = pos;
            continue;
        }
        return !closes(segment);
    }
    false
}

fn closes(segment: &str) -> bool {
    let bytes = segment.as_bytes();
    let (mut single, mut double, mut paren, mut brace) = (false, false, 0i32, 0i32);
    for i in 1..bytes.len() {
        let (c, prev) = (bytes[i], bytes[i - 1]);
        if !double && c == b'\'' && prev != b'\\' {
            single = !single;
        } else if !single && c == b'"' && prev != b'\\' {
            double = !double;
        } else if !single && !double {
            match c {
                b'(' => paren += 1,
                b')' => paren = (paren - 1).max(0),
                b'{' => brace += 1,
                b'}' => brace = (brace - 1).max(0),
                b'>' if paren == 0 && brace == 0 => return true,
                _ => {}
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers_wrap_blocks_outside_tags() {
        let source = "<div @if($a) x-show=\"b\" @endif>\n@if ($x)\n  <p>a</p>\n@endif\n<script>@if(1)</script>@foreach($l as $i)@break($i)@endforeach";
        let out = markers(source);
        assert_eq!(
            out,
            "<div @if($a) x-show=\"b\" @endif>\n<!--[if BLOCK]><![endif]-->@if ($x)\n  <p>a</p>\n@endif<!--[if ENDBLOCK]><![endif]--><script>@if(1)</script><!--[if BLOCK]><![endif]-->@foreach($l as $i)@if($i)<!--[if ENDBLOCK]><![endif]-->@break{{-- --}}@endif@endforeach<!--[if ENDBLOCK]><![endif]-->"
        );
    }

    #[test]
    fn includes_get_the_livewire_prefix() {
        assert_eq!(prefix_includes("a{% include \"x.y\" %}{% if b %}"), "a{% include \"livewire.x.y\" %}{% if b %}");
    }

    #[test]
    fn this_reads_become_variables() {
        let names = BTreeSet::from(["email".to_owned()]);
        let paged = BTreeSet::from(["items".to_owned()]);
        assert_eq!(component_source("{{ $this->email }} {{ $this->go() }} {{ $items->links() }}", &names, &paged), "{{ $email }} {{ $this->go() }} @island('__links', $items)");
    }
}
