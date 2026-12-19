mod date_picker;
mod markdown_editor;
mod number;
mod rules;
mod section;
mod select;
mod tags_input;
mod text_input;
mod textarea;
mod toggle;

use std::borrow::Cow;

use serde::Serialize;
use serde_json::{Value, json};

pub use date_picker::{date_state, date_value};
pub use number::{Number, php_number};
pub use rules::{State, check, passes};
pub use section::{Columns, Section};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Live {
    Off,
    Live,
    OnBlur,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    Create,
    Edit,
}

#[derive(Debug, Clone)]
pub enum Kind {
    TextInput,
    Textarea { rows: Option<u32> },
    RichEditor,
    MarkdownEditor { toolbar: bool },
    Toggle,
    DatePicker { time: bool },
    TagsInput { separator: Option<&'static str>, item_email: bool },
    Select { searchable: bool, multiple: bool },
    NativeSelect { options: &'static [(&'static str, &'static str)] },
    FileUpload { accepted: &'static [&'static str] },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Numeric {
    pub integer: bool,
}

#[derive(Debug, Clone)]
pub struct Field {
    pub name: &'static str,
    pub label: &'static str,
    pub kind: Kind,
    pub required: bool,
    pub max_length: Option<u32>,
    pub live: Live,
    pub span_full: bool,
    pub placeholder: Option<&'static str>,
    pub helper: Option<&'static str>,
    pub hint: Option<&'static str>,
    pub disabled_on: Option<Operation>,
    pub hidden_on: Option<Operation>,
    pub mask: Option<&'static str>,
    pub suffix: Option<Cow<'static, str>>,
    pub numeric: Option<Numeric>,
    pub number_column: bool,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub hidden: bool,
    pub disabled: bool,
}

impl Field {
    pub fn new(name: &'static str, label: &'static str, kind: Kind) -> Self {
        Field {
            name,
            label,
            kind,
            required: false,
            max_length: None,
            live: Live::Off,
            span_full: false,
            placeholder: None,
            helper: None,
            hint: None,
            disabled_on: None,
            hidden_on: None,
            mask: None,
            suffix: None,
            numeric: None,
            number_column: false,
            min: None,
            max: None,
            hidden: false,
            disabled: false,
        }
    }

    pub fn placeholder(mut self, placeholder: &'static str) -> Self {
        self.placeholder = Some(placeholder);
        self
    }

    pub fn helper(mut self, helper: &'static str) -> Self {
        self.helper = Some(helper);
        self
    }

    pub fn hint(mut self, hint: &'static str) -> Self {
        self.hint = Some(hint);
        self
    }

    pub fn mask(mut self, mask: &'static str) -> Self {
        self.mask = Some(mask);
        self
    }

    pub fn suffix(mut self, suffix: &'static str) -> Self {
        self.suffix = Some(Cow::Borrowed(suffix));
        self
    }

    pub fn numeric(mut self) -> Self {
        self.numeric = Some(Numeric { integer: false });
        self
    }

    pub fn integer(mut self) -> Self {
        self.numeric = Some(Numeric { integer: true });
        self
    }

    pub fn number_column(mut self) -> Self {
        self.number_column = true;
        self
    }

    pub fn min(mut self, min: f64) -> Self {
        self.min = Some(min);
        self
    }

    pub fn max(mut self, max: f64) -> Self {
        self.max = Some(max);
        self
    }

    pub fn disabled_on(mut self, operation: Operation) -> Self {
        self.disabled_on = Some(operation);
        self
    }

    pub fn hidden_on(mut self, operation: Operation) -> Self {
        self.hidden_on = Some(operation);
        self
    }

    pub fn is_disabled(&self, operation: Operation) -> bool {
        self.disabled || self.disabled_on == Some(operation)
    }

    pub fn is_hidden(&self, operation: Operation) -> bool {
        self.hidden || self.hidden_on == Some(operation)
    }

    pub fn dehydrated(&self, operation: Operation) -> bool {
        !self.is_hidden(operation) && !self.is_disabled(operation)
    }

    pub fn required(mut self) -> Self {
        self.required = true;
        self
    }

    pub fn max_length(mut self, length: u32) -> Self {
        self.max_length = Some(length);
        self
    }

    pub fn live(mut self, live: Live) -> Self {
        self.live = live;
        self
    }

    pub fn span_full(mut self) -> Self {
        self.span_full = true;
        self
    }

    pub fn attribute(&self) -> String {
        let mut chars = self.label.chars();
        chars.next().map(|c| c.to_lowercase().chain(chars).collect()).unwrap_or_default()
    }

    fn kind_name(&self) -> &'static str {
        match self.kind {
            Kind::TextInput => "text_input",
            Kind::Textarea { .. } => "textarea",
            Kind::RichEditor => "rich_editor",
            Kind::MarkdownEditor { .. } => "markdown_editor",
            Kind::Toggle => "toggle",
            Kind::DatePicker { .. } => "date_picker",
            Kind::TagsInput { .. } => "tags_input",
            Kind::Select { .. } => "select",
            Kind::NativeSelect { .. } => "native_select",
            Kind::FileUpload { .. } => "file_upload",
        }
    }

    pub fn view(&self, state: &Value, selected: &[SelectOption], operation: Operation, error: Option<&str>) -> Value {
        let disabled = self.is_disabled(operation);
        let mut described = Vec::new();
        if self.helper.is_some() {
            described.push(format!("form.{}-helper-text", self.name));
        }
        if error.is_some() {
            described.push(format!("form.{}-error", self.name));
        }
        let key = format!("form.{}", self.name);
        let model = match self.live {
            Live::Off => "",
            Live::Live => ".live",
            Live::OnBlur => ".live.blur",
        };
        let mut view = json!({
            "name": self.name,
            "key": key,
            "path": format!("data.{}", self.name),
            "label": self.label,
            "kind": self.kind_name(),
            "required": self.required && !disabled,
            "disabled": disabled,
            "placeholder": self.placeholder,
            "helper": self.helper,
            "hint": self.hint,
            "mask": self.mask,
            "suffix": self.suffix,
            "error": error,
            "described": described.join(" "),
            "max_length": self.max_length,
            "model": model,
            "live": self.live != Live::Off,
            "span_full": self.span_full,
            "label_tag": "label",
            "sr_required": false,
            "hash": format!("{:x}", md5::compute(&key)),
            "select_hash": format!("{:x}", md5::compute(format!("a:2:{{i:0;b:{};i:1;b:0;}}", u8::from(disabled)))),
        });
        match &self.kind {
            Kind::TextInput => text_input::view(self, &mut view),
            Kind::Textarea { rows } => textarea::view(*rows, &mut view),
            Kind::MarkdownEditor { toolbar } => markdown_editor::view(*toolbar, &mut view),
            Kind::Toggle => toggle::view(state, &mut view),
            Kind::DatePicker { time } => date_picker::view(*time, &mut view),
            Kind::TagsInput { separator, .. } => tags_input::view(*separator, &mut view),
            Kind::Select { searchable, multiple } => select::view(state, selected, *searchable, *multiple, &mut view),
            Kind::NativeSelect { options } => select::native(state, options, self.placeholder, &mut view),
            Kind::FileUpload { accepted } => {
                view["accepted_js"] = Value::String(crate::js::from(accepted));
            }
            Kind::RichEditor => {}
        }
        view
    }
}

#[derive(Debug, Clone)]
pub enum Node {
    Field(Field),
    Section(Section),
}

impl From<Field> for Node {
    fn from(field: Field) -> Self {
        Node::Field(field)
    }
}

impl From<Section> for Node {
    fn from(section: Section) -> Self {
        Node::Section(section)
    }
}

#[derive(Debug, Clone)]
pub struct Form {
    pub columns: u8,
    pub nodes: Vec<Node>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SelectOption {
    pub label: String,
    pub value: String,
    #[serde(rename = "isDisabled")]
    pub is_disabled: bool,
}

fn collect<'a>(nodes: &'a [Node], out: &mut Vec<&'a Field>) {
    for node in nodes {
        match node {
            Node::Field(field) => out.push(field),
            Node::Section(section) => collect(&section.children, out),
        }
    }
}

impl Form {
    pub fn fields(&self) -> Vec<&Field> {
        let mut out = Vec::new();
        collect(&self.nodes, &mut out);
        out
    }

    pub fn field(&self, name: &str) -> Option<&Field> {
        self.fields().into_iter().find(|f| f.name == name)
    }

    pub fn reject_taken(&self, name: &str, errors: &mut Vec<(String, String)>) {
        if let Some(field) = self.field(name) {
            errors.push((format!("data.{}", field.name), rules::taken(field)));
        }
    }
}
