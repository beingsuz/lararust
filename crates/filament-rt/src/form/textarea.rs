use serde_json::{Value, json};

pub(super) fn view(rows: Option<u32>, view: &mut Value) {
    let height = f64::from(rows.unwrap_or(2)) * 1.5 + 0.75;
    view["rows"] = json!(rows);
    view["height"] = json!(if height.fract() == 0.0 { format!("{}", height as i64) } else { height.to_string() });
}
