#[derive(Debug, Clone, PartialEq)]
pub enum Token {
    Text(String),
    Literal(String),
    Echo(String, bool),
    Directive(String, Option<String>),
    Php,
    Component(String),
}

#[derive(Debug, Clone)]
pub struct Located {
    pub token: Token,
    pub line: usize,
}

const DIRECTIVES: &[&str] = &[
    "if", "elseif", "else", "endif", "unless", "endunless", "isset", "endisset", "empty", "endempty", "foreach",
    "endforeach", "forelse", "endforelse", "for", "endfor", "while", "endwhile", "switch", "case", "break", "default",
    "endswitch", "continue", "php", "endphp", "include", "includeif", "includewhen", "includeunless", "includefirst",
    "each", "extends", "section", "endsection", "yield", "show", "stop", "parent", "push", "endpush", "stack",
    "prepend", "endprepend", "once", "endonce", "verbatim", "endverbatim", "auth", "endauth", "guest", "endguest",
    "can", "endcan", "cannot", "endcannot", "env", "endenv", "production", "endproduction", "csrf", "method", "json",
    "js", "dd", "dump", "inject", "props", "aware", "class", "style", "checked", "selected", "disabled", "readonly",
    "required", "error", "enderror", "lang", "choice", "vite", "livewire", "livewirestyles", "livewirescripts",
    "session", "endsession", "use", "fragment", "endfragment", "component", "endcomponent", "slot", "endslot",
];

pub fn lex(source: &str) -> Vec<Located> {
    let mut out = Vec::new();
    let mut text = String::new();
    let mut pos = 0;
    let line_at = |pos: usize| source[..pos].matches('\n').count() + 1;
    let flush = |text: &mut String, out: &mut Vec<Located>, pos: usize| {
        if !text.is_empty() {
            let line = line_at(pos.saturating_sub(text.len()));
            out.push(Located { token: Token::Text(std::mem::take(text)), line });
        }
    };
    while pos < source.len() {
        let rest = &source[pos..];
        let line = line_at(pos);
        let take = |start: usize, end: &str| -> (String, usize) {
            match rest[start..].find(end) {
                Some(i) => (rest[start..start + i].to_owned(), start + i + end.len()),
                None => (rest[start..].to_owned(), rest.len()),
            }
        };
        if rest.starts_with("{{--") {
            let (_, used) = take(4, "--}}");
            pos += used;
        } else if rest.starts_with("@{{") {
            let (body, used) = take(3, "}}");
            flush(&mut text, &mut out, pos);
            out.push(Located { token: Token::Literal(format!("{{{{{body}}}}}")), line });
            pos += used;
        } else if rest.starts_with("@@") {
            text.push('@');
            pos += 2;
        } else if rest.starts_with("{!!") {
            let (body, used) = take(3, "!!}");
            flush(&mut text, &mut out, pos);
            out.push(Located { token: Token::Echo(body.trim().to_owned(), true), line });
            pos += used;
        } else if rest.starts_with("{{") {
            let (body, used) = take(2, "}}");
            flush(&mut text, &mut out, pos);
            out.push(Located { token: Token::Echo(body.trim().to_owned(), false), line });
            pos += used;
        } else if (rest.starts_with("<x-") || rest.starts_with("<x:") || rest.starts_with("<livewire:")) && rest.len() > 3 {
            let name: String = rest[1..].chars().take_while(|c| !c.is_whitespace() && *c != '>' && *c != '/').collect();
            flush(&mut text, &mut out, pos);
            out.push(Located { token: Token::Component(name), line });
            text.push('<');
            pos += 1;
        } else if rest.starts_with('@') && boundary(source, pos) {
            let name: String = rest[1..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
            let lower = name.to_ascii_lowercase();
            if name.is_empty() || !DIRECTIVES.contains(&lower.as_str()) {
                text.push('@');
                pos += 1;
                continue;
            }
            let mut end = pos + 1 + name.len();
            let spaces = source[end..].chars().take_while(|c| *c == ' ' || *c == '\t').count();
            let mut args = None;
            if source[end + spaces..].starts_with('(')
                && let Some(close) = balanced(&source[end + spaces..])
            {
                args = Some(source[end + spaces + 1..end + spaces + close].to_owned());
                end += spaces + close + 1;
            }
            flush(&mut text, &mut out, pos);
            if lower == "php" && args.is_none() {
                out.push(Located { token: Token::Php, line });
                pos = source[end..].find("@endphp").map_or(source.len(), |i| end + i + "@endphp".len());
                continue;
            }
            out.push(Located { token: Token::Directive(lower, args), line });
            pos = end;
        } else {
            let c = rest.chars().next().unwrap_or_default();
            text.push(c);
            pos += c.len_utf8();
        }
    }
    flush(&mut text, &mut out, pos);
    out
}

fn boundary(source: &str, pos: usize) -> bool {
    !source[..pos].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_')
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
