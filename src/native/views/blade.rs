#[derive(Debug, Clone, PartialEq)]
pub enum Token {
    Text(String),
    Literal(String),
    Echo(String),
    Raw(String),
    Directive(String, Option<String>),
    Php(String),
    Open(String, Vec<Attr>),
    Close(String),
    SelfClosing(String, Vec<Attr>),
    Livewire(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Attr {
    pub name: String,
    pub value: AttrValue,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AttrValue {
    Bare,
    Text(Vec<Piece>),
    Bound(String),
    Spread(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Piece {
    Text(String),
    Echo(String),
}

const DIRECTIVES: &[&str] = &[
    "append", "auth", "aware", "bool", "break", "can", "canany", "cannot", "case", "checked", "choice", "class",
    "component", "componentfirst", "context", "continue", "csrf", "dd", "default", "disabled", "dump", "each", "else",
    "elseauth", "elsecan", "elsecanany", "elsecannot", "elseguest", "elseif", "elsepush", "elsepushif", "empty",
    "endauth", "endcan", "endcanany", "endcannot", "endcomponent", "endcomponentclass", "endcomponentfirst",
    "endcontext", "endempty", "endenv", "enderror", "endfor", "endforeach", "endforelse", "endfragment", "endguest",
    "endif", "endisset", "endlang", "endonce", "endprepend", "endprependonce", "endproduction", "endpush",
    "endpushif", "endpushonce", "endsection", "endsession", "endslot", "endswitch", "endunless", "endwhile", "env",
    "error", "extends", "extendsfirst", "fonts", "for", "foreach", "forelse", "fragment", "guest", "hassection",
    "hasstack", "if", "include", "includefirst", "includeif", "includeisolated", "includeunless", "includewhen",
    "inject", "isset", "js", "json", "lang", "method", "once", "overwrite", "parent", "php", "prepend", "prependonce",
    "production", "props", "push", "pushif", "pushonce", "readonly", "required", "section", "sectionmissing",
    "selected", "session", "show", "slot", "stack", "stop", "style", "switch", "unless", "unset", "use", "vite",
    "verbatim", "vitereactrefresh", "while", "yield", "livewire", "livewirestyles", "livewirescripts", "livewirescriptconfig",
    "this", "entangle", "script", "endscript", "assets", "endassets", "persist", "endpersist", "teleport",
    "endteleport", "island", "endisland", "filamentstyles", "filamentscripts", "capture", "endcapture",
];

pub fn is_directive(name: &str) -> bool {
    DIRECTIVES.contains(&name.to_ascii_lowercase().as_str())
}

pub fn lex(source: &str) -> Vec<Token> {
    let mut lexer = Lexer { src: source, pos: 0, out: Vec::new(), text: String::new() };
    lexer.run();
    lexer.out
}

struct Lexer<'s> {
    src: &'s str,
    pos: usize,
    out: Vec<Token>,
    text: String,
}

impl Lexer<'_> {
    fn rest(&self) -> &str {
        &self.src[self.pos..]
    }

    fn flush(&mut self) {
        if !self.text.is_empty() {
            self.out.push(Token::Text(std::mem::take(&mut self.text)));
        }
    }

    fn push(&mut self, token: Token) {
        self.flush();
        self.out.push(token);
    }

    fn take_until(&mut self, start: usize, end: &str) -> String {
        let body_start = self.pos + start;
        match self.src[body_start..].find(end) {
            Some(i) => {
                let body = self.src[body_start..body_start + i].to_owned();
                self.pos = body_start + i + end.len();
                body
            }
            None => {
                let body = self.src[body_start..].to_owned();
                self.pos = self.src.len();
                body
            }
        }
    }

    fn run(&mut self) {
        while self.pos < self.src.len() {
            let src = self.src;
            let rest = &src[self.pos..];
            if rest.starts_with("{{--") {
                self.take_until(4, "--}}");
            } else if rest.starts_with("@{{") {
                self.flush();
                self.pos += 1;
                let body = self.take_until(2, "}}");
                self.out.push(Token::Literal(format!("{{{{{body}}}}}")));
            } else if rest.starts_with("@@") {
                self.text.push('@');
                self.pos += 2;
                let word: String = self.rest().chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
                self.text.push_str(&word);
                self.pos += word.len();
            } else if rest.starts_with("{!!") {
                let body = self.take_until(3, "!!}");
                self.push(Token::Raw(body.trim().to_owned()));
            } else if rest.starts_with("{{{") {
                let body = self.take_until(3, "}}}");
                self.push(Token::Echo(body.trim().to_owned()));
            } else if rest.starts_with("{{") {
                let body = self.take_until(2, "}}");
                self.push(Token::Echo(body.trim().to_owned()));
            } else if rest.starts_with("<x-") || rest.starts_with("<x:") || rest.starts_with("</x-") || rest.starts_with("</x:") {
                if !self.component_tag() {
                    self.text.push('<');
                    self.pos += 1;
                }
            } else if rest.starts_with("<livewire:") {
                let tag = self.take_until(0, ">");
                self.push(Token::Livewire(format!("{tag}>")));
            } else if rest.starts_with('@') && self.at_word_boundary() && self.directive() {
            } else {
                let c = rest.chars().next().unwrap_or_default();
                self.text.push(c);
                self.pos += c.len_utf8();
            }
        }
        self.flush();
    }

    fn at_word_boundary(&self) -> bool {
        let before = self.src[..self.pos].chars().next_back();
        !before.is_some_and(|c| c.is_alphanumeric() || c == '_')
    }

    fn directive(&mut self) -> bool {
        let after = &self.src[self.pos + 1..];
        let name: String = after.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        if name.is_empty() || !is_directive(&name) {
            return false;
        }
        let lower = name.to_ascii_lowercase();
        let mut end = self.pos + 1 + name.len();
        let spaces = self.src[end..].chars().take_while(|c| *c == ' ' || *c == '\t').count();
        let mut args = None;
        if self.src[end + spaces..].starts_with('(')
            && let Some(close) = balanced(&self.src[end + spaces..])
        {
            args = Some(self.src[end + spaces + 1..end + spaces + close].to_owned());
            end += spaces + close + 1;
        }
        self.pos = end;
        match (lower.as_str(), &args) {
            ("php", None) => {
                let body = self.take_until(0, "@endphp");
                self.push(Token::Php(body));
            }
            ("verbatim", None) => {
                let body = self.take_until(0, "@endverbatim");
                self.push(Token::Literal(body));
            }
            _ => self.push(Token::Directive(lower, args)),
        }
        true
    }

    fn component_tag(&mut self) -> bool {
        let rest = self.rest();
        let closing = rest.starts_with("</");
        let name_start = if closing { 4 } else { 3 };
        let name: String = rest[name_start..]
            .chars()
            .take_while(|c| c.is_alphanumeric() || matches!(c, '-' | '.' | ':' | '_'))
            .collect();
        if name.is_empty() {
            return false;
        }
        let name = if rest.starts_with("<x:") || rest.starts_with("</x:") { format!("slot:{name}") } else { name };
        let raw_len = name_start + name.trim_start_matches("slot:").len();
        if closing {
            let Some(gt) = rest[raw_len..].find('>') else { return false };
            self.pos += raw_len + gt + 1;
            self.push(Token::Close(name));
            return true;
        }
        let Some((attrs, len, self_closing)) = attributes(&rest[raw_len..]) else { return false };
        self.pos += raw_len + len;
        self.push(if self_closing { Token::SelfClosing(name, attrs) } else { Token::Open(name, attrs) });
        true
    }
}

pub fn balanced(text: &str) -> Option<usize> {
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (i, c) in text.char_indices() {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '\'' | '"' => quote = Some(c),
            '(' => depth += 1,
            ')' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

pub fn attributes(text: &str) -> Option<(Vec<Attr>, usize, bool)> {
    let bytes: Vec<char> = text.chars().collect();
    let mut offsets = Vec::with_capacity(bytes.len() + 1);
    let mut acc = 0;
    for c in &bytes {
        offsets.push(acc);
        acc += c.len_utf8();
    }
    offsets.push(acc);
    let mut i = 0;
    let mut attrs = Vec::new();
    loop {
        while i < bytes.len() && bytes[i].is_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            return None;
        }
        if bytes[i] == '>' {
            return Some((attrs, offsets[i + 1], false));
        }
        if bytes[i] == '/' && bytes.get(i + 1) == Some(&'>') {
            return Some((attrs, offsets[i + 2], true));
        }
        if bytes[i] == '{' && bytes.get(i + 1) == Some(&'{') {
            let start = i + 2;
            let mut j = start;
            while j + 1 < bytes.len() && !(bytes[j] == '}' && bytes[j + 1] == '}') {
                j += 1;
            }
            let inner: String = bytes[start..j].iter().collect();
            attrs.push(Attr { name: String::new(), value: AttrValue::Spread(inner.trim().to_owned()) });
            i = j + 2;
            continue;
        }
        if bytes[i] == '@' {
            let start = i;
            while i < bytes.len() && !bytes[i].is_whitespace() && bytes[i] != '=' && bytes[i] != '>' {
                i += 1;
            }
            let name: String = bytes[start..i].iter().collect();
            if bytes.get(i) == Some(&'(') {
                return None;
            }
            let value = quoted(&bytes, &mut i);
            attrs.push(Attr {
                name,
                value: value.map_or(AttrValue::Bare, |v| AttrValue::Text(vec![Piece::Text(v)])),
            });
            continue;
        }
        let start = i;
        while i < bytes.len() && !bytes[i].is_whitespace() && !matches!(bytes[i], '=' | '>') && !(bytes[i] == '/' && bytes.get(i + 1) == Some(&'>')) {
            i += 1;
        }
        let name: String = bytes[start..i].iter().collect();
        if name.is_empty() {
            return None;
        }
        match quoted(&bytes, &mut i) {
            None => attrs.push(Attr { name, value: AttrValue::Bare }),
            Some(value) => {
                if let Some(bound) = name.strip_prefix("::") {
                    attrs.push(Attr { name: format!(":{bound}"), value: AttrValue::Text(vec![Piece::Text(value)]) });
                } else if let Some(bound) = name.strip_prefix(':') {
                    attrs.push(Attr { name: bound.to_owned(), value: AttrValue::Bound(value) });
                } else {
                    attrs.push(Attr { name, value: AttrValue::Text(pieces(&value)) });
                }
            }
        }
    }
}

fn quoted(chars: &[char], i: &mut usize) -> Option<String> {
    if chars.get(*i) != Some(&'=') {
        return None;
    }
    *i += 1;
    let quote = *chars.get(*i)?;
    if quote != '"' && quote != '\'' {
        let start = *i;
        while *i < chars.len() && !chars[*i].is_whitespace() && chars[*i] != '>' {
            *i += 1;
        }
        return Some(chars[start..*i].iter().collect());
    }
    *i += 1;
    let start = *i;
    while *i < chars.len() && chars[*i] != quote {
        *i += 1;
    }
    let value = chars[start..*i].iter().collect();
    *i += 1;
    Some(value)
}

pub fn pieces(value: &str) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut rest = value;
    while let Some(start) = rest.find("{{") {
        if start > 0 {
            out.push(Piece::Text(rest[..start].to_owned()));
        }
        let after = &rest[start + 2..];
        match after.find("}}") {
            Some(end) => {
                out.push(Piece::Echo(after[..end].trim().to_owned()));
                rest = &after[end + 2..];
            }
            None => {
                out.push(Piece::Text(rest[start..].to_owned()));
                rest = "";
            }
        }
    }
    if !rest.is_empty() {
        out.push(Piece::Text(rest.to_owned()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lexes_echoes_directives_and_components() {
        let tokens = lex("<p>{{ $a }}</p>@if($b && f(1)) x @endif {!! $c !!} @click=\"go\" a@b.c <x-button.primary class=\"p-{{ $n }}\" :disabled=\"$d\" wire:click=\"x\">Go</x-button.primary>");
        assert_eq!(tokens[1], Token::Echo("$a".into()));
        assert_eq!(tokens[3], Token::Directive("if".into(), Some("$b && f(1)".into())));
        assert_eq!(tokens[7], Token::Raw("$c".into()));
        assert_eq!(tokens[8], Token::Text(" @click=\"go\" a@b.c ".into()));
        let Token::Open(name, attrs) = &tokens[9] else { panic!("{:?}", tokens[9]) };
        assert_eq!(name, "button.primary");
        assert_eq!(attrs[0].value, AttrValue::Text(vec![Piece::Text("p-".into()), Piece::Echo("$n".into())]));
        assert_eq!(attrs[1], Attr { name: "disabled".into(), value: AttrValue::Bound("$d".into()) });
        assert_eq!(tokens[11], Token::Close("button.primary".into()));
    }

    #[test]
    fn keeps_escaped_echoes_and_php_blocks() {
        let tokens = lex("@{{ raw }} @php $x = 1; @endphp {{-- gone --}}@props(['a' => 'b'])");
        assert_eq!(tokens[0], Token::Literal("{{ raw }}".into()));
        assert_eq!(tokens[2], Token::Php(" $x = 1; ".into()));
        assert_eq!(tokens[4], Token::Directive("props".into(), Some("['a' => 'b']".into())));
    }
}
