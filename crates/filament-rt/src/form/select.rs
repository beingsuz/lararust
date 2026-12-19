use serde_json::{Value, json};

use super::SelectOption;
use crate::js;

fn key_text(value: &Value) -> Option<String> {
    match value {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

pub(super) fn view(state: &Value, selected: &[SelectOption], searchable: bool, multiple: bool, view: &mut Value) {
    if multiple {
        let keys: Vec<String> = state.as_array().map(|items| items.iter().filter_map(key_text).collect()).unwrap_or_default();
        let labels: Vec<&SelectOption> = keys.iter().filter_map(|key| selected.iter().find(|o| o.value == *key)).collect();
        view["initial_state_js"] = Value::String(js::from(&keys));
        view["initial_label_js"] = Value::String("null".into());
        view["initial_labels_js"] = Value::String(js::from(&labels));
    } else {
        let initial = key_text(state);
        let label = initial.as_ref().and_then(|key| selected.iter().find(|o| o.value == *key)).map(|o| o.label.clone());
        view["initial_state_js"] = Value::String(js::from(&initial));
        view["initial_label_js"] = Value::String(js::from(&label));
        view["initial_labels_js"] = Value::String("[]".into());
    }
    view["multiple"] = json!(multiple);
    view["searchable_js"] = Value::String(js::from(&(searchable || multiple)));
    view["sr_required"] = json!(true);
    let placeholder = view["placeholder"].as_str().unwrap_or("Select an option").to_owned();
    view["placeholder_js"] = Value::String(js::from(&placeholder));
}

pub(super) fn native(state: &Value, options: &[(&str, &str)], placeholder: Option<&str>, view: &mut Value) {
    let selected = key_text(state).unwrap_or_default();
    view["options"] = Value::Array(options.iter().map(|(value, label)| json!({"value": value, "label": label, "selected": *value == selected})).collect());
    view["placeholder"] = json!(placeholder.unwrap_or("Select an option"));
}
