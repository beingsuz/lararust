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

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Download {
    pub name: String,
    pub content: String,
    #[serde(rename = "contentType")]
    pub content_type: Option<String>,
}

impl Download {
    pub fn new(name: impl Into<String>, content: impl AsRef<[u8]>, content_type: Option<String>) -> Self {
        use base64::Engine;
        Self { name: name.into(), content: base64::engine::general_purpose::STANDARD.encode(content), content_type }
    }
}

pub fn disposition_filename(header: &str) -> String {
    if let Some(index) = header.to_ascii_lowercase().find("filename*=utf-8''") {
        let encoded = &header[index + "filename*=utf-8''".len()..];
        let decoded: String = form_urlencoded::parse(format!("x={}", encoded.replace('+', "%2B")).as_bytes())
            .next()
            .map(|(_, value)| value.into_owned())
            .unwrap_or_default();
        return decoded;
    }
    if let Some(start) = header.find("filename=\"") {
        let rest = &header[start + "filename=\"".len()..];
        if let Some(end) = rest.find('"') {
            return rest[..end].to_owned();
        }
    }
    if let Some(start) = header.find("filename=") {
        let rest = &header[start + "filename=".len()..];
        let end = rest.find([';', ' ']).unwrap_or(rest.len());
        if end > 0 {
            return rest[..end].to_owned();
        }
    }
    "download".to_owned()
}

fn partials<S: serde::Serializer>(partials: &IndexMap<String, String>, serializer: S) -> Result<S::Ok, S::Error> {
    if partials.is_empty() { Vec::<Value>::new().serialize(serializer) } else { partials.serialize(serializer) }
}

#[derive(Debug, Default, Clone, Serialize)]
pub struct Effects {
    #[serde(serialize_with = "partials")]
    pub partials: IndexMap<String, String>,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download: Option<Download>,
    #[serde(skip_serializing_if = "IndexMap::is_empty")]
    pub scripts: IndexMap<String, String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downloads_match_support_file_downloads() {
        let download = Download::new("invoice-LW-1.pdf", "%PDF-1.4 probe 1", None);
        assert_eq!(
            serde_json::to_string(&download).unwrap(),
            r#"{"name":"invoice-LW-1.pdf","content":"JVBERi0xLjQgcHJvYmUgMQ==","contentType":null}"#
        );
        assert_eq!(disposition_filename("attachment; filename=report.csv"), "report.csv");
        assert_eq!(disposition_filename("attachment; filename=\"test file.jpg\""), "test file.jpg");
        assert_eq!(
            disposition_filename("attachment; filename=\"resume final.txt\"; filename*=utf-8''r%C3%A9sum%C3%A9%20final.txt"),
            "r\u{e9}sum\u{e9} final.txt"
        );
        assert_eq!(disposition_filename(""), "download");
    }
}
