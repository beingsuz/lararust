use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use tree_sitter::{Node, Parser};

use super::super::ast::{self, Arg, Class, Expr, Method};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vis {
    Public,
    Protected,
    Private,
}

#[derive(Debug, Clone)]
pub struct Attr {
    pub name: String,
    pub args: Vec<Arg>,
}

impl Attr {
    pub fn arg(&self, index: usize, name: &str) -> Option<&Expr> {
        self.args
            .iter()
            .find(|a| a.name.as_deref() == Some(name))
            .or_else(|| self.args.get(index).filter(|a| a.name.is_none()))
            .map(|a| &a.value)
    }
}

#[derive(Debug, Clone)]
pub struct Prop {
    pub name: String,
    pub ty: Option<String>,
    pub default: Option<Expr>,
    pub vis: Vis,
    pub attrs: Vec<Attr>,
}

#[derive(Debug, Clone)]
pub struct Func {
    pub method: Method,
    pub vis: Vis,
    pub attrs: Vec<Attr>,
    pub origin: String,
}

#[derive(Debug, Clone)]
pub struct LwClass {
    pub fqcn: String,
    pub php_lines: usize,
    pub class: Class,
    pub attrs: Vec<Attr>,
    pub traits: Vec<String>,
    pub parents: Vec<String>,
    pub props: Vec<Prop>,
    pub funcs: Vec<Func>,
}

impl LwClass {
    pub fn func(&self, name: &str) -> Option<&Func> {
        self.funcs.iter().find(|f| f.method.name.eq_ignore_ascii_case(name))
    }

    pub fn attr(&self, name: &str) -> Option<&Attr> {
        self.attrs.iter().find(|a| a.name == name)
    }

    pub fn extends(&self, short: &str) -> bool {
        self.parents.iter().any(|p| p.rsplit('\\').next() == Some(short))
    }
}

struct Raw {
    class: Class,
    attrs: Vec<Attr>,
    traits: Vec<String>,
    props: BTreeMap<String, (Vis, Vec<Attr>)>,
    methods: BTreeMap<String, (Vis, Vec<Attr>)>,
    lines: usize,
}

pub fn load_all(php_app: &Path) -> Vec<LwClass> {
    let root = php_app.join("app/Livewire");
    let mut out = Vec::new();
    for entry in walkdir::WalkDir::new(&root).sort_by_file_name().into_iter().flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "php") || path.starts_with(root.join("Traits")) {
            continue;
        }
        if let Some(class) = load(php_app, path)
            && !matches!(class.fqcn.as_str(), "App\\Livewire\\Component" | "App\\Livewire\\ComponentWithProperties")
        {
            out.push(class);
        }
    }
    out
}

pub fn load_extensions(php_app: &Path) -> Vec<LwClass> {
    let mut out = Vec::new();
    for entry in walkdir::WalkDir::new(php_app.join("extensions")).sort_by_file_name().into_iter().flatten() {
        let path = entry.path();
        let text = path.to_string_lossy();
        if path.extension().is_none_or(|e| e != "php") || !text.contains("/Livewire/") {
            continue;
        }
        if let Some(class) = load(php_app, path) {
            out.push(class);
        }
    }
    out
}

pub fn load(php_app: &Path, path: &Path) -> Option<LwClass> {
    let raw = read(path)?;
    let fqcn = format!("{}\\{}", raw.class.namespace, raw.class.name);
    let mut props: Vec<Prop> = Vec::new();
    let mut funcs: Vec<Func> = Vec::new();
    let mut parents = Vec::new();
    let mut traits = Vec::new();
    absorb(&raw, &fqcn, &mut props, &mut funcs);
    collect_traits(php_app, &raw, &mut traits, &mut props, &mut funcs);
    let mut parent = raw.class.extends.as_ref().map(|e| resolve(&raw.class, e));
    while let Some(name) = parent {
        parents.push(name.clone());
        let Some(file) = app_file(php_app, &name) else { break };
        let Some(base) = read(&file) else { break };
        absorb(&base, &name, &mut props, &mut funcs);
        collect_traits(php_app, &base, &mut traits, &mut props, &mut funcs);
        parent = base.class.extends.as_ref().map(|e| resolve(&base.class, e));
    }
    Some(LwClass {
        fqcn,
        php_lines: raw.lines,
        class: raw.class,
        attrs: raw.attrs,
        traits,
        parents,
        props,
        funcs,
    })
}

