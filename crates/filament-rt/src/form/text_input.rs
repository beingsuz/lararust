use serde_json::{Value, json};

use super::Field;

fn attribute(value: f64) -> String {
    if value.fract() == 0.0 { format!("{}", value as i64) } else { value.to_string() }
}

pub(super) fn view(field: &Field, view: &mut Value) {
    let (input_type, inputmode, step) = match field.numeric {
        Some(numeric) if numeric.integer => ("number", Some("numeric"), Some("1")),
        Some(_) => ("number", Some("decimal"), Some("any")),
        None => ("text", None, None),
    };
    view["input_type"] = json!(if field.mask.is_some() { "text" } else { input_type });
    view["inputmode"] = json!(inputmode);
    view["step"] = json!(step);
    view["min"] = json!(field.min.map(attribute));
    view["max"] = json!(field.max.map(attribute));
}
