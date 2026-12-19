use serde_json::{Map, Value as Json};

use crate::json::{Bridge, Dates};
use crate::value::{Key, Value};

const ERRORS: &str = "errors";
const FLASH: &str = "_flash";
const VIEW_ERROR_BAG: &[u8] = b"Illuminate\\Support\\ViewErrorBag";
const MESSAGE_BAG: &[u8] = b"Illuminate\\Support\\MessageBag";
const BAGS: &[u8] = b"\0*\0bags";
const MESSAGES: &[u8] = b"\0*\0messages";
const FORMAT: &[u8] = b"\0*\0format";
const DEFAULT_FORMAT: &[u8] = b":message";

pub fn session_to_json(attributes: &Value, bridge: &Bridge, dates: &mut Dates) -> Option<Map<String, Json>> {
    let Value::Array(entries) = attributes else { return None };
    let mut map = Map::new();
    for (key, value) in entries {
        let name = key.to_text()?;
        let json = match (name.as_str(), errors_to_json(value)) {
            (ERRORS, Some(bags)) => bags,
            _ => bridge.to_json(value, &name, dates),
        };
        map.insert(name, json);
    }
    Some(map)
}

pub fn session_from_json(attributes: &Map<String, Json>, bridge: &Bridge, dates: &Dates) -> Value {
    Value::Array(
        attributes
            .iter()
            .map(|(name, json)| {
                let value = match (name.as_str(), errors_from_json(json)) {
                    (ERRORS, Some(bag)) => bag,
                    _ => bridge.from_json(json, name, dates),
                };
                (Key::from_text(name), value)
            })
            .collect(),
    )
}

fn errors_to_json(value: &Value) -> Option<Json> {
    let Value::Object { class, props } = value else { return None };
    if class != VIEW_ERROR_BAG || props.len() != 1 {
        return None;
    }
    let Value::Array(bags) = value.prop(BAGS)? else { return None };
    let mut out = Map::new();
    for (name, bag) in bags {
        let Value::Object { class, props } = bag else { return None };
        if class != MESSAGE_BAG || props.len() != 2 || bag.prop(FORMAT)?.as_bytes()? != DEFAULT_FORMAT {
            return None;
        }
        let Value::Array(fields) = bag.prop(MESSAGES)? else { return None };
        let mut messages = Map::new();
        for (field, list) in fields {
            let Value::Array(items) = list else { return None };
            let texts = items
                .iter()
                .enumerate()
                .map(|(i, (key, item))| match (key, item) {
                    (Key::Int(n), Value::Str(text)) if *n == i as i64 => String::from_utf8(text.clone()).ok().map(Json::String),
                    _ => None,
                })
                .collect::<Option<Vec<Json>>>()?;
            messages.insert(field.to_text()?, Json::Array(texts));
        }
        out.insert(name.to_text()?, Json::Object(messages));
    }
    Some(Json::Object(out))
}

fn errors_from_json(json: &Json) -> Option<Value> {
    let Json::Object(bags) = json else { return None };
    let mut entries = Vec::with_capacity(bags.len());
    for (name, bag) in bags {
        let Json::Object(fields) = bag else { return None };
        let mut messages = Vec::with_capacity(fields.len());
        for (field, list) in fields {
            let Json::Array(items) = list else { return None };
            let texts = items
                .iter()
                .enumerate()
                .map(|(i, item)| item.as_str().map(|text| (Key::Int(i as i64), Value::str(text))))
                .collect::<Option<Vec<_>>>()?;
            messages.push((Key::from_text(field), Value::Array(texts)));
        }
        let bag = Value::Object {
            class: MESSAGE_BAG.to_vec(),
            props: vec![(Key::Str(MESSAGES.to_vec()), Value::Array(messages)), (Key::Str(FORMAT.to_vec()), Value::Str(DEFAULT_FORMAT.to_vec()))],
        };
        entries.push((Key::from_text(name), bag));
    }
    Some(Value::Object { class: VIEW_ERROR_BAG.to_vec(), props: vec![(Key::Str(BAGS.to_vec()), Value::Array(entries))] })
}

