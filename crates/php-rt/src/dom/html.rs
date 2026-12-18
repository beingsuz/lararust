use super::entities;
use super::html_data::{closes, end_priority, is_empty, is_known};
use super::tree::{Kind, Tree};
use super::ParseError;

pub const NOIMPLIED: i64 = 8192;
pub const NODEFDTD: i64 = 4;

pub fn decode(bytes: &[u8]) -> (String, Option<String>) {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return (crate::bytes::from_bytes(rest), None);
    }
    if bytes.starts_with(b"<?xm") {
        return (crate::bytes::from_bytes(bytes), None);
    }
    let Some(first) = bytes.iter().position(|b| *b >= 0x80) else {
        return (bytes.iter().map(|b| *b as char).collect(), None);
    };
    let declared = meta_charset(&bytes[..first]).or_else(|| find_encoding(&bytes[first..]));
    let utf8 = declared.as_deref().is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "utf-8" | "utf8"));
    if utf8 {
        let text = match std::str::from_utf8(bytes) {
            Ok(text) => text.to_owned(),
            Err(err) => {
                let (good, rest) = bytes.split_at(err.valid_up_to());
                let mut text = String::from_utf8_lossy(good).into_owned();
                text.extend(rest.iter().map(|b| *b as char));
                text
            }
        };
        return (text, declared);
    }
    (bytes.iter().map(|b| *b as char).collect(), declared)
}

fn find_ci(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w.eq_ignore_ascii_case(needle))
}

fn charset_token(bytes: &[u8]) -> Option<String> {
    let end = bytes.iter().position(|b| !(b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b':' | b'/'))).unwrap_or(bytes.len());
    (end > 0).then(|| String::from_utf8_lossy(&bytes[..end]).into_owned())
}

fn find_encoding(bytes: &[u8]) -> Option<String> {
    let at = find_ci(bytes, b"HTTP-EQUIV")?;
    let rest = &bytes[at..];
    let at = find_ci(rest, b"CONTENT")?;
    let rest = &rest[at..];
    let at = find_ci(rest, b"CHARSET=")?;
    charset_token(&rest[at + 8..])
}

fn meta_charset(bytes: &[u8]) -> Option<String> {
    let mut from = 0;
    while let Some(at) = find_ci(&bytes[from..], b"<meta") {
        let start = from + at;
        let end = bytes[start..].iter().position(|b| *b == b'>').map(|e| start + e)?;
        let tag = &bytes[start..end];
        if let Some(c) = find_ci(tag, b"charset") {
            let mut rest = &tag[c + 7..];
            while let [b' ' | b'\t', tail @ ..] = rest {
                rest = tail;
            }
            if let [b'=', tail @ ..] = rest {
                let mut value = tail;
                while let [b' ' | b'\t' | b'"' | b'\'', more @ ..] = value {
                    value = more;
                }
                if let Some(token) = charset_token(value) {
                    return Some(token);
                }
            }
        }
        from = end;
    }
    None
}

struct Parser<'a> {
    src: Vec<char>,
    pos: usize,
    line: usize,
    tree: &'a mut Tree,
    stack: Vec<(String, usize)>,
    html_level: u8,
    depth: usize,
    noimplied: bool,
    errors: Vec<ParseError>,
}

pub fn parse(tree: &mut Tree, text: &str, options: i64) -> Vec<ParseError> {
    let mut parser = Parser {
        src: text.chars().collect(),
        pos: 0,
        line: 1,
        tree,
        stack: Vec::new(),
        html_level: 0,
        depth: 0,
        noimplied: options & NOIMPLIED != 0,
        errors: Vec::new(),
    };
    parser.document();
    if options & NODEFDTD == 0 && parser.tree.doctype().is_none() {
        let dtd = parser.tree.add(Kind::Doctype, "html", "");
        parser.tree.nodes[dtd].public_id = Some("-//W3C//DTD HTML 4.0 Transitional//EN".into());
        parser.tree.nodes[dtd].system_id = Some("http://www.w3.org/TR/REC-html40/loose.dtd".into());
        parser.tree.nodes[dtd].parent = Some(0);
        parser.tree.nodes[0].children.insert(0, dtd);
    }
    parser.errors
}

