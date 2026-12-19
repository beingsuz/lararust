use super::number::{Number, php_number};
use super::{Field, Kind, Operation};

pub trait State {
    fn blank(&self) -> bool;

    fn text(&self) -> Option<String> {
        None
    }

    fn items(&self) -> Vec<String> {
        Vec::new()
    }
}

impl State for Option<String> {
    fn blank(&self) -> bool {
        self.as_deref().is_none_or(|v| v.trim().is_empty())
    }

    fn text(&self) -> Option<String> {
        self.clone()
    }
}

impl State for String {
    fn blank(&self) -> bool {
        self.trim().is_empty()
    }

    fn text(&self) -> Option<String> {
        Some(self.clone())
    }
}

impl State for Number {
    fn blank(&self) -> bool {
        self.is_blank()
    }

    fn text(&self) -> Option<String> {
        Number::text(self)
    }
}

impl State for bool {
    fn blank(&self) -> bool {
        false
    }
}

impl State for Vec<String> {
    fn blank(&self) -> bool {
        self.is_empty()
    }

    fn items(&self) -> Vec<String> {
        self.clone()
    }
}

impl State for crate::RichText {
    fn blank(&self) -> bool {
        self.is_blank()
    }
}

impl State for Option<crate::wire::Key> {
    fn blank(&self) -> bool {
        self.is_none()
    }
}

impl State for crate::wire::Files {
    fn blank(&self) -> bool {
        self.0.is_empty()
    }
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

fn number(value: f64) -> String {
    if value.fract() == 0.0 { format!("{}", value as i64) } else { value.to_string() }
}

fn valid_date(text: &str) -> bool {
    text.trim().parse::<laravel::time::civil::Date>().is_ok() || text.trim().parse::<laravel::time::civil::DateTime>().is_ok()
}

fn valid_email(text: &str) -> bool {
    let Some((local, domain)) = text.rsplit_once('@') else { return false };
    !local.is_empty() && !domain.is_empty() && !text.chars().any(char::is_whitespace) && domain.contains('.') && !domain.starts_with('.') && !domain.ends_with('.')
}

fn text_error(field: &Field, text: &str) -> Option<String> {
    let attribute = field.attribute();
    if let Some(max) = field.max_length
        && text.chars().count() > max as usize
    {
        return Some(too_long(field, max));
    }
    if field.numeric.is_some() || field.number_column {
        let Some(value) = php_number(text) else { return Some(format!("The {attribute} field must be a number.")) };
        if field.numeric.is_some_and(|n| n.integer) && value.fract() != 0.0 {
            return Some(format!("The {attribute} field must be an integer."));
        }
        if let Some(min) = field.min
            && value < min
        {
            return Some(format!("The {attribute} field must be at least {}.", number(min)));
        }
        if let Some(max) = field.max
            && value > max
        {
            return Some(format!("The {attribute} field must not be greater than {}.", number(max)));
        }
    }
    if let Kind::NativeSelect { options } = field.kind
        && !options.iter().any(|(value, _)| *value == text)
    {
        return Some(format!("The selected {attribute} is invalid."));
    }
    if matches!(field.kind, Kind::DatePicker { .. }) && !valid_date(text) {
        return Some(format!("The {attribute} field must be a valid date."));
    }
    None
}

pub fn check<S: State>(field: &Field, value: &S, operation: Operation, errors: &mut Vec<(String, String)>) {
    if !field.dehydrated(operation) {
        return;
    }
    let path = format!("data.{}", field.name);
    if value.blank() {
        if field.required {
            errors.push((path, required(field)));
        }
        return;
    }
    if let Some(message) = value.text().and_then(|text| text_error(field, &text)) {
        errors.push((path, message));
        return;
    }
    if let Kind::TagsInput { item_email: true, .. } = field.kind {
        for (index, item) in value.items().iter().enumerate() {
            let at = format!("{path}.{index}");
            if item.trim().is_empty() {
                errors.push((at.clone(), format!("The {at} field is required.")));
            } else if !valid_email(item) {
                errors.push((at.clone(), format!("The {at} field must be a valid email address.")));
            }
        }
    }
}

pub fn passes(field: &Field, operation: Operation, errors: &[(String, String)]) -> bool {
    field.dehydrated(operation) && !errors.iter().any(|(path, _)| *path == format!("data.{}", field.name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeric_fields_report_laravels_first_failing_rule() {
        let field = Field::new("value", "Value", Kind::TextInput).numeric().min(0.0).max(100.0).required();
        let mut errors = Vec::new();
        check(&field, &Number::Text("abc".into()), Operation::Create, &mut errors);
        check(&field, &Number::Text("-1".into()), Operation::Create, &mut errors);
        check(&field, &Number::Text("150".into()), Operation::Create, &mut errors);
        check(&field, &Number::Empty, Operation::Create, &mut errors);
        check(&field, &Number::Text("42.5".into()), Operation::Create, &mut errors);
        let messages: Vec<&str> = errors.iter().map(|(_, m)| m.as_str()).collect();
        assert_eq!(
            messages,
            ["The value field must be a number.", "The value field must be at least 0.", "The value field must not be greater than 100.", "The value field is required."]
        );
    }

    #[test]
    fn hidden_and_disabled_fields_are_not_validated() {
        let mut field = Field::new("title", "Title", Kind::TextInput).required();
        field.hidden = true;
        let mut errors = Vec::new();
        check(&field, &Option::<String>::None, Operation::Create, &mut errors);
        field.hidden = false;
        field.disabled = true;
        check(&field, &Option::<String>::None, Operation::Create, &mut errors);
        assert!(errors.is_empty());
    }
}