pub fn json_session_to_rust(mut attributes: Map<String, Json>) -> Map<String, Json> {
    if let Some(Json::Object(bags)) = attributes.get_mut(ERRORS) {
        for bag in bags.values_mut() {
            let plain = bag.get("format").and_then(Json::as_str).is_some_and(|format| format.as_bytes() == DEFAULT_FORMAT);
            if let Some(messages) = bag.get_mut("messages").filter(|_| plain).map(Json::take) {
                *bag = match messages {
                    Json::Array(list) if list.is_empty() => Json::Object(Map::new()),
                    other => other,
                };
            }
        }
    }
    attributes
}

pub fn json_session_from_rust(mut attributes: Map<String, Json>) -> Map<String, Json> {
    if let Some(Json::Object(bags)) = attributes.get_mut(ERRORS) {
        for bag in bags.values_mut() {
            let mut wrapped = Map::new();
            wrapped.insert("format".into(), Json::String(":message".into()));
            wrapped.insert("messages".into(), bag.take());
            *bag = Json::Object(wrapped);
        }
    }
    attributes
}

pub fn merge_sessions(read: &Map<String, Json>, mine: &Map<String, Json>, theirs: &Map<String, Json>) -> Map<String, Json> {
    merge_maps(&aged(read), mine, theirs)
}

fn aged(attributes: &Map<String, Json>) -> Map<String, Json> {
    let mut aged = attributes.clone();
    let list = |name: &str| -> Vec<Json> { attributes.get(FLASH).and_then(|flash| flash.get(name)).and_then(Json::as_array).cloned().unwrap_or_default() };
    for key in list("old").iter().filter_map(Json::as_str) {
        forget(&mut aged, key);
    }
    let mut flash = Map::new();
    flash.insert("old".into(), Json::Array(list("new")));
    flash.insert("new".into(), Json::Array(Vec::new()));
    aged.insert(FLASH.into(), Json::Object(flash));
    aged
}

fn forget(attributes: &mut Map<String, Json>, key: &str) {
    let mut segments: Vec<&str> = key.split('.').collect();
    let Some(last) = segments.pop() else { return };
    let mut slot = attributes;
    for segment in segments {
        match slot.get_mut(segment) {
            Some(Json::Object(inner)) => slot = inner,
            _ => return,
        }
    }
    slot.shift_remove(last);
}

fn merge_maps(base: &Map<String, Json>, mine: &Map<String, Json>, theirs: &Map<String, Json>) -> Map<String, Json> {
    let mut out = Map::new();
    for key in theirs.keys().chain(mine.keys().filter(|key| !theirs.contains_key(*key))) {
        let merged = if key == FLASH {
            merge_flash(base.get(key), mine.get(key), theirs.get(key))
        } else {
            merge(base.get(key), mine.get(key), theirs.get(key))
        };
        if let Some(value) = merged {
            out.insert(key.clone(), value);
        }
    }
    out
}

fn merge(base: Option<&Json>, mine: Option<&Json>, theirs: Option<&Json>) -> Option<Json> {
    if mine == base {
        return theirs.cloned();
    }
    if theirs == base || theirs == mine {
        return mine.cloned();
    }
    match (base, mine, theirs) {
        (Some(Json::Object(base)), Some(Json::Object(mine)), Some(Json::Object(theirs))) => Some(Json::Object(merge_maps(base, mine, theirs))),
        _ => mine.cloned(),
    }
}

fn merge_flash(base: Option<&Json>, mine: Option<&Json>, theirs: Option<&Json>) -> Option<Json> {
    let list = |value: Option<&Json>, name: &str| -> Vec<Json> { value.and_then(|flash| flash.get(name)).and_then(Json::as_array).cloned().unwrap_or_default() };
    let mut flash = Map::new();
    for name in ["old", "new"] {
        let (base, mine, theirs) = (list(base, name), list(mine, name), list(theirs, name));
        let mut merged: Vec<Json> = theirs.into_iter().filter(|key| !base.contains(key) || mine.contains(key)).collect();
        for key in mine.into_iter().filter(|key| !base.contains(key)) {
            if !merged.contains(&key) {
                merged.push(key);
            }
        }
        flash.insert(name.into(), Json::Array(merged));
    }
    Some(Json::Object(flash))
}
