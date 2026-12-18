use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use crate::Object;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Element,
    Attr,
    Text,
    CData,
    Comment,
    Pi,
    Document,
    Doctype,
    Fragment,
}

#[derive(Clone, Default)]
pub struct Node {
    pub kind: Option<Kind>,
    pub name: String,
    pub value: String,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub attrs: Vec<usize>,
    pub owner: Option<usize>,
    pub bare: bool,
    pub prefix: Option<String>,
    pub ns: Option<String>,
    pub ns_decls: Vec<(Option<String>, String)>,
    pub public_id: Option<String>,
    pub system_id: Option<String>,
}

impl Node {
    pub fn kind(&self) -> Kind {
        self.kind.unwrap_or(Kind::Text)
    }

    pub fn qualified(&self) -> String {
        match &self.prefix {
            Some(prefix) => format!("{prefix}:{}", self.name),
            None => self.name.clone(),
        }
    }
}

pub struct Tree {
    pub nodes: Vec<Node>,
    pub html: bool,
    pub orphan: bool,
    pub encoding: Option<String>,
    pub version: Option<String>,
    pub standalone: bool,
    pub format_output: bool,
    pub preserve_white_space: bool,
    pub wrappers: HashMap<usize, Weak<dyn Object>>,
}

pub type Doc = Arc<Mutex<Tree>>;

