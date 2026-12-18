use super::ParseError;
use super::tree::{Kind, Tree};

pub struct Parsed {
    pub tree: Tree,
    pub errors: Vec<ParseError>,
    pub ok: bool,
}

struct Parser {
    src: Vec<char>,
    pos: usize,
    line: usize,
    tree: Tree,
    errors: Vec<ParseError>,
    keep_blanks: bool,
}

struct Fatal;

type Step<T = ()> = Result<T, Fatal>;

fn is_blank(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

fn name_start(c: char) -> bool {
    c.is_alphabetic() || c == '_' || c == ':' || (c as u32 >= 0x80 && c != '\0')
}

fn name_char(c: char) -> bool {
    name_start(c) || c.is_ascii_digit() || c == '-' || c == '.'
}

pub fn decode(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(200)]).to_ascii_lowercase();
    let latin1 = head.starts_with("<?xml") && head.split("?>").next().is_some_and(|decl| decl.contains("iso-8859-1") || decl.contains("latin1"));
    if latin1 {
        return bytes.iter().map(|b| *b as char).collect();
    }
    crate::bytes::from_bytes(bytes)
}

pub fn parse(text: &str, keep_blanks: bool) -> Parsed {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut parser = Parser { src: normalized.chars().collect(), pos: 0, line: 1, tree: Tree::new(false), errors: Vec::new(), keep_blanks };
    let ok = parser.document().is_ok();
    Parsed { tree: parser.tree, errors: parser.errors, ok }
}

impl Parser {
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

    fn starts(&self, text: &str) -> bool {
        text.chars().enumerate().all(|(i, c)| self.at(i) == c)
    }

    fn skip_blanks(&mut self) -> bool {
        let start = self.pos;
        while !self.eof() && is_blank(self.cur()) {
            self.next();
        }
        self.pos > start
    }

    fn fatal(&mut self, code: i64, message: String) -> Fatal {
        let column = self.src[..self.pos].iter().rev().take_while(|c| **c != '\n').count() as i64 + 1;
        self.errors.push(ParseError { level: 3, code, column, message: format!("{message}\n"), line: self.line as i64 });
        Fatal
    }

    fn name(&mut self) -> Option<String> {
        if !name_start(self.cur()) {
            return None;
        }
        let mut out = String::new();
        while !self.eof() && name_char(self.cur()) {
            out.push(self.cur());
            self.next();
        }
        Some(out)
    }

    fn quoted(&mut self) -> Step<String> {
        let quote = self.cur();
        if quote != '"' && quote != '\'' {
            return Err(self.fatal(39, "AttValue: \" or ' expected".into()));
        }
        self.next();
        let mut out = String::new();
        while !self.eof() && self.cur() != quote {
            out.push(self.cur());
            self.next();
        }
        if self.eof() {
            return Err(self.fatal(40, "Unfinished System or Public ID \" or ' expected".into()));
        }
        self.next();
        Ok(out)
    }

    fn document(&mut self) -> Step {
        if self.starts("<?xml") && is_blank(self.at(5)) {
            self.declaration()?;
        }
        self.misc()?;
        if self.starts("<!DOCTYPE") {
            self.doctype()?;
            self.misc()?;
        }
        if self.eof() {
            return Err(self.fatal(4, "Document is empty".into()));
        }
        if self.cur() != '<' {
            return Err(self.fatal(4, "Start tag expected, '<' not found".into()));
        }
        self.element(0)?;
        self.misc()?;
        if !self.eof() {
            return Err(self.fatal(5, "Extra content at the end of the document".into()));
        }
        Ok(())
    }

    fn declaration(&mut self) -> Step {
        self.skip(5);
        loop {
            self.skip_blanks();
            if self.starts("?>") {
                self.skip(2);
                return Ok(());
            }
            let Some(key) = self.name() else {
                return Err(self.fatal(57, "parsing XML declaration: '?>' expected".into()));
            };
            self.skip_blanks();
            if self.cur() != '=' {
                return Err(self.fatal(75, "Blank needed here".into()));
            }
            self.next();
            self.skip_blanks();
            let value = self.quoted()?;
            match key.as_str() {
                "version" => self.tree.version = Some(value),
                "encoding" => self.tree.encoding = Some(value),
                "standalone" => self.tree.standalone = value == "yes",
                _ => {}
            }
        }
    }

    fn misc(&mut self) -> Step {
        loop {
            self.skip_blanks();
            if self.starts("<!--") {
                self.comment(0)?;
            } else if self.starts("<?") {
                self.pi(0)?;
            } else {
                return Ok(());
            }
        }
    }

