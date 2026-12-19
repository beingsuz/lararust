use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Attr {
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
    Null,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mark {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attrs: Option<IndexMap<String, Attr>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RichText {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attrs: Option<IndexMap<String, Attr>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<Vec<RichText>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marks: Option<Vec<Mark>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

impl Default for RichText {
    fn default() -> Self {
        RichText::node("doc", None, vec![RichText::node("paragraph", None, Vec::new())])
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn attr_text(attrs: &Option<IndexMap<String, Attr>>, name: &str) -> Option<String> {
    match attrs.as_ref()?.get(name)? {
        Attr::Text(s) => Some(s.clone()),
        Attr::Int(i) => Some(i.to_string()),
        _ => None,
    }
}

impl RichText {
    fn node(kind: &str, attrs: Option<IndexMap<String, Attr>>, content: Vec<RichText>) -> Self {
        RichText { kind: kind.to_owned(), attrs, content: Some(content), marks: None, text: None }
    }

    fn text_node(text: String, marks: Vec<Mark>) -> Self {
        RichText { kind: "text".into(), attrs: None, content: None, marks: (!marks.is_empty()).then_some(marks), text: Some(text) }
    }

    pub fn is_blank(&self) -> bool {
        match &self.text {
            Some(text) => text.trim().is_empty(),
            None => self.kind != "image" && self.kind != "horizontalRule" && self.content.iter().flatten().all(RichText::is_blank),
        }
    }

    pub fn to_html(&self) -> String {
        let mut out = String::new();
        self.render(&mut out);
        out
    }

    fn children(&self, out: &mut String) {
        for child in self.content.iter().flatten() {
            child.render(out);
        }
    }

    fn render(&self, out: &mut String) {
        let align = attr_text(&self.attrs, "textAlign").filter(|a| a != "start" && a != "left").map(|a| format!(" style=\"text-align: {a};\"")).unwrap_or_default();
        match self.kind.as_str() {
            "doc" => self.children(out),
            "text" => {
                let mut html = escape(self.text.as_deref().unwrap_or_default());
                for mark in self.marks.iter().flatten().rev() {
                    let (open, close) = match mark.kind.as_str() {
                        "bold" => ("<strong>".to_owned(), "</strong>"),
                        "italic" => ("<em>".to_owned(), "</em>"),
                        "underline" => ("<u>".to_owned(), "</u>"),
                        "strike" => ("<s>".to_owned(), "</s>"),
                        "code" => ("<code>".to_owned(), "</code>"),
                        "subscript" => ("<sub>".to_owned(), "</sub>"),
                        "superscript" => ("<sup>".to_owned(), "</sup>"),
                        "link" => {
                            let href = attr_text(&mark.attrs, "href").unwrap_or_default();
                            let target = attr_text(&mark.attrs, "target").map(|t| format!(" target=\"{}\"", escape(&t))).unwrap_or_default();
                            (format!("<a href=\"{}\"{target}>", escape(&href)), "</a>")
                        }
                        _ => (String::new(), ""),
                    };
                    html = format!("{open}{html}{close}");
                }
                out.push_str(&html);
            }
            "paragraph" => self.wrap(out, &format!("<p{align}>"), "</p>"),
            "heading" => {
                let level = attr_text(&self.attrs, "level").unwrap_or_else(|| "1".into());
                self.wrap(out, &format!("<h{level}{align}>"), &format!("</h{level}>"));
            }
            "bulletList" => self.wrap(out, "<ul>", "</ul>"),
            "orderedList" => self.wrap(out, "<ol>", "</ol>"),
            "listItem" => self.wrap(out, "<li>", "</li>"),
            "blockquote" => self.wrap(out, "<blockquote>", "</blockquote>"),
            "codeBlock" => self.wrap(out, "<pre><code>", "</code></pre>"),
            "hardBreak" => out.push_str("<br>"),
            "horizontalRule" => out.push_str("<hr>"),
            _ => self.children(out),
        }
    }

    fn wrap(&self, out: &mut String, open: &str, close: &str) {
        out.push_str(open);
        self.children(out);
        out.push_str(close);
    }

    pub fn from_html(html: &str) -> Self {
        let mut parser = Parser { tokens: tokenize(html), at: 0 };
        let mut blocks = parser.blocks(None);
        if blocks.is_empty() {
            return RichText::default();
        }
        for block in &mut blocks {
            block.align();
        }
        RichText::node("doc", None, blocks)
    }

    fn align(&mut self) {
        if matches!(self.kind.as_str(), "paragraph" | "heading") {
            let mut attrs = IndexMap::new();
            attrs.insert("textAlign".to_owned(), Attr::Text("start".into()));
            if let Some(existing) = self.attrs.take() {
                attrs.extend(existing);
            }
            self.attrs = Some(attrs);
        }
        for child in self.content.iter_mut().flatten() {
            child.align();
        }
    }
}

#[derive(Debug)]
enum Token {
    Open(String, Vec<(String, String)>),
    Close(String),
    Text(String),
}

fn decode(text: &str) -> String {
    text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#039;", "'").replace("&#39;", "'").replace("&nbsp;", "\u{a0}").replace("&amp;", "&")
}

fn tokenize(html: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let mut rest = html;
    while !rest.is_empty() {
        if let Some(stripped) = rest.strip_prefix('<') {
            let end = stripped.find('>').unwrap_or(stripped.len());
            let inner = &stripped[..end];
            rest = stripped.get(end + 1..).unwrap_or_default();
            if let Some(name) = inner.strip_prefix('/') {
                out.push(Token::Close(name.trim().to_ascii_lowercase()));
                continue;
            }
            let inner = inner.trim_end_matches('/');
            let (name, attrs) = inner.split_once(char::is_whitespace).unwrap_or((inner, ""));
            out.push(Token::Open(name.to_ascii_lowercase(), attributes(attrs)));
        } else {
            let end = rest.find('<').unwrap_or(rest.len());
            out.push(Token::Text(decode(&rest[..end])));
            rest = &rest[end..];
        }
    }
    out
}

fn attributes(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = text.trim();
    while let Some(eq) = rest.find('=') {
        let name = rest[..eq].trim().to_ascii_lowercase();
        let after = rest[eq + 1..].trim_start();
        let (value, next) = match after.chars().next() {
            Some(q @ ('"' | '\'')) => {
                let body = &after[1..];
                let end = body.find(q).unwrap_or(body.len());
                (&body[..end], body.get(end + 1..).unwrap_or_default())
            }
            _ => {
                let end = after.find(char::is_whitespace).unwrap_or(after.len());
                (&after[..end], &after[end..])
            }
        };
        out.push((name, decode(value)));
        rest = next.trim_start();
    }
    out
}

struct Parser {
    tokens: Vec<Token>,
    at: usize,
}

fn mark_for(name: &str, attrs: &[(String, String)]) -> Option<Mark> {
    let kind = match name {
        "strong" | "b" => "bold",
        "em" | "i" => "italic",
        "u" => "underline",
        "s" | "strike" | "del" => "strike",
        "code" => "code",
        "sub" => "subscript",
        "sup" => "superscript",
        "a" => {
            let mut map = IndexMap::new();
            for key in ["href", "target", "rel"] {
                let value = attrs.iter().find(|(k, _)| k == key).map(|(_, v)| Attr::Text(v.clone())).unwrap_or(Attr::Null);
                map.insert(key.to_owned(), value);
            }
            return Some(Mark { kind: "link".into(), attrs: Some(map) });
        }
        _ => return None,
    };
    Some(Mark { kind: kind.into(), attrs: None })
}

impl Parser {
    fn blocks(&mut self, until: Option<&str>) -> Vec<RichText> {
        let mut out = Vec::new();
        let mut loose = Vec::new();
        while self.at < self.tokens.len() {
            let token = &self.tokens[self.at];
            match token {
                Token::Close(name) if Some(name.as_str()) == until => {
                    self.at += 1;
                    break;
                }
                Token::Close(_) => self.at += 1,
                Token::Open(name, attrs) => {
                    let (name, attrs) = (name.clone(), attrs.clone());
                    let block = match name.as_str() {
                        "p" => Some(RichText::node("paragraph", None, self.inline(&name, Vec::new()))),
                        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                            let mut map = IndexMap::new();
                            map.insert("level".to_owned(), Attr::Int(name[1..].parse().unwrap_or(1)));
                            Some(RichText::node("heading", Some(map), self.inline(&name, Vec::new())))
                        }
                        "ul" | "ol" | "blockquote" | "li" => {
                            self.at += 1;
                            let kind = match name.as_str() {
                                "ul" => "bulletList",
                                "ol" => "orderedList",
                                "li" => "listItem",
                                _ => "blockquote",
                            };
                            Some(RichText::node(kind, None, self.blocks(Some(&name))))
                        }
                        "hr" => {
                            self.at += 1;
                            Some(RichText { kind: "horizontalRule".into(), attrs: None, content: None, marks: None, text: None })
                        }
                        _ if mark_for(&name, &attrs).is_some() || name == "br" => {
                            loose.extend(self.inline_one(Vec::new()));
                            None
                        }
                        _ => {
                            self.at += 1;
                            None
                        }
                    };
                    if let Some(block) = block {
                        if !loose.is_empty() {
                            out.push(RichText::node("paragraph", None, std::mem::take(&mut loose)));
                        }
                        out.push(block);
                    }
                }
                Token::Text(_) => loose.extend(self.inline_one(Vec::new())),
            }
        }
        if !loose.is_empty() {
            out.push(RichText::node("paragraph", None, loose));
        }
        out
    }

    fn inline(&mut self, close: &str, marks: Vec<Mark>) -> Vec<RichText> {
        self.at += 1;
        let mut out = Vec::new();
        while self.at < self.tokens.len() {
            if let Token::Close(name) = &self.tokens[self.at]
                && name == close
            {
                self.at += 1;
                break;
            }
            out.extend(self.inline_one(marks.clone()));
        }
        out
    }

    fn inline_one(&mut self, marks: Vec<Mark>) -> Vec<RichText> {
        match &self.tokens[self.at] {
            Token::Text(text) => {
                let text = text.clone();
                self.at += 1;
                if text.is_empty() { Vec::new() } else { vec![RichText::text_node(text, marks)] }
            }
            Token::Open(name, attrs) if name == "br" => {
                let _ = attrs;
                self.at += 1;
                vec![RichText { kind: "hardBreak".into(), attrs: None, content: None, marks: None, text: None }]
            }
            Token::Open(name, attrs) => {
                let name = name.clone();
                let mut marks = marks;
                if let Some(mark) = mark_for(&name, attrs) {
                    marks.push(mark);
                }
                self.inline(&name, marks)
            }
            Token::Close(_) => {
                self.at += 1;
                Vec::new()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_a_paragraph() {
        let doc = RichText::from_html("<p>Hello <strong>desc</strong></p>");
        assert_eq!(
            serde_json::to_string(&doc).unwrap(),
            r#"{"type":"doc","content":[{"type":"paragraph","attrs":{"textAlign":"start"},"content":[{"type":"text","text":"Hello "},{"type":"text","marks":[{"type":"bold"}],"text":"desc"}]}]}"#
        );
        assert_eq!(doc.to_html(), "<p>Hello <strong>desc</strong></p>");
        assert!(RichText::default().is_blank());
        assert!(!doc.is_blank());
    }
}
