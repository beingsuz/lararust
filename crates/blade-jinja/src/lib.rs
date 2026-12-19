mod lex;
mod parse;
mod translate;

use std::collections::BTreeMap;
use std::fmt;

pub use translate::strftime;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Str,
    Int,
    Float,
    Bool,
    Time,
    Html,
    Template,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Leaf(Kind),
    Object(Shape),
    List(Box<Node>),
    Optional(Box<Node>),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shape {
    pub fields: BTreeMap<String, Node>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl Shape {
    pub fn parse(spec: &str) -> Result<Shape, String> {
        let mut chars = spec.chars().peekable();
        let shape = parse_fields(&mut chars)?;
        match chars.next() {
            None => Ok(shape),
            Some(c) => Err(format!("unexpected `{c}` in shape")),
        }
    }

    pub fn templates(&self) -> Vec<Vec<String>> {
        let mut out = Vec::new();
        collect_templates(self, &mut Vec::new(), &mut out);
        out
    }

    pub fn describe(&self) -> String {
        self.fields.keys().cloned().collect::<Vec<_>>().join(", ")
    }
}

fn collect_templates(shape: &Shape, path: &mut Vec<String>, out: &mut Vec<Vec<String>>) {
    for (name, node) in &shape.fields {
        path.push(name.clone());
        let mut node = node;
        while let Node::Optional(inner) = node {
            node = inner;
        }
        match node {
            Node::Leaf(Kind::Template) => out.push(path.clone()),
            Node::Object(inner) => collect_templates(inner, path, out),
            _ => {}
        }
        path.pop();
    }
}

type Chars<'a> = std::iter::Peekable<std::str::Chars<'a>>;

fn parse_fields(chars: &mut Chars<'_>) -> Result<Shape, String> {
    let mut shape = Shape::default();
    loop {
        let name: String = std::iter::from_fn(|| chars.next_if(|c| c.is_ascii_alphanumeric() || *c == '_')).collect();
        if name.is_empty() {
            return Ok(shape);
        }
        let mut node = parse_node(chars)?;
        if chars.next_if_eq(&'?').is_some() {
            node = Node::Optional(Box::new(node));
        }
        shape.fields.insert(name, node);
        if chars.next_if_eq(&';').is_none() {
            return Ok(shape);
        }
    }
}

fn parse_node(chars: &mut Chars<'_>) -> Result<Node, String> {
    match chars.peek() {
        Some('{') => {
            chars.next();
            let inner = parse_fields(chars)?;
            expect(chars, '}')?;
            Ok(Node::Object(inner))
        }
        Some('[') => {
            chars.next();
            let inner = if chars.peek() == Some(&':') { parse_node(chars)? } else { Node::Object(parse_fields(chars)?) };
            expect(chars, ']')?;
            Ok(Node::List(Box::new(inner)))
        }
        Some(':') => {
            chars.next();
            let kind: String = std::iter::from_fn(|| chars.next_if(|c| c.is_ascii_alphabetic())).collect();
            Ok(Node::Leaf(match kind.as_str() {
                "str" => Kind::Str,
                "int" => Kind::Int,
                "float" => Kind::Float,
                "bool" => Kind::Bool,
                "time" => Kind::Time,
                "html" => Kind::Html,
                "tpl" => Kind::Template,
                other => return Err(format!("unknown kind `{other}`")),
            }))
        }
        _ => Ok(Node::Leaf(Kind::Str)),
    }
}

fn expect(chars: &mut Chars<'_>, c: char) -> Result<(), String> {
    match chars.next() {
        Some(found) if found == c => Ok(()),
        other => Err(format!("expected `{c}`, found {other:?}")),
    }
}

pub fn convert(source: &str, shape: &Shape) -> Result<String, Vec<Problem>> {
    let tokens = lex::lex(source);
    translate::Translator::new(shape).template(&tokens)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape() -> Shape {
        Shape::parse("invoice{id:int;formatted_total};items[description;quantity:int;price];has_subscription:bool;url;settings{logo?};service{product{name;email_template:tpl?}}").unwrap()
    }

    #[test]
    fn converts_a_notification_body() {
        let jinja = convert(
            "Total: **{{ $invoice->formattedTotal }}**\n@foreach ($items as $item)\n| {{ $item->description }} |\n@endforeach\n@if($has_subscription)\nyes\n@endif\n<a href=\"{{ route('invoices.show', $invoice) }}\">{{ __('Go') }}</a>",
            &shape(),
        )
        .unwrap();
        assert_eq!(
            jinja,
            "Total: **{{ invoice.formatted_total }}**\n{% for item in items %}| {{ item.description }} |\n{% endfor %}{% if has_subscription %}yes\n{% endif %}<a href=\"{{ named_route(\"invoices.show\", invoice.id) }}\">{{ trans(\"Go\") }}</a>"
        );
    }

    #[test]
    fn rejects_data_outside_the_context() {
        let problems = convert("{{ $user->password }} @php echo 1; @endphp {{ shell_exec('id') }}", &shape()).unwrap_err();
        let messages: Vec<String> = problems.iter().map(|p| p.message.clone()).collect();
        assert!(messages.iter().any(|m| m.contains("$user")), "{messages:?}");
        assert!(messages.iter().any(|m| m.contains("@php")), "{messages:?}");
        assert!(messages.iter().any(|m| m.contains("shell_exec")), "{messages:?}");
    }

    #[test]
    fn reads_stored_templates_and_settings() {
        let jinja = convert(
            "{!! Str::markdown(Illuminate\\View\\Compilers\\BladeCompiler::render($service->product->email_template, get_defined_vars()['__data'])) !!}{{ config('settings.logo') }}",
            &shape(),
        )
        .unwrap();
        assert_eq!(jinja, "{{ service.product.email_template|markdown }}{{ settings.logo }}");
        assert_eq!(shape().templates(), vec![vec!["service".to_owned(), "product".to_owned(), "email_template".to_owned()]]);
    }
}