    fn doctype(&mut self) -> Step {
        self.skip(9);
        self.skip_blanks();
        let Some(name) = self.name() else {
            return Err(self.fatal(68, "xmlParseDocTypeDecl : no DOCTYPE name !".into()));
        };
        self.skip_blanks();
        let (mut public, mut system) = (None, None);
        if self.starts("PUBLIC") {
            self.skip(6);
            self.skip_blanks();
            public = Some(self.quoted()?);
            self.skip_blanks();
            if self.cur() == '"' || self.cur() == '\'' {
                system = Some(self.quoted()?);
            }
        } else if self.starts("SYSTEM") {
            self.skip(6);
            self.skip_blanks();
            system = Some(self.quoted()?);
        }
        self.skip_blanks();
        if self.cur() == '[' {
            let mut depth = 0;
            while !self.eof() {
                match self.cur() {
                    '[' => depth += 1,
                    ']' => {
                        depth -= 1;
                        if depth == 0 {
                            self.next();
                            break;
                        }
                    }
                    _ => {}
                }
                self.next();
            }
            self.skip_blanks();
        }
        if self.cur() != '>' {
            return Err(self.fatal(61, "DOCTYPE improperly terminated".into()));
        }
        self.next();
        let dtd = self.tree.add(Kind::Doctype, &name, "");
        self.tree.nodes[dtd].public_id = public;
        self.tree.nodes[dtd].system_id = system;
        self.tree.append(0, dtd);
        Ok(())
    }

    fn comment(&mut self, parent: usize) -> Step {
        self.skip(4);
        let mut body = String::new();
        loop {
            if self.eof() {
                return Err(self.fatal(45, "Comment not terminated".into()));
            }
            if self.starts("-->") {
                self.skip(3);
                break;
            }
            if self.starts("--") {
                return Err(self.fatal(80, "Double hyphen within comment".into()));
            }
            body.push(self.cur());
            self.next();
        }
        let id = self.tree.add(Kind::Comment, "#comment", &body);
        self.tree.append(parent, id);
        Ok(())
    }

    fn pi(&mut self, parent: usize) -> Step {
        self.skip(2);
        let Some(target) = self.name() else {
            return Err(self.fatal(46, "xmlParsePI : no target name".into()));
        };
        if target.eq_ignore_ascii_case("xml") {
            return Err(self.fatal(64, "XML declaration allowed only at the start of the document".into()));
        }
        self.skip_blanks();
        let mut body = String::new();
        loop {
            if self.eof() {
                return Err(self.fatal(47, format!("PI {target} never end ...")));
            }
            if self.starts("?>") {
                self.skip(2);
                break;
            }
            body.push(self.cur());
            self.next();
        }
        let id = self.tree.add(Kind::Pi, &target, &body);
        self.tree.append(parent, id);
        Ok(())
    }

    fn reference(&mut self, out: &mut String) -> Step {
        if self.at(1) == '#' {
            let hex = self.at(2) == 'x';
            self.skip(if hex { 3 } else { 2 });
            let mut value: u32 = 0;
            let mut digits = 0;
            while self.cur() != ';' {
                let Some(d) = self.cur().to_digit(if hex { 16 } else { 10 }) else {
                    return Err(self.fatal(if hex { 6 } else { 7 }, "xmlParseCharRef: invalid decimal value".into()));
                };
                value = value.saturating_mul(if hex { 16 } else { 10 }).saturating_add(d);
                digits += 1;
                self.next();
            }
            self.next();
            match char::from_u32(value).filter(|_| digits > 0 && value != 0) {
                Some(c) => out.push(c),
                None => return Err(self.fatal(9, format!("xmlParseCharRef: invalid xmlChar value {value}"))),
            }
            return Ok(());
        }
        self.next();
        let Some(name) = self.name() else {
            return Err(self.fatal(68, "xmlParseEntityRef: no name".into()));
        };
        if self.cur() != ';' {
            return Err(self.fatal(23, "EntityRef: expecting ';'".into()));
        }
        self.next();
        let c = match name.as_str() {
            "lt" => '<',
            "gt" => '>',
            "amp" => '&',
            "quot" => '"',
            "apos" => '\'',
            _ => return Err(self.fatal(26, format!("Entity '{name}' not defined"))),
        };
        out.push(c);
        Ok(())
    }

