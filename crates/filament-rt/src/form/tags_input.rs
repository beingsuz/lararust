use serde_json::{Value, json};

pub(super) fn view(separator: Option<&'static str>, view: &mut Value) {
    if view["placeholder"].is_null() && view["disabled"] != json!(true) {
        view["placeholder"] = json!("New tag");
    }
    view["separator_js"] = json!(crate::js::from(&separator));
    view["sr_required"] = json!(true);
}
