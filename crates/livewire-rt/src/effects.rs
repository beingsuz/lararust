use indexmap::IndexMap;
use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, Serialize)]
pub struct Dispatch {
    name: String,
    params: Value,
    #[serde(rename = "self", skip_serializing_if = "Option::is_none")]
    to_self: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    component: Option<String>,
}

impl Dispatch {
    pub(crate) fn new(name: String, params: impl Serialize) -> Self {
        let params = match serde_json::to_value(params).unwrap_or(Value::Null) {
            Value::Null => Value::Array(Vec::new()),
            Value::Array(items) => Value::Array(items),
            Value::Object(map) => Value::Object(map),
            other => Value::Array(vec![other]),
        };
        Self { name, params, to_self: None, component: None }
    }

    pub fn to_self(&mut self) -> &mut Self {
        self.to_self = Some(true);
        self
    }

    pub fn to(&mut self, component: impl Into<String>) -> &mut Self {
        self.component = Some(component.into());
        self
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Js {
    expression: String,
    params: Value,
}

impl Js {
    pub(crate) fn new(expression: String, params: impl Serialize) -> Self {
        let params = match serde_json::to_value(params).unwrap_or(Value::Null) {
            Value::Null => Value::Array(Vec::new()),
            other => other,
        };
        Self { expression, params }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct UrlEffect {
    #[serde(rename = "as")]
    pub alias: Option<String>,
    #[serde(rename = "use")]
    pub mode: &'static str,
    #[serde(rename = "alwaysShow")]
    pub always_show: bool,
    pub except: Value,
}

#[derive(Debug, Default, Clone, Serialize)]
pub struct Effects {
    pub partials: Vec<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub html: Option<String>,
    #[serde(skip_serializing_if = "IndexMap::is_empty")]
    pub url: IndexMap<String, UrlEffect>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub xjs: Vec<Js>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub returns: Option<Vec<Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub redirect: Option<String>,
    #[serde(rename = "redirectUsingNavigate", skip_serializing_if = "Option::is_none")]
    pub redirect_using_navigate: Option<bool>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub listeners: Vec<&'static str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub dispatches: Vec<Dispatch>,
}