    fn element(&mut self, parent: usize) -> Step {
        let start_line = self.line;
        self.next();
        let Some(qname) = self.name() else {
            return Err(self.fatal(68, "StartTag: invalid element name".into()));
        };
        let id = self.tree.element(&qname);
        let mut seen: Vec<String> = Vec::new();
        loop {
            let blank = self.skip_blanks();
            if self.cur() == '>' || self.starts("/>") {
                break;
            }
            if self.eof() {
                return Err(self.fatal(73, format!("Couldn't find end of Start Tag {qname} line {start_line}")));
            }
            if !blank {
                return Err(self.fatal(65, "attributes construct error".into()));
            }
            let Some(attr) = self.name() else {
                return Err(self.fatal(65, "attributes construct error".into()));
            };
            self.skip_blanks();
            if self.cur() != '=' {
                return Err(self.fatal(41, format!("Specification mandates value for attribute {attr}")));
            }
            self.next();
            self.skip_blanks();
            let quote = self.cur();
            if quote != '"' && quote != '\'' {
                self.fatal(39, "AttValue: \" or ' expected".into());
                self.fatal(65, "attributes construct error".into());
                let fatal = self.fatal(73, format!("Couldn't find end of Start Tag {qname} line {start_line}"));
                if parent == 0 {
                    self.fatal(5, "Extra content at the end of the document".into());
                }
                return Err(fatal);
            }
            self.next();
            let mut value = String::new();
            while !self.eof() && self.cur() != quote {
                match self.cur() {
                    '<' => return Err(self.fatal(38, "Unescaped '<' not allowed in attributes values".into())),
                    '&' => self.reference(&mut value)?,
                    c => {
                        value.push(if is_blank(c) { ' ' } else { c });
                        self.next();
                    }
                }
            }
            if self.eof() {
                return Err(self.fatal(40, "AttValue: ' expected".into()));
            }
            self.next();
            if seen.contains(&attr) {
                return Err(self.fatal(42, format!("Attribute {attr} redefined")));
            }
            seen.push(attr.clone());
            if attr == "xmlns" {
                self.tree.nodes[id].ns_decls.push((None, value));
            } else if let Some(prefix) = attr.strip_prefix("xmlns:") {
                self.tree.nodes[id].ns_decls.push((Some(prefix.to_owned()), value));
            } else {
                let a = self.tree.add(Kind::Attr, &attr, &value);
                if let Some((prefix, local)) = attr.split_once(':') {
                    self.tree.nodes[a].prefix = Some(prefix.to_owned());
                    self.tree.nodes[a].name = local.to_owned();
                }
                self.tree.attach_attr(id, a);
            }
        }
        if let Some((prefix, local)) = qname.split_once(':') {
            self.tree.nodes[id].prefix = Some(prefix.to_owned());
            self.tree.nodes[id].name = local.to_owned();
        }
        self.tree.append(parent, id);
        let element_prefix = self.tree.nodes[id].prefix.clone();
        self.tree.nodes[id].ns = self.tree.lookup_ns(id, element_prefix.as_deref());
        if self.starts("/>") {
            self.skip(2);
            return Ok(());
        }
        self.next();
        self.content(id, &qname, start_line)
    }

    fn flush_text(&mut self, parent: usize, text: &mut String) {
        if text.is_empty() {
            return;
        }
        let blank = text.chars().all(is_blank);
        let keep = self.keep_blanks || !blank || {
            let children = &self.tree.nodes[parent].children;
            let last_text = children.last().is_some_and(|c| matches!(self.tree.kind(*c), Kind::Text | Kind::CData));
            (children.is_empty() && self.starts("</")) || last_text
        };
        if keep {
            self.tree.push_text(parent, text);
        }
        text.clear();
    }

    fn content(&mut self, parent: usize, qname: &str, start_line: usize) -> Step {
        let mut text = String::new();
        loop {
            if self.eof() {
                self.flush_text(parent, &mut text);
                return Err(self.fatal(77, format!("Premature end of data in tag {qname} line {start_line}")));
            }
            match self.cur() {
                '<' => {
                    self.flush_text(parent, &mut text);
                    if self.starts("</") {
                        self.skip(2);
                        let close = self.name().unwrap_or_default();
                        if close != qname {
                            return Err(self.fatal(76, format!("Opening and ending tag mismatch: {qname} line {start_line} and {close}")));
                        }
                        self.skip_blanks();
                        if self.cur() != '>' {
                            return Err(self.fatal(73, "expected '>'".into()));
                        }
                        self.next();
                        return Ok(());
                    } else if self.starts("<!--") {
                        self.comment(parent)?;
                    } else if self.starts("<![CDATA[") {
                        self.skip(9);
                        let mut body = String::new();
                        loop {
                            if self.eof() {
                                return Err(self.fatal(63, "CData section not finished".into()));
                            }
                            if self.starts("]]>") {
                                self.skip(3);
                                break;
                            }
                            body.push(self.cur());
                            self.next();
                        }
                        let id = self.tree.add(Kind::CData, "#cdata-section", &body);
                        self.tree.append(parent, id);
                    } else if self.starts("<?") {
                        self.pi(parent)?;
                    } else {
                        self.element(parent)?;
                    }
                }
                '&' => {
                    let mut decoded = String::new();
                    self.reference(&mut decoded)?;
                    text.push_str(&decoded);
                }
                ']' if self.starts("]]>") => return Err(self.fatal(62, "Sequence ']]>' not allowed in content".into())),
                c => {
                    text.push(c);
                    self.next();
                }
            }
        }
    }
}
