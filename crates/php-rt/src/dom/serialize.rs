use super::entities;
use super::html_data::{BOOLEAN_ATTRS, is_block, is_empty, saves_end_tag};
use super::tree::{Kind, Tree};

fn encode_html_text(tree: &Tree, text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '\r' if !tree.html => out.push_str("&#13;"),
            c if (c as u32) >= 0x80 && !tree.html && tree.encoding.is_none() => out.push_str(&format!("&#x{:X};", c as u32)),
            c => out.push(c),
        }
    }
}

fn quoted(value: &str, out: &mut String) {
    if value.contains('"') {
        if value.contains('\'') {
            out.push('"');
            out.push_str(&value.replace('"', "&quot;"));
            out.push('"');
        } else {
            out.push('\'');
            out.push_str(value);
            out.push('\'');
        }
    } else {
        out.push('"');
        out.push_str(value);
        out.push('"');
    }
}

fn uri_escape(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        let keep = byte.is_ascii_alphanumeric() || b"-_.!~*'()@/:=?;#%&,+<>".contains(&byte);
        if keep {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn html_attr(tree: &Tree, id: usize, out: &mut String) {
    let attr = tree.node(id);
    out.push(' ');
    out.push_str(&attr.qualified());
    if attr.bare || BOOLEAN_ATTRS.iter().any(|b| b.eq_ignore_ascii_case(&attr.name)) {
        return;
    }
    let mut value = String::new();
    encode_html_text(tree, &attr.value, &mut value);
    let parent_name = attr.owner.map(|o| tree.node(o).name.to_ascii_lowercase()).unwrap_or_default();
    let lower = attr.name.to_ascii_lowercase();
    let is_uri = attr.prefix.is_none() && (matches!(lower.as_str(), "href" | "action" | "src") || (lower == "name" && parent_name == "a"));
    out.push('=');
    if is_uri {
        let trimmed = value.trim_start_matches([' ', '\t', '\n', '\r']);
        quoted(&uri_escape(trimmed), out);
    } else {
        quoted(&value, out);
    }
}

fn ns_decls(tree: &Tree, id: usize, out: &mut String) {
    for (prefix, uri) in &tree.node(id).ns_decls {
        match prefix {
            Some(p) => out.push_str(&format!(" xmlns:{p}=")),
            None => out.push_str(" xmlns="),
        }
        let mut value = String::new();
        xml_escape(uri, true, false, &mut value);
        out.push('"');
        out.push_str(&value);
        out.push('"');
    }
}

fn html_doctype(tree: &Tree, id: usize, out: &mut String) {
    let node = tree.node(id);
    out.push_str("<!DOCTYPE ");
    out.push_str(&node.name);
    if let Some(public) = &node.public_id {
        out.push_str(" PUBLIC ");
        quoted(public, out);
        if let Some(system) = &node.system_id {
            out.push(' ');
            quoted(system, out);
        }
    } else if let Some(system) = node.system_id.as_ref().filter(|s| *s != "about:legacy-compat") {
        out.push_str(" SYSTEM ");
        quoted(system, out);
    }
    out.push_str(">\n");
}

pub fn html_node(tree: &Tree, id: usize, format: bool, out: &mut String) {
    html_walk(tree, id, format, true, out);
}

fn newline_after(tree: &Tree, id: usize, block: bool, out: &mut String) {
    let Some(next) = tree.next_sibling(id) else { return };
    let parent_ok = tree.parent(id).is_some_and(|p| tree.kind(p) == Kind::Element && !tree.node(p).name.starts_with('p'));
    if block && tree.kind(next) != Kind::Text && parent_ok {
        out.push('\n');
    }
}

fn html_walk(tree: &Tree, id: usize, format: bool, is_root: bool, out: &mut String) {
    let node = tree.node(id);
    match node.kind() {
        Kind::Document => {
            if let Some(dtd) = tree.doctype() {
                html_doctype(tree, dtd, out);
            }
            for child in &node.children {
                html_walk(tree, *child, format, false, out);
            }
            out.push('\n');
        }
        Kind::Fragment => {
            for child in &node.children {
                html_walk(tree, *child, format, false, out);
            }
        }
        Kind::Element => {
            let lower = node.name.to_ascii_lowercase();
            let known = node.ns.is_none() && node.prefix.is_none();
            let block = format && known && is_block(&lower);
            out.push('<');
            out.push_str(&node.qualified());
            ns_decls(tree, id, out);
            for attr in &node.attrs {
                html_attr(tree, *attr, out);
            }
            if known && is_empty(&lower) {
                out.push('>');
                newline_after(tree, id, block, out);
            } else if node.children.is_empty() {
                if known && saves_end_tag(&lower) {
                    out.push('>');
                } else {
                    out.push_str("></");
                    out.push_str(&node.qualified());
                    out.push('>');
                }
                newline_after(tree, id, block, out);
            } else {
                out.push('>');
                let spaced = block && node.children.len() > 1 && !node.name.starts_with('p');
                if spaced && node.children.first().is_some_and(|c| tree.kind(*c) != Kind::Text) {
                    out.push('\n');
                }
                for child in &node.children {
                    html_walk(tree, *child, format, false, out);
                }
                if spaced && node.children.last().is_some_and(|c| tree.kind(*c) != Kind::Text) {
                    out.push('\n');
                }
                out.push_str("</");
                out.push_str(&node.qualified());
                out.push('>');
                if !is_root {
                    newline_after(tree, id, block, out);
                }
            }
        }
        Kind::Attr => html_attr(tree, id, out),
        Kind::Text => {
            let raw = node.parent.is_some_and(|p| {
                let name = &tree.node(p).name;
                name.eq_ignore_ascii_case("script") || name.eq_ignore_ascii_case("style")
            });
            if raw {
                out.push_str(&node.value);
            } else {
                encode_html_text(tree, &node.value, out);
            }
        }
        Kind::CData => out.push_str(&node.value),
        Kind::Comment => {
            out.push_str("<!--");
            out.push_str(&node.value);
            out.push_str("-->");
        }
        Kind::Pi => {
            out.push_str("<?");
            out.push_str(&node.name);
            if !node.value.is_empty() {
                out.push(' ');
                out.push_str(&node.value);
            }
            out.push('>');
        }
        Kind::Doctype => {}
    }
}

pub fn meta_encoding(tree: &Tree) -> Option<String> {
    let mut scope = tree.node(0).children.clone();
    for _ in 0..3 {
        let found = scope.iter().position(|id| {
            let node = tree.node(*id);
            node.kind() == Kind::Element && matches!(node.name.as_str(), "html" | "head" | "meta")
        })?;
        let node = tree.node(scope[found]);
        if node.name == "meta" {
            return meta_in(tree, &scope[found..]);
        }
        scope = node.children.clone();
    }
    None
}

fn meta_in(tree: &Tree, scope: &[usize]) -> Option<String> {
    for id in scope {
        let node = tree.node(*id);
        if node.kind() != Kind::Element || node.name != "meta" {
            continue;
        }
        let mut http = false;
        let mut content = None;
        for attr in &node.attrs {
            let a = tree.node(*attr);
            if a.name.eq_ignore_ascii_case("http-equiv") && a.value.eq_ignore_ascii_case("Content-Type") {
                http = true;
            } else if a.name.eq_ignore_ascii_case("content") {
                content = Some(a.value.clone());
            }
            if http && let Some(content) = &content {
                let at = ["charset=", "Charset=", "CHARSET="].iter().find_map(|k| content.find(k).map(|i| i + 8)).or_else(|| content.find("charset =").map(|i| i + 9))?;
                return Some(content[at..].trim_start_matches([' ', '\t']).to_owned());
            }
        }
    }
    None
}

pub fn to_html_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let code = c as u32;
        if code < 0x80 {
            out.push(c);
        } else if let Some(name) = entities::by_code(code) {
            out.push('&');
            out.push_str(name);
            out.push(';');
        } else {
            out.push_str(&format!("&#{code};"));
        }
    }
    out
}