fn absorb(raw: &Raw, origin: &str, props: &mut Vec<Prop>, funcs: &mut Vec<Func>) {
    for (name, ty, default) in &raw.class.props {
        if props.iter().any(|p| p.name == *name) {
            continue;
        }
        let (vis, attrs) = raw.props.get(name).cloned().unwrap_or((Vis::Public, Vec::new()));
        props.push(Prop { name: name.clone(), ty: ty.clone(), default: default.clone(), vis, attrs });
    }
    for method in &raw.class.methods {
        if funcs.iter().any(|f| f.method.name.eq_ignore_ascii_case(&method.name)) {
            continue;
        }
        let (vis, attrs) = raw.methods.get(&method.name).cloned().unwrap_or((Vis::Public, Vec::new()));
        funcs.push(Func { method: method.clone(), vis, attrs, origin: origin.to_owned() });
    }
}

fn collect_traits(php_app: &Path, raw: &Raw, traits: &mut Vec<String>, props: &mut Vec<Prop>, funcs: &mut Vec<Func>) {
    for t in &raw.traits {
        let fqcn = resolve(&raw.class, t);
        if traits.contains(&fqcn) {
            continue;
        }
        traits.push(fqcn.clone());
        if let Some(file) = app_file(php_app, &fqcn)
            && let Some(inner) = read(&file)
        {
            absorb(&inner, &fqcn, props, funcs);
            collect_traits(php_app, &inner, traits, props, funcs);
        }
    }
}

pub fn resolve(class: &Class, name: &str) -> String {
    let name = name.trim_start_matches('\\');
    let (head, rest) = name.split_once('\\').map_or((name, None), |(h, r)| (h, Some(r)));
    if let Some((_, fqcn)) = class.uses.iter().find(|(alias, _)| alias == head) {
        return match rest {
            Some(rest) => format!("{fqcn}\\{rest}"),
            None => fqcn.clone(),
        };
    }
    if name.contains('\\') && !class.namespace.is_empty() && !name.starts_with("App\\") && !name.starts_with("Livewire\\") && !name.starts_with("Illuminate\\") {
        return format!("{}\\{name}", class.namespace);
    }
    if name.contains('\\') || class.namespace.is_empty() {
        return name.to_owned();
    }
    format!("{}\\{name}", class.namespace)
}

fn app_file(php_app: &Path, fqcn: &str) -> Option<PathBuf> {
    let rest = fqcn.strip_prefix("App\\")?;
    let path = php_app.join("app").join(format!("{}.php", rest.replace('\\', "/")));
    path.exists().then_some(path)
}

fn read(path: &Path) -> Option<Raw> {
    let source = std::fs::read_to_string(path).ok()?;
    let lines = source.lines().filter(|l| !l.trim().is_empty()).count();
    let as_class = source.replacen("\ntrait ", "\nclass ", 1);
    let class = ast::parse_class(&as_class)?;
    let mut parser = Parser::new();
    parser.set_language(&tree_sitter_php::LANGUAGE_PHP.into()).ok()?;
    let tree = parser.parse(&source, None)?;
    let src = source.as_bytes();
    let decl = find(tree.root_node(), &["class_declaration", "trait_declaration"])?;
    let mut raw = Raw { class, attrs: attributes(decl, src), traits: Vec::new(), props: BTreeMap::new(), methods: BTreeMap::new(), lines };
    let body = decl.child_by_field_name("body")?;
    for member in children(body) {
        match member.kind() {
            "use_declaration" => {
                for name in children(member).filter(|n| matches!(n.kind(), "name" | "qualified_name")) {
                    raw.traits.push(text(name, src));
                }
            }
            "property_declaration" => {
                let meta = (visibility(member, src), attributes(member, src));
                for element in children(member).filter(|c| c.kind() == "property_element") {
                    if let Some(name) = element.child_by_field_name("name") {
                        raw.props.insert(text(name, src).trim_start_matches('$').to_owned(), meta.clone());
                    }
                }
            }
            "method_declaration" => {
                if let Some(name) = member.child_by_field_name("name") {
                    raw.methods.insert(text(name, src), (visibility(member, src), attributes(member, src)));
                }
                if let Some(params) = member.child_by_field_name("parameters") {
                    for param in children(params).filter(|p| p.kind() == "property_promotion_parameter") {
                        if let Some(name) = param.child_by_field_name("name") {
                            raw.props.insert(text(name, src).trim_start_matches('$').to_owned(), (visibility(param, src), attributes(param, src)));
                        }
                    }
                }
            }
            _ => {}
        }
    }
    Some(raw)
}

