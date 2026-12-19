use serde_json::{Value, json};

use crate::js;

pub(super) fn view(toolbar: bool, view: &mut Value) {
    view["toolbar_js"] = Value::String(if toolbar { String::new() } else { "[]".into() });
    view["label_js"] = Value::String(js::from(&view["label"].as_str().unwrap_or_default()));
    view["placeholder_js"] = Value::String(js::from(&view["placeholder"].as_str()));
    view["sr_required"] = json!(true);
    view["label_tag"] = json!("div");
}
