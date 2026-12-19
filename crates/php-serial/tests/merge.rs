use php_serial::merge_sessions;
use serde_json::{Map, Value, json};

fn map(value: Value) -> Map<String, Value> {
    value.as_object().cloned().unwrap_or_default()
}

fn aged_by_laravel(read: &Map<String, Value>) -> Map<String, Value> {
    let mut aged = read.clone();
    let old: Vec<String> = serde_json::from_value(read["_flash"]["old"].clone()).unwrap_or_default();
    for key in old {
        aged.shift_remove(&key);
    }
    aged.insert("_flash".into(), json!({ "old": read["_flash"]["new"], "new": [] }));
    aged
}

#[test]
fn concurrent_changes_from_both_sides_are_kept() {
    let read = map(json!({ "_token": "t", "locale": "en", "filament": { "a": 1 }, "_flash": { "old": [], "new": [] } }));
    let mine = map(json!({ "_token": "t", "locale": "nl", "filament": { "a": 1, "native": [1] }, "_flash": { "old": ["status"], "new": [] }, "status": "saved" }));
    let theirs = map(json!({ "_token": "t", "locale": "en", "currency": "EUR", "filament": { "a": 1, "mailbox": "m" }, "_flash": { "old": ["notice"], "new": [] }, "notice": "hi" }));
    assert_eq!(Value::Object(merge_sessions(&read, &mine, &theirs)), json!({
        "_token": "t", "locale": "nl", "filament": { "a": 1, "mailbox": "m", "native": [1] },
        "_flash": { "old": ["notice", "status"], "new": [] }, "notice": "hi", "currency": "EUR", "status": "saved",
    }));
}

#[test]
fn flash_aged_by_this_request_is_not_mistaken_for_a_change() {
    let read = map(json!({ "_token": "t", "_flash": { "old": ["gone"], "new": ["kept"] }, "gone": 1, "kept": 2 }));
    let mine = aged_by_laravel(&read);
    let theirs = map(json!({ "_token": "t", "_flash": { "old": ["kept"], "new": ["fresh"] }, "kept": 2, "fresh": 3 }));
    assert_eq!(merge_sessions(&read, &mine, &theirs), theirs);
}

#[test]
fn removals_on_either_side_win_over_untouched_keys() {
    let read = map(json!({ "a": 1, "b": 2, "_flash": { "old": [], "new": [] } }));
    let mine = map(json!({ "b": 2, "_flash": { "old": [], "new": [] } }));
    let theirs = map(json!({ "a": 1, "_flash": { "old": [], "new": [] } }));
    assert_eq!(Value::Object(merge_sessions(&read, &mine, &theirs)), json!({ "_flash": { "old": [], "new": [] } }));
}

#[test]
fn this_request_wins_a_conflict_on_the_same_key() {
    let read = map(json!({ "currency": "USD", "_flash": { "old": [], "new": [] } }));
    let mine = map(json!({ "currency": "EUR", "_flash": { "old": [], "new": [] } }));
    let theirs = map(json!({ "currency": "GBP", "_flash": { "old": [], "new": [] } }));
    assert_eq!(merge_sessions(&read, &mine, &theirs)["currency"], json!("EUR"));
}

#[test]
fn a_session_rotated_or_emptied_elsewhere_keeps_this_requests_new_keys_only() {
    let read = map(json!({ "_token": "a", "login_web_x": 1, "_flash": { "old": [], "new": [] } }));
    let mine = map(json!({ "_token": "a", "login_web_x": 1, "url": { "intended": "/x" }, "_flash": { "old": [], "new": [] } }));
    let theirs = map(json!({ "_token": "b", "_flash": { "old": [], "new": [] } }));
    assert_eq!(Value::Object(merge_sessions(&read, &mine, &theirs)), json!({ "_token": "b", "_flash": { "old": [], "new": [] }, "url": { "intended": "/x" } }));
}

#[test]
fn json_sessions_wrap_error_bags_like_laravel() {
    let stored: serde_json::Map<String, serde_json::Value> = serde_json::from_str(
        r#"{"_token":"t","errors":{"default":{"format":":message","messages":{"email":["bad email"]}},"empty":{"format":":message","messages":[]}}}"#,
    )
    .expect("json");
    let rust = php_serial::json_session_to_rust(stored.clone());
    assert_eq!(serde_json::to_string(&rust).expect("json"), r#"{"_token":"t","errors":{"default":{"email":["bad email"]},"empty":{}}}"#);
    let back = php_serial::json_session_from_rust(rust);
    assert_eq!(back["errors"]["default"], stored["errors"]["default"]);
    assert_eq!(back["errors"]["empty"]["format"], ":message");
}
