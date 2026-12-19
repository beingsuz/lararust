use serde_json::{Map, Value as Json};

use crate::json::{Bridge, Dates};
use crate::value::{Key, Value};

const ERRORS: &str = "errors";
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