fn visibility(node: Node, src: &[u8]) -> Vis {
    match children(node).find(|c| c.kind() == "visibility_modifier").map(|v| text(v, src)).as_deref() {
        Some("private") => Vis::Private,
        Some("protected") => Vis::Protected,
        _ => Vis::Public,
    }
}

fn attributes(node: Node, src: &[u8]) -> Vec<Attr> {
    let mut out = Vec::new();
    for list in children(node).filter(|c| c.kind() == "attribute_list") {
        let mut stack = vec![list];
        while let Some(n) = stack.pop() {
            if n.kind() == "attribute" {
                let mut parts = children(n);
                let Some(name) = parts.next() else { continue };
                let name = text(name, src);
                let short = name.rsplit('\\').next().unwrap_or(&name).to_owned();
                let args = n
                    .child_by_field_name("parameters")
                    .or_else(|| children(n).find(|c| c.kind() == "arguments"))
                    .map(|a| parse_args(&text(a, src)))
                    .unwrap_or_default();
                out.push(Attr { name: short, args });
                continue;
            }
            let mut kids: Vec<Node> = children(n).collect();
            kids.reverse();
            stack.extend(kids);
        }
    }
    out
}

fn parse_args(args: &str) -> Vec<Arg> {
    match ast::parse_return(&format!("<?php return f{args};")) {
        Some(Expr::Call(_, args)) => args,
        _ => Vec::new(),
    }
}

fn find<'a>(node: Node<'a>, kinds: &[&str]) -> Option<Node<'a>> {
    if kinds.contains(&node.kind()) {
        return Some(node);
    }
    children(node).find_map(|c| find(c, kinds))
}

fn children<'a>(node: Node<'a>) -> impl Iterator<Item = Node<'a>> {
    let mut cursor = node.walk();
    let kids: Vec<Node<'a>> = node.named_children(&mut cursor).collect();
    kids.into_iter().filter(|c| c.kind() != "comment")
}

fn text(node: Node, src: &[u8]) -> String {
    node.utf8_text(src).unwrap_or_default().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_attributes_visibility_and_traits() {
        let dir = std::env::temp_dir().join(format!("lw-class-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("A.php");
        std::fs::write(
            &file,
            "<?php\nnamespace App\\Livewire;\nuse Livewire\\WithPagination;\n#[DisabledIf('tickets_disabled', reverse: true)]\nclass A extends \\Livewire\\Component {\n    use WithPagination;\n    #[Url('tab', except: false), Locked]\n    public ?string $x = null;\n    private $y;\n    #[Computed]\n    protected function g(int|string $id): bool { return true; }\n}\n",
        )
        .unwrap();
        let class = load(&dir, &file).unwrap();
        assert_eq!(class.fqcn, "App\\Livewire\\A");
        assert_eq!(class.traits, vec!["Livewire\\WithPagination".to_owned()]);
        let x = class.props.iter().find(|p| p.name == "x").unwrap();
        assert_eq!(x.vis, Vis::Public);
        assert_eq!(x.attrs.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Url", "Locked"]);
        assert!(matches!(x.attrs[0].arg(0, "as"), Some(Expr::Str(s)) if s == "tab"));
        assert!(matches!(x.attrs[0].arg(9, "except"), Some(Expr::Bool(false))));
        assert_eq!(class.props.iter().find(|p| p.name == "y").unwrap().vis, Vis::Private);
        let g = class.func("g").unwrap();
        assert_eq!((g.vis, g.attrs[0].name.as_str()), (Vis::Protected, "Computed"));
        let disabled = class.attr("DisabledIf").unwrap();
        assert!(matches!(disabled.arg(2, "reverse"), Some(Expr::Bool(true))));
        let _ = std::fs::remove_dir_all(dir);
    }
}
