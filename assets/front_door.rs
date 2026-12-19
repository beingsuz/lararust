use laravel::axum::body::{Body, to_bytes};
use laravel::axum::http::Method;
use laravel::http::client::{self, reqwest::redirect::Policy};
use laravel::prelude::*;

const HOP_HEADERS: &[&str] = &["host", "content-length", "connection", "transfer-encoding", "keep-alive"];
const FORWARDED_HEADERS: &[&str] = &["forwarded", "x-forwarded-for", "x-forwarded-host", "x-forwarded-port", "x-forwarded-prefix", "x-forwarded-proto"];

pub async fn forward(request: laravel::axum::extract::Request) -> laravel::Result<Response> {
    let php = std::env::var("LARAVEL_PHP_URL").unwrap_or_else(|_| "http://127.0.0.1:8001".to_owned());
    let request = Request::from_http(request);
    if matches!(*request.method(), Method::GET | Method::HEAD)
        && let Some(file) = public_file(request.uri().path())
    {
        return Ok(laravel::http::File::new(file).into_response());
    }
    let origin = request.origin();
    let (scheme, authority) = origin.split_once("://").unwrap_or(("http", origin.as_str()));
    let forwarded = [
        ("host", authority.to_owned()),
        ("x-forwarded-for", request.ip().to_string()),
        ("x-forwarded-host", authority.to_owned()),
        ("x-forwarded-proto", scheme.to_owned()),
    ];
    let (parts, body) = request.into_http().into_parts();
    let path = parts.uri.path_and_query().map_or("/", |p| p.as_str());
    let bytes = to_bytes(body, usize::MAX)
        .await
        .map_err(|error| laravel::Error::new(StatusCode::BAD_REQUEST, error))?;
    let content_type = parts.headers.get("content-type").and_then(|value| value.to_str().ok());
    let method = if spoofed(&parts, content_type.unwrap_or_default(), &bytes) { Method::POST } else { parts.method.clone() };

    let headers = parts
        .headers
        .keys()
        .filter(|name| !HOP_HEADERS.contains(&name.as_str()) && !FORWARDED_HEADERS.contains(&name.as_str()))
        .map(|name| {
            let values: Vec<&str> = parts.headers.get_all(name).iter().filter_map(|value| value.to_str().ok()).collect();
            let separator = if name == "cookie" { "; " } else { ", " };
            (name.as_str().to_owned(), values.join(separator))
        })
        .chain(forwarded.map(|(name, value)| (name.to_owned(), value)));
    let mut pending = client::request(method, format!("{php}{path}"))
        .headers(headers)
        .configure_transport(|transport| transport.redirect(Policy::none()));
    if !bytes.is_empty() {
        pending = pending.body(bytes, content_type.unwrap_or("application/octet-stream"));
    }
    let upstream = pending.await?;

    let mut response = laravel::axum::http::Response::builder().status(upstream.status());
    for (name, value) in upstream.headers() {
        if !HOP_HEADERS.contains(&name.as_str()) {
            response = response.header(name, value);
        }
    }
    let response = response
        .body(Body::from(upstream.bytes().clone()))
        .map_err(|error| laravel::Error::new(StatusCode::BAD_GATEWAY, error))?;

    Ok(Response::new(response))
}

fn spoofed(parts: &laravel::axum::http::request::Parts, content_type: &str, body: &[u8]) -> bool {
    if !matches!(parts.method, Method::PUT | Method::PATCH | Method::DELETE) {
        return false;
    }
    let field = |pairs: &[u8]| pairs.split(|byte| *byte == b'&').any(|pair| pair.starts_with(b"_method="));
    parts.headers.contains_key("x-http-method-override")
        || parts.uri.query().is_some_and(|query| field(query.as_bytes()))
        || (content_type.starts_with("application/x-www-form-urlencoded") && field(body))
        || (content_type.starts_with("multipart/form-data") && body.windows(14).any(|window| window == b"name=\"_method\""))
}

#[laravel::http::middleware]
pub async fn root(request: Request, next: laravel::http::Next) -> laravel::Result<Response> {
    if request.uri().path() == "/" && !matches!(*request.method(), Method::GET | Method::HEAD) {
        return forward(request.into_http()).await;
    }
    Ok(next.run(request).await)
}

fn public_file(path: &str) -> Option<std::path::PathBuf> {
    let relative = path.trim_start_matches('/');
    if relative.is_empty() || relative.split('/').any(|s| s.is_empty() || s.starts_with('.') || s.contains(['%', '\\'])) {
        return None;
    }
    let file = std::env::var("APP_BASE_PATH").map(std::path::PathBuf::from).unwrap_or_default().join("public").join(relative);
    file.is_file().then_some(file)
}