pub fn html_document(tree: &Tree) -> String {
    let mut out = String::new();
    html_node(tree, 0, tree.format_output, &mut out);
    let utf8 = meta_encoding(tree).is_some_and(|e| {
        let e = e.to_ascii_lowercase();
        e.starts_with("utf-8") || e.starts_with("utf8")
    });
    if utf8 { out } else { to_html_entities(&out) }
}

fn xml_escape(text: &str, attr: bool, escape_non_ascii: bool, out: &mut String) {
    for c in text.chars() {
        match c {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '"' if attr => out.push_str("&quot;"),
            '\r' => out.push_str("&#13;"),
            '\n' if attr => out.push_str("&#10;"),
            '\t' if attr => out.push_str("&#9;"),
            c if escape_non_ascii && (c as u32) >= 0x80 => out.push_str(&format!("&#x{:X};", c as u32)),
            c => out.push(c),
        }
    }
}

pub struct XmlWriter<'a> {
    pub tree: &'a Tree,
    pub escape: bool,
    pub format: bool,
    pub no_empty: bool,
    pub out: String,
}

impl XmlWriter<'_> {
    fn indent(&mut self, level: usize) {
        for _ in 0..level {
            self.out.push_str("  ");
        }
    }

    pub fn node(&mut self, id: usize, level: usize, format: bool) {
        let tree = self.tree;
        let node = tree.node(id);
        match node.kind() {
            Kind::Document => self.document(),
            Kind::Fragment => {
                for child in &node.children {
                    self.node(*child, level, format);
                }
            }
            Kind::Element => {
                self.out.push('<');
                self.out.push_str(&node.qualified());
                let mut decls = String::new();
                ns_decls(tree, id, &mut decls);
                self.out.push_str(&decls);
                for attr in &node.attrs {
                    self.attr(*attr);
                }
                if node.children.is_empty() {
                    if self.no_empty {
                        self.out.push_str("></");
                        self.out.push_str(&node.qualified());
                        self.out.push('>');
                    } else {
                        self.out.push_str("/>");
                    }
                    return;
                }
                self.out.push('>');
                let inner = format && !node.children.iter().any(|c| matches!(tree.kind(*c), Kind::Text | Kind::CData));
                if inner {
                    self.out.push('\n');
                }
                for child in &node.children {
                    if inner {
                        self.indent(level + 1);
                    }
                    self.node(*child, level + 1, inner);
                    if inner {
                        self.out.push('\n');
                    }
                }
                if inner {
                    self.indent(level);
                }
                self.out.push_str("</");
                self.out.push_str(&node.qualified());
                self.out.push('>');
            }
            Kind::Attr => self.attr(id),
            Kind::Text => {
                let mut text = String::new();
                xml_escape(&node.value, false, self.escape, &mut text);
                self.out.push_str(&text);
            }
            Kind::CData => {
                self.out.push_str("<![CDATA[");
                self.out.push_str(&node.value.replace("]]>", "]]]]><![CDATA[>"));
                self.out.push_str("]]>");
            }
            Kind::Comment => {
                self.out.push_str("<!--");
                self.out.push_str(&node.value);
                self.out.push_str("-->");
            }
            Kind::Pi => {
                self.out.push_str("<?");
                self.out.push_str(&node.name);
                if !node.value.is_empty() {
                    self.out.push(' ');
                    self.out.push_str(&node.value);
                }
                self.out.push_str("?>");
            }
            Kind::Doctype => {
                self.out.push_str("<!DOCTYPE ");
                self.out.push_str(&node.name);
                if let Some(public) = &node.public_id {
                    self.out.push_str(&format!(" PUBLIC \"{public}\""));
                    if let Some(system) = &node.system_id {
                        self.out.push_str(&format!(" \"{system}\""));
                    }
                } else if let Some(system) = &node.system_id {
                    self.out.push_str(&format!(" SYSTEM \"{system}\""));
                }
                self.out.push('>');
            }
        }
    }

    fn attr(&mut self, id: usize) {
        let node = self.tree.node(id);
        self.out.push(' ');
        self.out.push_str(&node.qualified());
        self.out.push_str("=\"");
        let mut value = String::new();
        xml_escape(&node.value, true, self.escape, &mut value);
        self.out.push_str(&value);
        self.out.push('"');
    }

    fn document(&mut self) {
        let tree = self.tree;
        self.out.push_str("<?xml version=\"");
        self.out.push_str(tree.version.as_deref().unwrap_or("1.0"));
        self.out.push('"');
        if let Some(encoding) = &tree.encoding {
            self.out.push_str(&format!(" encoding=\"{encoding}\""));
        }
        if tree.html || tree.standalone {
            self.out.push_str(" standalone=\"yes\"");
        }
        self.out.push_str("?>\n");
        for child in &tree.node(0).children {
            self.node(*child, 0, self.format);
            self.out.push('\n');
        }
    }
}

pub fn xml(tree: &Tree, id: usize) -> String {
    let whole = id == 0;
    let mut writer = XmlWriter { tree, escape: whole && tree.encoding.is_none(), format: tree.format_output, no_empty: false, out: String::new() };
    writer.node(id, 0, tree.format_output);
    writer.out
}