fn is_blank(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

fn is_xml_char(c: u32) -> bool {
    matches!(c, 0x9 | 0xA | 0xD | 0x20..=0xD7FF | 0xE000..=0xFFFD | 0x10000..=0x10FFFF)
}

impl Parser<'_> {
    fn cur(&self) -> char {
        self.at(0)
    }

    fn at(&self, offset: usize) -> char {
        self.src.get(self.pos + offset).copied().unwrap_or('\0')
    }

    fn eof(&self) -> bool {
        self.pos >= self.src.len()
    }

    fn next(&mut self) {
        if let Some(c) = self.src.get(self.pos) {
            if *c == '\n' {
                self.line += 1;
            }
            self.pos += 1;
        }
    }

    fn skip(&mut self, n: usize) {
        for _ in 0..n {
            self.next();
        }
    }

    fn skip_blanks(&mut self) {
        while !self.eof() && is_blank(self.cur()) {
            self.next();
        }
    }

    fn starts_ci(&self, text: &str) -> bool {
        text.chars().enumerate().all(|(i, c)| self.at(i).eq_ignore_ascii_case(&c))
    }

    fn error(&mut self, code: i64, message: String) {
        let column = self.src[..self.pos].iter().rev().take_while(|c| **c != '\n').count() as i64 + 1;
        self.errors.push(ParseError { level: 2, code, column, message: format!("{message}\n"), line: self.line as i64 });
    }

    fn name(&self) -> Option<&str> {
        self.stack.last().map(|(n, _)| n.as_str())
    }

    fn node(&self) -> Option<usize> {
        self.stack.last().map(|(_, id)| *id)
    }

    fn push(&mut self, name: &str, attrs: Vec<(String, Option<String>)>) {
        if self.html_level < 3 && name == "head" {
            self.html_level = 3;
        }
        if self.html_level < 10 && name == "body" {
            self.html_level = 10;
        }
        let local = match name.split_once(':') {
            Some((prefix, local)) if !prefix.is_empty() && !local.is_empty() => local,
            _ => name,
        };
        let id = self.tree.element(local);
        for (attr, value) in attrs {
            let a = self.tree.add(Kind::Attr, &attr, value.as_deref().unwrap_or(""));
            self.tree.nodes[a].bare = value.is_none();
            self.tree.attach_attr(id, a);
        }
        match self.node() {
            Some(parent) => self.tree.append(parent, id),
            None => match self.tree.nodes[0].children.first().copied() {
                Some(first) if self.tree.kind(first) == Kind::Element => self.tree.append(first, id),
                _ => self.tree.append(0, id),
            },
        }
        self.stack.push((name.to_owned(), id));
    }

    fn pop(&mut self) {
        self.stack.pop();
    }

    fn characters(&mut self, text: &str) {
        if let Some(node) = self.node() {
            self.tree.push_text(node, text);
        }
    }

    fn cdata(&mut self, text: &str) {
        let Some(node) = self.node() else { return };
        if let Some(last) = self.tree.nodes[node].children.last().copied()
            && self.tree.kind(last) == Kind::CData
        {
            self.tree.nodes[last].value.push_str(text);
            return;
        }
        let id = self.tree.add(Kind::CData, "#cdata-section", text);
        self.tree.append(node, id);
    }

    fn misc(&mut self, kind: Kind, name: &str, value: &str) {
        let id = self.tree.add(kind, name, value);
        let parent = self.node().unwrap_or(0);
        self.tree.append(parent, id);
    }

    fn auto_close(&mut self, new: &str) {
        while let Some(top) = self.name() {
            if !closes(new, top) {
                break;
            }
            self.pop();
        }
    }

    fn check_implied(&mut self, new: &str) {
        if self.noimplied || new == "html" {
            return;
        }
        if self.stack.is_empty() {
            self.push("html", Vec::new());
        }
        if new == "body" || new == "head" {
            return;
        }
        if self.stack.len() <= 1 && matches!(new, "script" | "style" | "meta" | "link" | "title" | "base") {
            if self.html_level >= 3 {
                return;
            }
            self.push("head", Vec::new());
        } else if !matches!(new, "noframes" | "frame" | "frameset") {
            if self.html_level >= 10 {
                return;
            }
            if self.stack.iter().any(|(n, _)| n == "body" || n == "head") {
                return;
            }
            self.push("body", Vec::new());
        }
    }

    fn check_paragraph(&mut self) {
        let needs = match self.name() {
            None => true,
            Some(tag) => tag == "html" || tag == "head",
        };
        if needs {
            self.auto_close("p");
            self.check_implied("p");
            self.push("p", Vec::new());
        }
    }

    fn document(&mut self) {
        self.skip_blanks();
        if self.eof() {
            self.error(4, "Document is empty".into());
        }
        self.leading_misc();
        if self.cur() == '<' && self.at(1) == '!' && self.starts_ci("<!DOCTYPE") {
            self.doctype();
        }
        self.leading_misc();
        self.content();
        self.stack.clear();
    }

    fn leading_misc(&mut self) {
        self.skip_blanks();
        while self.cur() == '<' && (self.at(1) == '?' || (self.at(1) == '!' && self.at(2) == '-' && self.at(3) == '-')) {
            if self.at(1) == '?' {
                self.pi();
            } else {
                self.comment();
            }
            self.skip_blanks();
        }
    }

    fn content(&mut self) {
        let mut current: Option<String> = self.name().map(str::to_owned);
        let mut depth = self.stack.len();
        loop {
            if self.cur() == '<' && self.at(1) == '/' {
                if self.end_tag() && (current.is_some() || self.stack.is_empty()) {
                    current = self.name().map(str::to_owned);
                    depth = self.stack.len();
                }
                continue;
            }
            if self.cur() == '<' && (self.at(1).is_ascii_alphabetic() || self.at(1) == '_' || self.at(1) == ':') {
                let name = self.peek_tag_name();
                if let (Some(name), Some(top)) = (&name, self.name())
                    && closes(name, top)
                {
                    let name = name.clone();
                    self.auto_close(&name);
                    continue;
                }
            }
            if !self.stack.is_empty() && depth >= self.stack.len() && current.as_deref() != self.name() {
                current = self.name().map(str::to_owned);
                depth = self.stack.len();
                continue;
            }
            if !self.eof() && matches!(current.as_deref(), Some("script" | "style")) {
                self.script();
                continue;
            }
            if self.cur() == '<' && self.at(1) == '!' && self.starts_ci("<!DOCTYPE") {
                self.error(800, "Misplaced DOCTYPE declaration".into());
                self.doctype();
            }
            if self.cur() == '<' && self.at(1) == '!' && self.at(2) == '-' && self.at(3) == '-' {
                self.comment();
            } else if self.cur() == '<' && self.at(1) == '?' {
                self.pi();
            } else if self.cur() == '<' && self.at(1).is_ascii_alphabetic() {
                self.element();
                current = self.name().map(str::to_owned);
                depth = self.stack.len();
            } else if self.cur() == '<' {
                self.characters("<");
                self.next();
            } else if self.cur() == '&' {
                self.reference();
            } else if self.eof() {
                self.stack.clear();
                break;
            } else {
                self.char_data();
            }
        }
    }

    fn peek_tag_name(&self) -> Option<String> {
        let mut i = 1;
        let first = self.at(i);
        if !(first.is_ascii_alphabetic() || first == '_' || first == ':' || first == '.') {
            return None;
        }
        let mut out = String::new();
        loop {
            let c = self.at(i);
            if c.is_ascii_alphanumeric() || matches!(c, ':' | '-' | '_' | '.') {
                out.push(c.to_ascii_lowercase());
                i += 1;
            } else {
                break;
            }
        }
        Some(out)
    }

    fn html_name(&mut self) -> Option<String> {
        let first = self.cur();
        if !(first.is_ascii_alphabetic() || first == '_' || first == ':' || first == '.') {
            return None;
        }
        let mut out = String::new();
        while self.cur().is_ascii_alphanumeric() || matches!(self.cur(), ':' | '-' | '_' | '.') {
            out.push(self.cur().to_ascii_lowercase());
            self.next();
        }
        Some(out)
    }

    fn xml_name(&mut self) -> Option<String> {
        let first = self.cur();
        if !(first.is_alphabetic() || first == '_' || first == ':') {
            return None;
        }
        let mut out = String::new();
        while self.cur().is_alphanumeric() || matches!(self.cur(), ':' | '-' | '_' | '.') || (self.cur() as u32 >= 0x80 && !self.eof()) {
            out.push(self.cur());
            self.next();
        }
        Some(out)
    }

    fn quoted(&mut self) -> Option<String> {
        let quote = self.cur();
        if quote != '"' && quote != '\'' {
            return None;
        }
        self.next();
        let mut out = String::new();
        while !self.eof() && self.cur() != quote {
            out.push(self.cur());
            self.next();
        }
        if self.cur() == quote {
            self.next();
        }
        Some(out)
    }

    fn doctype(&mut self) {
        self.skip(9);
        self.skip_blanks();
        let name = self.xml_name();
        if name.is_none() {
            self.error(68, "htmlParseDocTypeDecl : no DOCTYPE name !".into());
        }
        self.skip_blanks();
        let (mut public, mut system) = (None, None);
        if self.starts_ci("PUBLIC") {
            self.skip(6);
            self.skip_blanks();
            public = self.quoted();
            self.skip_blanks();
            system = self.quoted();
        } else if self.starts_ci("SYSTEM") {
            self.skip(6);
            self.skip_blanks();
            system = self.quoted();
        }
        self.skip_blanks();
        if self.cur() != '>' {
            self.error(61, "DOCTYPE improperly terminated".into());
            while !self.eof() && self.cur() != '>' {
                self.next();
            }
        }
        if self.cur() == '>' {
            self.next();
        }
        if self.tree.doctype().is_some() {
            return;
        }
        let dtd = self.tree.add(Kind::Doctype, name.as_deref().unwrap_or(""), "");
        self.tree.nodes[dtd].public_id = public;
        self.tree.nodes[dtd].system_id = system;
        self.tree.nodes[dtd].parent = Some(0);
        self.tree.nodes[0].children.insert(0, dtd);
    }

    fn comment(&mut self) {
        self.skip(4);
        let mut body = String::new();
        loop {
            if self.eof() {
                self.error(45, format!("Comment not terminated \n<!--{}", body.chars().take(50).collect::<String>()));
                return;
            }
            if self.cur() == '-' && self.at(1) == '-' && self.at(2) == '>' {
                self.skip(3);
                break;
            }
            body.push(self.cur());
            self.next();
        }
        self.misc(Kind::Comment, "#comment", &body);
    }

    fn pi(&mut self) {
        self.skip(2);
        let Some(target) = self.xml_name() else {
            self.error(46, "PI processing instruction name expected".into());
            while !self.eof() && self.cur() != '>' {
                self.next();
            }
            if self.cur() == '>' {
                self.next();
            }
            return;
        };
        self.skip_blanks();
        let mut body = String::new();
        while !self.eof() && self.cur() != '>' {
            body.push(self.cur());
            self.next();
        }
        if self.eof() {
            self.error(46, format!("PI {target} never end ..."));
            return;
        }
        self.next();
        self.misc(Kind::Pi, &target, &body);
    }

    fn char_ref(&mut self) -> u32 {
        let mut value: u32 = 0;
        let hex = matches!(self.at(2), 'x' | 'X');
        self.skip(if hex { 3 } else { 2 });
        while self.cur() != ';' {
            let digit = if hex { self.cur().to_digit(16) } else { self.cur().to_digit(10) };
            match digit {
                Some(d) => {
                    if value < 0x110000 {
                        value = value * if hex { 16 } else { 10 } + d;
                    }
                }
                None => {
                    self.error(if hex { 6 } else { 7 }, "htmlParseCharRef: missing semicolon".into());
                    break;
                }
            }
            self.next();
        }
        if self.cur() == ';' {
            self.next();
        }
        if is_xml_char(value) {
            value
        } else if value >= 0x110000 {
            self.error(9, "htmlParseCharRef: value too large".into());
            0
        } else {
            self.error(9, format!("htmlParseCharRef: invalid xmlChar value {value}"));
            0
        }
    }

    fn entity_ref(&mut self) -> (Option<String>, Option<u32>) {
        self.next();
        let Some(name) = self.xml_name() else {
            self.error(68, "htmlParseEntityRef: no name".into());
            return (None, None);
        };
        if self.cur() == ';' {
            let value = entities::by_name(&name);
            if value.is_some() {
                self.next();
            }
            (Some(name), value)
        } else {
            self.error(23, "htmlParseEntityRef: expecting ';'".into());
            (Some(name), None)
        }
    }

    fn reference(&mut self) {
        if self.at(1) == '#' {
            let code = self.char_ref();
            if code == 0 {
                return;
            }
            self.check_paragraph();
            self.characters(&char::from_u32(code).unwrap_or('\u{FFFD}').to_string());
            return;
        }
        match self.entity_ref() {
            (None, _) => {
                self.check_paragraph();
                self.characters("&");
            }
            (Some(name), None) => {
                self.check_paragraph();
                self.characters(&format!("&{name}"));
            }
            (Some(_), Some(code)) => {
                self.check_paragraph();
                self.characters(&char::from_u32(code).unwrap_or('\u{FFFD}').to_string());
            }
        }
    }

    fn char_data(&mut self) {
        let mut buf = String::new();
        while !self.eof() && self.cur() != '<' && self.cur() != '&' {
            let c = self.cur();
            if is_xml_char(c as u32) {
                buf.push(c);
            } else {
                self.error(9, format!("Invalid char in CDATA 0x{:X}", c as u32));
            }
            self.next();
        }
        if buf.is_empty() {
            return;
        }
        let blank = buf.chars().all(is_blank) && (self.eof() || self.cur() == '<');
        if !blank {
            self.check_paragraph();
        }
        self.characters(&buf);
    }

    fn script(&mut self) {
        let mut buf = String::new();
        while !self.eof() {
            if self.cur() == '<' && self.at(1) == '/' && self.at(2).is_ascii_alphabetic() {
                break;
            }
            let c = self.cur();
            if is_xml_char(c as u32) {
                buf.push(c);
            } else {
                self.error(9, format!("Invalid char in CDATA 0x{:X}", c as u32));
            }
            self.next();
        }
        if !buf.is_empty() {
            self.cdata(&buf);
        }
    }

    fn attr_value(&mut self, stop: Option<char>) -> String {
        let mut out = String::new();
        while !self.eof() && Some(self.cur()) != stop {
            if stop.is_none() && (self.cur() == '>' || is_blank(self.cur())) {
                break;
            }
            if self.cur() == '&' {
                if self.at(1) == '#' {
                    let code = self.char_ref();
                    if let Some(c) = char::from_u32(code).filter(|_| code != 0) {
                        out.push(c);
                    }
                } else {
                    match self.entity_ref() {
                        (None, _) => out.push('&'),
                        (Some(name), None) => {
                            out.push('&');
                            out.push_str(&name);
                        }
                        (Some(_), Some(code)) => out.push(char::from_u32(code).unwrap_or('\u{FFFD}')),
                    }
                }
            } else {
                out.push(self.cur());
                self.next();
            }
        }
        out
    }

    fn attribute(&mut self) -> Option<(String, Option<String>)> {
        let Some(name) = self.html_name() else {
            self.error(68, "error parsing attribute name".into());
            return None;
        };
        self.skip_blanks();
        let mut value = None;
        if self.cur() == '=' {
            self.next();
            self.skip_blanks();
            value = Some(match self.cur() {
                '"' | '\'' => {
                    let quote = self.cur();
                    self.next();
                    let v = self.attr_value(Some(quote));
                    if self.cur() == quote {
                        self.next();
                    } else {
                        self.error(38, "AttValue: \" expected".into());
                    }
                    v
                }
                _ => self.attr_value(None),
            });
        }
        Some((name, value))
    }

    fn start_tag(&mut self) -> i32 {
        self.next();
        let Some(name) = self.html_name() else {
            self.error(68, "htmlParseStartTag: invalid element name".into());
            while !self.eof() && self.cur() != '>' {
                self.next();
            }
            return -1;
        };
        self.auto_close(&name);
        self.check_implied(&name);
        let mut discard = false;
        if !self.stack.is_empty() && name == "html" {
            self.error(800, "htmlParseStartTag: misplaced <html> tag".into());
            discard = true;
            self.depth += 1;
        }
        if self.stack.len() != 1 && name == "head" {
            self.error(800, "htmlParseStartTag: misplaced <head> tag".into());
            discard = true;
            self.depth += 1;
        }
        if name == "body" && self.stack.iter().any(|(n, _)| n == "body") {
            self.error(800, "htmlParseStartTag: misplaced <body> tag".into());
            discard = true;
            self.depth += 1;
        }
        self.skip_blanks();
        let mut attrs: Vec<(String, Option<String>)> = Vec::new();
        while !self.eof() && self.cur() != '>' && !(self.cur() == '/' && self.at(1) == '>') {
            match self.attribute() {
                Some((attr, value)) => {
                    if attrs.iter().any(|(n, _)| *n == attr) {
                        self.error(42, format!("Attribute {attr} redefined"));
                    } else {
                        attrs.push((attr, value));
                    }
                }
                None => {
                    while !self.eof() && !is_blank(self.cur()) && self.cur() != '>' && !(self.cur() == '/' && self.at(1) == '>') {
                        self.next();
                    }
                }
            }
            self.skip_blanks();
        }
        if !discard {
            self.push(&name, attrs);
        }
        i32::from(discard)
    }

    fn element(&mut self) {
        let failed = self.start_tag();
        let Some(name) = self.name().map(str::to_owned).filter(|_| failed != -1) else {
            if self.cur() == '>' {
                self.next();
            }
            return;
        };
        if !is_known(&name) {
            self.error(801, format!("Tag {name} invalid"));
        }
        if self.cur() == '/' && self.at(1) == '>' {
            self.skip(2);
            self.pop();
            return;
        }
        if self.cur() == '>' {
            self.next();
        } else {
            self.error(73, format!("Couldn't find end of Start Tag {name}"));
            self.pop();
            return;
        }
        if is_empty(&name) {
            self.pop();
        }
    }

    fn end_tag(&mut self) -> bool {
        self.skip(2);
        let Some(name) = self.html_name() else { return false };
        self.skip_blanks();
        if self.cur() != '>' {
            self.error(73, "End tag : expected '>'".into());
            while !self.eof() && self.cur() != '>' {
                self.next();
            }
        }
        if self.cur() == '>' {
            self.next();
        }
        if self.depth > 0 && matches!(name.as_str(), "html" | "body" | "head") {
            self.depth -= 1;
            return false;
        }
        let Some(index) = self.stack.iter().rposition(|(n, _)| *n == name) else {
            self.error(76, format!("Unexpected end tag : {name}"));
            return false;
        };
        let priority = end_priority(&name);
        if self.stack[index + 1..].iter().any(|(n, _)| end_priority(n) > priority) {
            if self.name() != Some(name.as_str()) {
                let top = self.name().unwrap_or_default().to_owned();
                self.error(76, format!("Opening and ending tag mismatch: {name} and {top}"));
            }
            return false;
        }
        while self.name() != Some(name.as_str()) {
            self.pop();
        }
        self.pop();
        true
    }
}
