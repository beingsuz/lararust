mod number;

use serde::Serialize;
use serde_json::{Value, json};

use crate::js;

pub use number::{Number, php_number};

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
    RichEditor,
    Select { searchable: bool },
    NativeSelect { options: &'static [(&'static str, &'static str)] },
    FileUpload { accepted: &'static [&'static str] },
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
    pub disabled_on: Option<Operation>,
    pub mask: Option<&'static str>,
    pub suffix: Option<&'static str>,
}

impl Field {
    pub fn new(name: &'static str, label: &'static str, kind: Kind) -> Self {
        Field { name, label, kind, required: false, max_length: None, live: Live::Off, span_full: false, placeholder: None, helper: None, disabled_on: None, mask: None, suffix: None }
    }

    pub fn placeholder(mut self, placeholder: &'static str) -> Self {
        self.placeholder = Some(placeholder);
        self
    }

    pub fn helper(mut self, helper: &'static str) -> Self {
        self.helper = Some(helper);
        self
    }

    pub fn mask(mut self, mask: &'static str) -> Self {
        self.mask = Some(mask);
        self
    }

    pub fn suffix(mut self, suffix: &'static str) -> Self {
        self.suffix = Some(suffix);
        self
    }

    pub fn disabled_on(mut self, operation: Operation) -> Self {
        self.disabled_on = Some(operation);
        self
    }

    pub fn disabled(&self, operation: Operation) -> bool {
        self.disabled_on == Some(operation)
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
            Kind::RichEditor => "rich_editor",
            Kind::Select { .. } => "select",
            Kind::NativeSelect { .. } => "native_select",
            Kind::FileUpload { .. } => "file_upload",
        }
    }

    pub fn view(&self, state: &Value, label: Option<&str>, operation: Operation, error: Option<&str>) -> Value {
        let disabled = self.disabled(operation);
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
            "mask": self.mask,
            "suffix": self.suffix,
            "error": error,
            "described": described.join(" "),
            "max_length": self.max_length,
            "model": model,
            "span_full": self.span_full,
            "hash": format!("{:x}", md5::compute(&key)),
        });
        match &self.kind {
            Kind::Select { searchable } => {
                let initial = match state {
                    Value::Null => Value::Null,
                    Value::String(s) if s.is_empty() => Value::Null,
                    Value::Number(n) => Value::String(n.to_string()),
                    other => other.clone(),
                };
                view["initial_state_js"] = Value::String(js::from(&initial));
                view["initial_label_js"] = Value::String(js::from(&label));
                view["searchable_js"] = Value::String(js::from(searchable));
            }
            Kind::NativeSelect { options } => {
                let selected = match state {
                    Value::String(s) => s.clone(),
                    Value::Number(n) => n.to_string(),
                    _ => String::new(),
                };
                view["options"] = Value::Array(options.iter().map(|(value, label)| json!({"value": value, "label": label, "selected": *value == selected})).collect());
                view["placeholder"] = json!(self.placeholder.unwrap_or("Select an option"));
            }
            Kind::FileUpload { accepted } => {
                view["accepted_js"] = Value::String(js::from(accepted));
            }
            _ => {}
        }
        view
    }
}

#[derive(Debug, Clone)]
pub struct Form {
    pub columns: u8,
    pub fields: Vec<Field>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SelectOption {
    pub label: String,
    pub value: String,
    #[serde(rename = "isDisabled")]
    pub is_disabled: bool,
}

pub fn required(field: &Field) -> String {
    format!("The {} field is required.", field.attribute())
}

pub fn too_long(field: &Field, max: u32) -> String {
    format!("The {} field must not be greater than {max} characters.", field.attribute())
}

pub fn taken(field: &Field) -> String {
    format!("The {} has already been taken.", field.attribute())
}

pub fn blank(value: &Option<String>) -> bool {
    value.as_deref().is_none_or(|v| v.trim().is_empty())
}

pub fn longer(value: &Option<String>, max: u32) -> bool {
    value.as_deref().is_some_and(|v| v.chars().count() > max as usize)
}

impl Form {
    pub fn field(&self, name: &str) -> Option<&Field> {
        self.fields.iter().find(|f| f.name == name)
    }

    pub fn check(&self, name: &str, value: &Option<String>, operation: Operation, errors: &mut Vec<(String, String)>) {
        let Some(field) = self.field(name).filter(|f| !f.disabled(operation)) else { return };
        let path = field_path(field.name);
        if field.required && blank(value) {
            errors.push((path, required(field)));
        } else if let Some(max) = field.max_length
            && longer(value, max)
        {
            errors.push((path, too_long(field, max)));
        }
    }

    pub fn checks(&self, name: &str, operation: Operation, errors: &[(String, String)]) -> bool {
        self.field(name).is_some_and(|f| !f.disabled(operation)) && !errors.iter().any(|(path, _)| *path == field_path(name))
    }

    pub fn reject_taken(&self, name: &str, errors: &mut Vec<(String, String)>) {
        if let Some(field) = self.field(name) {
            errors.push((field_path(field.name), taken(field)));
        }
    }

    pub fn check_rich(&self, name: &str, value: &crate::RichText, errors: &mut Vec<(String, String)>) {
        let Some(field) = self.field(name) else { return };
        if field.required && value.is_blank() {
            errors.push((field_path(field.name), required(field)));
        }
    }
}

fn field_path(name: &str) -> String {
    format!("data.{name}")
}