pub fn lock(doc: &Doc) -> MutexGuard<'_, Tree> {
    doc.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Tree {
    pub fn new(html: bool) -> Self {
        let document = Node { kind: Some(Kind::Document), name: "#document".into(), ..Node::default() };
        Self {
            nodes: vec![document],
            html,
            orphan: false,
            encoding: None,
            version: None,
            standalone: false,
            format_output: false,
            preserve_white_space: true,
            wrappers: HashMap::new(),
        }
    }

    pub fn reset(&mut self, html: bool) {
        let fresh = Tree::new(html);
        self.nodes[0] = fresh.nodes[0].clone();
        self.html = html;
        self.encoding = None;
        self.version = None;
        self.standalone = false;
    }

    pub fn node(&self, id: usize) -> &Node {
        &self.nodes[id]
    }

    pub fn kind(&self, id: usize) -> Kind {
        self.nodes[id].kind()
    }

    pub fn add(&mut self, kind: Kind, name: &str, value: &str) -> usize {
        self.nodes.push(Node { kind: Some(kind), name: name.to_owned(), value: value.to_owned(), ..Node::default() });
        self.nodes.len() - 1
    }

    pub fn element(&mut self, name: &str) -> usize {
        self.add(Kind::Element, name, "")
    }

    pub fn text(&mut self, value: &str) -> usize {
        self.add(Kind::Text, "#text", value)
    }

    pub fn parent(&self, id: usize) -> Option<usize> {
        self.nodes[id].parent
    }

    pub fn children(&self, id: usize) -> &[usize] {
        &self.nodes[id].children
    }

    pub fn index_in_parent(&self, id: usize) -> Option<usize> {
        let parent = self.nodes[id].parent?;
        self.nodes[parent].children.iter().position(|c| *c == id)
    }

    pub fn next_sibling(&self, id: usize) -> Option<usize> {
        let parent = self.nodes[id].parent?;
        let at = self.index_in_parent(id)?;
        self.nodes[parent].children.get(at + 1).copied()
    }

    pub fn prev_sibling(&self, id: usize) -> Option<usize> {
        let parent = self.nodes[id].parent?;
        let at = self.index_in_parent(id)?;
        at.checked_sub(1).and_then(|i| self.nodes[parent].children.get(i).copied())
    }

    pub fn detach(&mut self, id: usize) {
        if self.nodes[id].kind() == Kind::Attr {
            if let Some(owner) = self.nodes[id].owner.take() {
                self.nodes[owner].attrs.retain(|a| *a != id);
            }
            return;
        }
        if let Some(parent) = self.nodes[id].parent.take() {
            self.nodes[parent].children.retain(|c| *c != id);
        }
    }

    pub fn append(&mut self, parent: usize, child: usize) {
        self.insert_at(parent, child, None);
    }

    pub fn insert_at(&mut self, parent: usize, child: usize, before: Option<usize>) {
        if self.nodes[child].kind() == Kind::Fragment {
            let moved = std::mem::take(&mut self.nodes[child].children);
            for item in moved {
                self.nodes[item].parent = None;
                self.insert_at(parent, item, before);
            }
            return;
        }
        self.detach(child);
        let at = before.and_then(|b| self.nodes[parent].children.iter().position(|c| *c == b));
        match at {
            Some(at) => self.nodes[parent].children.insert(at, child),
            None => self.nodes[parent].children.push(child),
        }
        self.nodes[child].parent = Some(parent);
    }

    pub fn insert_reconciled(&mut self, parent: usize, child: usize, before: Option<usize>) {
        let inserted = if self.nodes[child].kind() == Kind::Fragment { self.nodes[child].children.clone() } else { vec![child] };
        self.insert_at(parent, child, before);
        for id in inserted {
            let decls = std::mem::take(&mut self.nodes[id].ns_decls);
            let kept = decls.into_iter().filter(|(prefix, uri)| self.lookup_ns(parent, prefix.as_deref()).as_ref() != Some(uri)).collect();
            self.nodes[id].ns_decls = kept;
        }
    }

    pub fn push_text(&mut self, parent: usize, value: &str) {
        if let Some(last) = self.nodes[parent].children.last().copied()
            && self.nodes[last].kind() == Kind::Text
        {
            self.nodes[last].value.push_str(value);
            return;
        }
        let id = self.text(value);
        self.append(parent, id);
    }

    pub fn is_ancestor(&self, ancestor: usize, mut id: usize) -> bool {
        loop {
            if id == ancestor {
                return true;
            }
            match self.nodes[id].parent {
                Some(parent) => id = parent,
                None => return false,
            }
        }
    }

    pub fn root(&self, mut id: usize) -> usize {
        if let Some(owner) = self.nodes[id].owner {
            id = owner;
        }
        while let Some(parent) = self.nodes[id].parent {
            id = parent;
        }
        id
    }

    pub fn document_element(&self) -> Option<usize> {
        self.nodes[0].children.iter().copied().find(|c| self.nodes[*c].kind() == Kind::Element)
    }

    pub fn doctype(&self) -> Option<usize> {
        self.nodes[0].children.iter().copied().find(|c| self.nodes[*c].kind() == Kind::Doctype)
    }

    pub fn descendants(&self, id: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut stack: Vec<usize> = self.nodes[id].children.iter().rev().copied().collect();
        while let Some(next) = stack.pop() {
            out.push(next);
            stack.extend(self.nodes[next].children.iter().rev().copied());
        }
        out
    }

    pub fn elements_by_tag(&self, root: usize, name: &str) -> Vec<usize> {
        self.descendants(root)
            .into_iter()
            .filter(|id| {
                let node = &self.nodes[*id];
                node.kind() == Kind::Element && (name == "*" || node.qualified() == name)
            })
            .collect()
    }

    pub fn text_content(&self, id: usize) -> String {
        let node = &self.nodes[id];
        match node.kind() {
            Kind::Element | Kind::Document | Kind::Fragment => {
                let mut out = String::new();
                for d in self.descendants(id) {
                    if matches!(self.nodes[d].kind(), Kind::Text | Kind::CData) {
                        out.push_str(&self.nodes[d].value);
                    }
                }
                out
            }
            Kind::Doctype => String::new(),
            _ => node.value.clone(),
        }
    }

    pub fn set_text_content(&mut self, id: usize, value: &str) {
        match self.nodes[id].kind() {
            Kind::Element | Kind::Fragment | Kind::Document => {
                for child in std::mem::take(&mut self.nodes[id].children) {
                    self.nodes[child].parent = None;
                }
                if !value.is_empty() {
                    let text = self.text(value);
                    self.append(id, text);
                }
            }
            Kind::Attr => {
                self.nodes[id].value = value.to_owned();
                self.nodes[id].bare = false;
            }
            Kind::Doctype => {}
            _ => self.nodes[id].value = value.to_owned(),
        }
    }

    pub fn attr(&self, element: usize, name: &str) -> Option<usize> {
        self.nodes[element].attrs.iter().copied().find(|a| self.nodes[*a].qualified() == name)
    }

    pub fn attr_value(&self, element: usize, name: &str) -> Option<String> {
        self.attr(element, name).map(|a| self.nodes[a].value.clone())
    }

    pub fn set_attr(&mut self, element: usize, name: &str, value: &str) -> usize {
        if let Some(existing) = self.attr(element, name) {
            self.nodes[existing].value = value.to_owned();
            self.nodes[existing].bare = false;
            return existing;
        }
        let id = self.add(Kind::Attr, name, value);
        if let Some((prefix, local)) = name.split_once(':')
            && !self.html
            && prefix != "xmlns"
        {
            self.nodes[id].prefix = Some(prefix.to_owned());
            self.nodes[id].name = local.to_owned();
        }
        self.attach_attr(element, id);
        id
    }

    pub fn attach_attr(&mut self, element: usize, attr: usize) {
        self.detach(attr);
        self.nodes[attr].owner = Some(element);
        self.nodes[element].attrs.push(attr);
    }

    pub fn remove_attr(&mut self, element: usize, name: &str) -> bool {
        match self.attr(element, name) {
            Some(id) => {
                self.detach(id);
                true
            }
            None => false,
        }
    }

    pub fn clone_node(&mut self, id: usize, deep: bool) -> usize {
        let source = self.nodes[id].clone();
        let copy = Node {
            parent: None,
            owner: None,
            children: Vec::new(),
            attrs: Vec::new(),
            ..source.clone()
        };
        self.nodes.push(copy);
        let new_id = self.nodes.len() - 1;
        if source.kind() == Kind::Element {
            for attr in &source.attrs {
                let a = self.clone_node(*attr, true);
                self.attach_attr(new_id, a);
            }
        }
        if deep || source.kind() == Kind::Attr {
            for child in &source.children {
                let c = self.clone_node(*child, true);
                self.append(new_id, c);
            }
        }
        new_id
    }

    pub fn import_from(&mut self, other: &Tree, id: usize, deep: bool) -> usize {
        let source = other.nodes[id].clone();
        let copy = Node { parent: None, owner: None, children: Vec::new(), attrs: Vec::new(), ..source.clone() };
        self.nodes.push(copy);
        let new_id = self.nodes.len() - 1;
        if source.kind() == Kind::Element {
            for attr in &source.attrs {
                let a = self.import_from(other, *attr, true);
                self.attach_attr(new_id, a);
            }
        }
        if deep || source.kind() == Kind::Attr {
            for child in &source.children {
                let c = self.import_from(other, *child, true);
                self.append(new_id, c);
            }
        }
        new_id
    }

    pub fn lookup_ns(&self, mut id: usize, prefix: Option<&str>) -> Option<String> {
        if prefix == Some("xml") {
            return Some("http://www.w3.org/XML/1998/namespace".into());
        }
        if self.nodes[id].kind() == Kind::Attr {
            id = self.nodes[id].owner?;
        }
        loop {
            let node = &self.nodes[id];
            if let Some((_, uri)) = node.ns_decls.iter().find(|(p, _)| p.as_deref() == prefix) {
                return (!uri.is_empty()).then(|| uri.clone());
            }
            id = node.parent?;
        }
    }

    pub fn element_by_id(&self, value: &str) -> Option<usize> {
        let root = self.document_element()?;
        std::iter::once(root).chain(self.descendants(root)).find(|id| {
            let node = &self.nodes[*id];
            node.kind() == Kind::Element
                && node.attrs.iter().any(|a| {
                    let attr = &self.nodes[*a];
                    let is_id = if self.html { attr.name == "id" && attr.prefix.is_none() } else { attr.prefix.as_deref() == Some("xml") && attr.name == "id" };
                    is_id && attr.value == value
                })
        })
    }
}
