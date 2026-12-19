use std::sync::OnceLock;

use hmac::{Hmac, KeyInit, Mac};
use laravel::axum::extract::FromRequest;
use laravel::http::UploadedFile;
use laravel::prelude::*;
use laravel::storage;
use laravel::stream::TryStreamExt;
use laravel::time::ToSpan;
use laravel::validation::{InvalidInput, Valid, Validate};
use rand::RngExt;
use rand::distr::Alphanumeric;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::Sha256;

use crate::component::Component;
use crate::cx::Cx;
use crate::synth::{split, tuple};
use crate::wire::{Wire, WireError};

pub const DIRECTORY: &str = "livewire-tmp";
const PREVIEWABLE: &[&str] =
    &["png", "gif", "bmp", "svg", "wav", "mp4", "mov", "avi", "wmv", "mp3", "m4a", "jpg", "jpeg", "mpga", "webp", "wma"];

static KEY: OnceLock<Vec<u8>> = OnceLock::new();

pub(crate) fn set_key(key: Vec<u8>) {
    let _ = KEY.set(key);
}

fn token(path: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(KEY.get().map_or(&[][..], Vec::as_slice)).expect("HMAC accepts keys of any length");
    mac.update(path.as_bytes());
    hex::encode(mac.finalize().into_bytes())[..8].to_owned()
}

pub fn sign_path(path: &str) -> String {
    format!("{}:{path}", token(path))
}

pub fn extract_signed_path(signed: &str) -> Option<&str> {
    let (given, path) = signed.split_once(':')?;
    let expected = token(path);
    (given.len() == expected.len() && given.bytes().zip(expected.bytes()).fold(0, |acc, (a, b)| acc | (a ^ b)) == 0)
        .then_some(path)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UploadMeta {
    pub name: String,
    #[serde(rename = "type")]
    pub mime_type: String,
    pub size: u64,
    pub hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemporaryUpload {
    filename: String,
    meta: Option<UploadMeta>,
}

impl TemporaryUpload {
    pub fn from_signed(signed: &str) -> Option<Self> {
        let path = extract_signed_path(signed)?;
        let filename = path.rsplit('/').next().unwrap_or(path);
        (!filename.is_empty() && !filename.starts_with('.')).then(|| Self { filename: filename.to_owned(), meta: None })
    }

    pub fn filename(&self) -> &str {
        &self.filename
    }

    pub fn path(&self) -> String {
        format!("{DIRECTORY}/{}", self.filename)
    }

    pub fn serialized(&self) -> String {
        format!("livewire-file:{}", sign_path(&self.filename))
    }

    pub fn meta(&self) -> Option<&UploadMeta> {
        self.meta.as_ref()
    }

    pub fn client_original_name(&self) -> &str {
        self.meta.as_ref().map_or("", |meta| meta.name.as_str())
    }

    pub fn client_original_extension(&self) -> &str {
        let name = self.client_original_name();
        name.rsplit_once('.').map_or("", |(_, extension)| extension)
    }

    pub fn mime_type(&self) -> &str {
        self.meta.as_ref().map_or("application/octet-stream", |meta| meta.mime_type.as_str())
    }

    pub fn size(&self) -> u64 {
        self.meta.as_ref().map_or(0, |meta| meta.size)
    }

    pub fn guess_extension(&self) -> Option<&'static str> {
        extension_for(self.mime_type())
    }

    pub fn is_previewable(&self) -> bool {
        self.guess_extension().is_some_and(|extension| PREVIEWABLE.contains(&extension))
    }

    pub fn temporary_url(&self) -> laravel::Result<String> {
        if !self.is_previewable() {
            return Err(laravel::abort_with(500, format!("File with extension [{}] is not previewable.", self.client_original_extension())));
        }
        laravel::url::temporary_signed_route(preview_file, 30.minutes(), self.filename.clone())
    }

    pub async fn get(&self) -> laravel::Result<Vec<u8>> {
        Ok(storage::get_with_limit(&self.path(), u64::MAX).await?.to_vec())
    }

    pub async fn exists(&self) -> laravel::Result<bool> {
        storage::exists(&self.path()).await
    }

    pub async fn delete(&self) -> laravel::Result<()> {
        storage::delete(&self.path()).await
    }

    pub async fn store_as(&self, directory: &str, name: &str) -> laravel::Result<String> {
        let path = [directory.trim_matches('/'), name.trim_matches('/')].iter().filter(|p| !p.is_empty()).copied().collect::<Vec<_>>().join("/");
        storage::copy(&self.path(), &path).await?;
        Ok(path)
    }

    pub async fn store(&self, directory: &str) -> laravel::Result<String> {
        let name = match self.guess_extension() {
            Some(extension) => format!("{}.{extension}", random(40)),
            None => random(40),
        };
        self.store_as(directory, &name).await
    }
}

fn extension_for(mime: &str) -> Option<&'static str> {
    Some(match mime {
        "image/png" => "png",
        "image/gif" => "gif",
        "image/bmp" | "image/x-ms-bmp" => "bmp",
        "image/svg+xml" | "image/svg" => "svg",
        "image/jpeg" => "jpg",
        "image/webp" => "webp",
        "audio/wav" | "audio/x-wav" => "wav",
        "audio/mpeg" => "mpga",
        "audio/mp4" | "audio/x-m4a" => "m4a",
        "audio/x-ms-wma" => "wma",
        "video/mp4" => "mp4",
        "video/quicktime" => "mov",
        "video/x-msvideo" => "avi",
        "video/x-ms-wmv" => "wmv",
        "application/pdf" => "pdf",
        "text/plain" => "txt",
        "application/zip" => "zip",
        _ => return None,
    })
}

