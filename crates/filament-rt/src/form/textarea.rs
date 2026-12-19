use serde_json::{Value, json};

pub(super) fn view(rows: Option<u32>, view: &mut Value) {
    view["rows"] = json!(rows);
}
