use serde_json::{Value, json};

pub(super) fn view(state: &Value, view: &mut Value) {
    view["checked"] = json!(state.as_bool().unwrap_or(false));
    view["sr_required"] = json!(true);
}