fn random(length: usize) -> String {
    rand::rng().sample_iter(&Alphanumeric).take(length).map(char::from).collect()
}

fn from_value(value: Value) -> Result<TemporaryUpload, WireError> {
    match split(value).0 {
        Value::Null => Err(WireError::Empty),
        Value::String(s) if s.is_empty() => Err(WireError::Empty),
        Value::String(s) => s
            .strip_prefix("livewire-file:")
            .and_then(TemporaryUpload::from_signed)
            .ok_or(WireError::Type("a signed temporary upload")),
        _ => Err(WireError::Type("a signed temporary upload")),
    }
}

impl Wire for TemporaryUpload {
    fn dehydrate(&self) -> Value {
        tuple("fil", Value::String(self.serialized()), Map::new())
    }

    fn hydrate(value: Value) -> Result<Self, WireError> {
        from_value(value)
    }

    fn from_plain(value: Value) -> Result<Self, WireError> {
        from_value(value)
    }

    async fn load(&mut self) -> laravel::Result<()> {
        if self.meta.is_none() {
            let path = format!("{}.json", self.path());
            if storage::exists(&path).await? {
                self.meta = storage::json(&path).await.ok();
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct UploadRules {
    pub max_items: Option<usize>,
    pub min_kilobytes: Option<u64>,
    pub max_kilobytes: Option<u64>,
}

impl UploadRules {
    pub const fn new() -> Self {
        Self { max_items: None, min_kilobytes: None, max_kilobytes: None }
    }

    pub const fn max_items(mut self, count: usize) -> Self {
        self.max_items = Some(count);
        self
    }

    pub const fn min_kilobytes(mut self, kilobytes: u64) -> Self {
        self.min_kilobytes = Some(kilobytes);
        self
    }

    pub const fn max_kilobytes(mut self, kilobytes: u64) -> Self {
        self.max_kilobytes = Some(kilobytes);
        self
    }

    pub fn check(&self, field: &str, uploads: &[TemporaryUpload]) -> Vec<(String, String)> {
        let mut errors = Vec::new();
        if let Some(max) = self.max_items
            && uploads.len() > max
        {
            errors.push((field.to_owned(), format!("The {} field must not have more than {max} items.", attribute(field))));
        }
        for (index, upload) in uploads.iter().enumerate() {
            let path = format!("{field}.{index}");
            if let Some(min) = self.min_kilobytes
                && upload.size() < min * 1024
            {
                errors.push((path.clone(), format!("The {path} field must be at least {min} kilobytes.")));
            }
            if let Some(max) = self.max_kilobytes
                && upload.size() > max * 1024
            {
                errors.push((path.clone(), format!("The {path} field must not be greater than {max} kilobytes.")));
            }
        }
        errors
    }
}

fn attribute(field: &str) -> String {
    if field.split('.').any(|segment| segment.parse::<usize>().is_ok()) {
        field.to_owned()
    } else {
        field.replace('_', " ")
    }
}

#[derive(Deserialize, Validate)]
#[validate(anyone)]
struct UploadFiles {
    #[validate(required, each(file, max_kilobytes(12288)))]
    files: Vec<UploadedFile>,
}

fn mime_of(file: &UploadedFile, bytes: &[u8]) -> String {
    match file.content_type() {
        Some(kind) => kind.to_owned(),
        None if bytes.is_empty() => "application/x-empty".to_owned(),
        None if std::str::from_utf8(bytes).is_ok() => "text/plain".to_owned(),
        None => "application/octet-stream".to_owned(),
    }
}

pub async fn upload_file(request: Request) -> laravel::Result<Response> {
    if !request.has_valid_signature() {
        return Err(laravel::abort(401));
    }
    let form = match Valid::<UploadFiles>::from_request(request.into_http(), &()).await {
        Ok(Valid(form)) => form,
        Err(rejection) => return Ok(Response::from_http(rejection)),
    };
    let mut paths = Vec::with_capacity(form.files.len());
    for file in &form.files {
        let bytes = file.bytes().await.map_err(|e| laravel::abort_with(500, e.to_string()))?;
        let filename = format!("{}.bin", random(40));
        let mime_type = mime_of(file, &bytes);
        let hash = match extension_for(&mime_type) {
            Some(extension) => format!("{}.{extension}", random(40)),
            None => random(40),
        };
        let meta = UploadMeta { name: file.client_name().to_owned(), mime_type, size: file.size(), hash };
        storage::put(&format!("{DIRECTORY}/{filename}.json"), serde_json::to_vec(&meta).unwrap_or_default()).await?;
        storage::put_file_as(DIRECTORY, file, &filename).await?;
        paths.push(sign_path(&format!("/{filename}")));
    }
    Ok(Json(json!({"paths": paths})).into_response())
}

pub async fn preview_file(Params(filename): Params<String>, request: Request) -> laravel::Result<Response> {
    if !request.has_valid_signature() {
        return Err(laravel::abort(401));
    }
    let mut upload = TemporaryUpload { filename, meta: None };
    upload.load().await?;
    let mime = upload.mime_type().to_owned();
    Ok(storage::response(&upload.path())?.content_type(mime).into_response())
}

pub(crate) async fn cleanup_old_uploads() -> laravel::Result<()> {
    let files: Vec<String> = storage::all_files(DIRECTORY)?.try_collect().await?;
    let cutoff = std::time::SystemTime::now() - std::time::Duration::from_secs(24 * 60 * 60);
    for file in files {
        if let Ok(Some(modified)) = storage::last_modified(&file).await
            && modified < cutoff
        {
            storage::delete(&file).await?;
        }
    }
    Ok(())
}

pub(crate) fn signed_upload_url() -> laravel::Result<String> {
    laravel::url::temporary_signed_route(upload_file, 5.minutes(), ())
}

fn text(params: &[Value], index: usize) -> String {
    match params.get(index) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

fn flag(params: &[Value], index: usize, default: bool) -> bool {
    match params.get(index) {
        Some(Value::Bool(b)) => *b,
        Some(Value::Null) | None => default,
        Some(Value::String(s)) => !(s.is_empty() || s == "0" || s == "false"),
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0),
        Some(_) => true,
    }
}

async fn assign<T: Component>(component: &mut T, cx: &mut Cx<'_>, name: &str, value: Value) -> laravel::Result<()> {
    component.on_updating(cx, name, &value).await?;
    let segments: Vec<&str> = name.split('.').collect();
    component.state_update(segments[0], &segments[1..], value.clone()).map_err(|e| laravel::Error::new(500, e))?;
    component.state_load().await?;
    component.on_updated(cx, name, &value).await
}

fn existing_list<T: Component>(component: &T, name: &str) -> Option<Vec<Value>> {
    match component.state_get(name).map(crate::wire::plain) {
        Some(Value::Array(items)) => Some(items),
        _ => None,
    }
}

pub(crate) async fn call<T: Component>(component: &mut T, cx: &mut Cx<'_>, method: &str, params: &[Value]) -> Option<laravel::Result<Value>> {
    let result = match method {
        "_startUpload" => start(cx, params),
        "_finishUpload" => finish(component, cx, params).await,
        "_uploadErrored" => errored(cx, params),
        "_removeUpload" => remove(component, cx, params).await,
        _ => return None,
    };
    Some(result.map(|()| Value::Null))
}

fn start(cx: &mut Cx<'_>, params: &[Value]) -> laravel::Result<()> {
    let name = text(params, 0);
    cx.dispatch("upload:generatedSignedUrl", json!({"name": name, "url": signed_upload_url()?})).to_self();
    Ok(())
}

async fn finish<T: Component>(component: &mut T, cx: &mut Cx<'_>, params: &[Value]) -> laravel::Result<()> {
    cleanup_old_uploads().await?;
    let name = text(params, 0);
    let signed: Vec<String> = match params.get(1) {
        Some(Value::Array(items)) => items.iter().map(|item| item.as_str().unwrap_or_default().to_owned()).collect(),
        Some(Value::String(s)) => vec![s.clone()],
        _ => Vec::new(),
    };
    let uploads = signed
        .iter()
        .map(|signed| TemporaryUpload::from_signed(signed).ok_or_else(|| laravel::abort_with(403, "Invalid upload reference.")))
        .collect::<laravel::Result<Vec<_>>>()?;
    let filenames: Vec<&str> = uploads.iter().map(TemporaryUpload::filename).collect();
    let fresh: Vec<Value> = uploads.iter().map(|upload| Value::String(upload.serialized())).collect();
    let value = if flag(params, 2, false) {
        cx.dispatch("upload:finished", json!({"name": name, "tmpFilenames": filenames})).to_self();
        match existing_list(component, &name) {
            Some(mut existing) if flag(params, 3, true) => {
                existing.extend(fresh);
                Value::Array(existing)
            }
            _ => Value::Array(fresh),
        }
    } else {
        let first = filenames.first().copied().unwrap_or_default();
        cx.dispatch("upload:finished", json!({"name": name, "tmpFilenames": [first]})).to_self();
        let single = fresh.into_iter().next().unwrap_or(Value::Null);
        match existing_list(component, &name) {
            Some(mut existing) => {
                existing.push(single);
                Value::Array(existing)
            }
            None => single,
        }
    };
    assign(component, cx, &name, value).await
}

fn errored(cx: &mut Cx<'_>, params: &[Value]) -> laravel::Result<()> {
    let name = text(params, 0);
    cx.dispatch("upload:errored", json!({"name": name})).to_self();
    let mut invalid = InvalidInput::new();
    if let Some(Value::String(json)) = params.get(1) {
        let needle = if flag(params, 2, false) { "files" } else { "files.0" };
        let replaced = replace_ignoring_case(json, needle, &name);
        if let Ok(Value::Object(errors)) = serde_json::from_str::<Value>(&replaced).map(|v| v.get("errors").cloned().unwrap_or(Value::Null)) {
            for (field, messages) in errors {
                for message in messages.as_array().into_iter().flatten().filter_map(Value::as_str) {
                    invalid.add(field.clone(), message.to_owned());
                }
            }
        }
    }
    if invalid.is_empty() {
        invalid.add(name.clone(), format!("The {} failed to upload.", attribute(&name)));
    }
    Err(invalid.into())
}

fn replace_ignoring_case(haystack: &str, needle: &str, replacement: &str) -> String {
    let lower = haystack.to_ascii_lowercase();
    let mut out = String::with_capacity(haystack.len());
    let mut rest = 0;
    for (index, _) in lower.match_indices(&needle.to_ascii_lowercase()) {
        out.push_str(&haystack[rest..index]);
        out.push_str(replacement);
        rest = index + needle.len();
    }
    out.push_str(&haystack[rest..]);
    out
}

async fn remove<T: Component>(component: &mut T, cx: &mut Cx<'_>, params: &[Value]) -> laravel::Result<()> {
    let name = text(params, 0);
    let filename = text(params, 1);
    let current = component.state_get(&name).map(crate::wire::plain);
    let matches = |value: &Value| value.as_str().and_then(|s| s.strip_prefix("livewire-file:")).and_then(TemporaryUpload::from_signed);
    match current {
        Some(Value::Array(items)) if items.first().and_then(matches).is_some() => {
            cx.dispatch("upload:removed", json!({"name": name, "tmpFilename": filename})).to_self();
            let mut kept = Vec::with_capacity(items.len());
            for item in items {
                match matches(&item) {
                    Some(upload) if upload.filename() == filename => upload.delete().await?,
                    _ => kept.push(item),
                }
            }
            assign(component, cx, &name, Value::Array(kept)).await
        }
        Some(value) if matches(&value).is_some_and(|upload| upload.filename() == filename) => {
            if let Some(upload) = matches(&value) {
                upload.delete().await?;
            }
            cx.dispatch("upload:removed", json!({"name": name, "tmpFilename": filename})).to_self();
            assign(component, cx, &name, Value::Null).await
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::php_json::encode;

    #[test]
    fn signs_paths_like_temporary_uploaded_file() {
        set_key(b"0123456789abcdef0123456789abcdef".to_vec());
        let signed = sign_path("AbC.bin");
        assert_eq!(signed.len(), 8 + 1 + 7);
        assert_eq!(extract_signed_path(&signed), Some("AbC.bin"));
        assert_eq!(extract_signed_path("00000000:AbC.bin"), None);
        let upload = TemporaryUpload::from_signed(&signed).unwrap();
        assert_eq!(encode(&upload.dehydrate()), format!(r#"["livewire-file:{signed}",{{"s":"fil"}}]"#));
        let list = vec![upload.clone()];
        assert_eq!(encode(&list.dehydrate()), format!(r#"[[["livewire-file:{signed}",{{"s":"fil"}}]],{{"s":"arr"}}]"#));
        assert_eq!(Vec::<TemporaryUpload>::hydrate(list.dehydrate()).unwrap(), list);
        assert!(TemporaryUpload::from_plain(json!("livewire-file:00000000:AbC.bin")).is_err());
    }

    #[test]
    fn checks_upload_rules_with_laravel_messages() {
        let upload = TemporaryUpload {
            filename: "a.bin".into(),
            meta: Some(UploadMeta { name: "a.txt".into(), mime_type: "text/plain".into(), size: 2048, hash: String::new() }),
        };
        let errors = UploadRules::new().max_items(1).max_kilobytes(1).check("attachments", &[upload.clone(), upload]);
        assert_eq!(errors[0].1, "The attachments field must not have more than 1 items.");
        assert_eq!(errors[1], ("attachments.0".into(), "The attachments.0 field must not be greater than 1 kilobytes.".into()));
    }
}
