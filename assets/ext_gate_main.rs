use std::sync::Arc;

use paymenter_ext::php_rt::{self, Value};
use paymenter_ext::testing::SqliteRuntime;
use paymenter_ext::{HttpResponse, host};

fn normalize<'a>(value: Value) -> php_rt::BoxFuture<'a, php_rt::Result<serde_json::Value>> {
    Box::pin(async move {
        Ok(match &value {
            Value::Object(o) if o.class() == "Illuminate\\Support\\Collection" => {
                normalize(value.call("all", vec![]).await?).await?
            }
            Value::Object(o) if o.class().contains("Carbon") => value.call("toJSON", vec![]).await?.to_json(),
            Value::Object(o) if o.class() == "Illuminate\\Support\\HtmlString" => {
                serde_json::json!({"__html": value.call("toHtml", vec![]).await?.to_php_string()})
            }
            Value::Object(o) if o.class() == "Illuminate\\View\\View" => {
                serde_json::json!({"__view": value.call("name", vec![]).await?.to_php_string()})
            }
            Value::Object(o) if o.class() == "Illuminate\\Http\\JsonResponse" => {
                let status = value.call("getStatusCode", vec![]).await?.to_int();
                let data = normalize(value.call("getData", vec![]).await?).await?;
                serde_json::json!({"__json": data, "__status": status})
            }
            Value::Object(o) if o.class() == "Illuminate\\Http\\RedirectResponse" => {
                serde_json::json!({"__redirect": value.call("getTargetUrl", vec![]).await?.to_php_string()})
            }
            Value::Object(o) if o.class() == "stdClass" => {
                serde_json::json!({"__object": normalize(o.to_array().unwrap_or_default()).await?})
            }
            Value::Object(o) if paymenter_ext::orm::meta::get(o.class()).is_some() => {
                let class = o.class().to_owned();
                let attributes = normalize(value.call("toArray", vec![]).await?).await?;
                serde_json::json!({"__model": class, "attributes": attributes})
            }
            Value::Object(o) => serde_json::json!({"__class": o.class()}),
            Value::Array(items) => {
                let mut normalized = Vec::new();
                for (k, v) in items.iter() {
                    normalized.push((k.to_string(), normalize(v.clone()).await?));
                }
                if items.is_list() {
                    serde_json::Value::Array(normalized.into_iter().map(|(_, v)| v).collect())
                } else {
                    serde_json::Value::Object(normalized.into_iter().collect())
                }
            }
            Value::Float(f) => serde_json::json!({"__float": php_rt::builtins::var_export_float(*f)}),
            other => other.to_json(),
        })
    })
}

async fn resolve(arg: serde_json::Value) -> php_rt::Result<Value> {
    if let Some(spec) = arg.get("__request") {
        return host::new_object("Illuminate\\Http\\Request", vec![Value::from(spec.clone())]).await;
    }
    if let Some(class) = arg.get("__model").and_then(|c| c.as_str()) {
        let id = Value::from(arg["id"].clone());
        return host::static_call(class, "find", vec![id]).await;
    }
    Ok(Value::from(arg))
}

async fn run(call: serde_json::Value) -> serde_json::Value {
    let mut out = serde_json::json!({"method": call["method"]});
    let outcome: php_rt::Result<serde_json::Value> = async {
        let config = Value::from(call.get("config").cloned().unwrap_or(serde_json::json!([])));
        let extension = host::new_object(call["class"].as_str().unwrap_or_default(), vec![config]).await?;
        if let Some(id) = call.get("auth").filter(|a| !a.is_null()) {
            let user = host::static_call("App\\Models\\User", "find", vec![Value::from(id.clone())]).await?;
            paymenter_ext::paymenter::set_auth_user(Some(user));
        }
        let mut args = Vec::new();
        for arg in call.get("args").and_then(|a| a.as_array()).cloned().unwrap_or_default() {
            args.push(resolve(arg).await?);
        }
        let result = extension.call(call["method"].as_str().unwrap_or_default(), args).await?;
        normalize(result).await
    }
    .await;
    match outcome {
        Ok(result) => out["result"] = result,
        Err(error) => out["exception"] = serde_json::json!({"class": error.class(), "message": error.message()}),
    }
    out
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let database = std::path::PathBuf::from(&args[1]);
    let call: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&args[2]).expect("call")).expect("call json");
    let models: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&args[3]).expect("models")).expect("models json");
    paymenter_ext::orm::meta::install(&models);
    __EXTENSION__::register();
    let runtime = Arc::new(SqliteRuntime::open(&database, call.get("app_config").cloned().unwrap_or_default()).expect("sqlite"));
    runtime.queue(call.get("http").and_then(|h| h.as_array()).cloned().unwrap_or_default().into_iter().map(|r| HttpResponse {
        status: r.get("status").and_then(|s| s.as_u64()).unwrap_or(200) as u16,
        headers: r
            .get("headers")
            .and_then(|h| h.as_object())
            .map(|h| h.iter().map(|(k, v)| (k.clone(), v.as_str().unwrap_or_default().to_owned())).collect())
            .unwrap_or_default(),
        body: match r.get("body") {
            Some(serde_json::Value::String(s)) => s.clone(),
            Some(other) => other.to_string(),
            None => String::new(),
        },
    }));
    paymenter_ext::install(runtime.clone());
    laravel_rt::set_deterministic(Some(42));
    let now = call.get("now").and_then(|n| n.as_str()).unwrap_or("2026-01-01 00:00:00").to_owned();
    let mut out = pollster::block_on(async {
        let frozen = laravel_rt::static_call("Carbon\\Carbon", "parse", vec![Value::from(now)]).await;
        if let Some(Ok(frozen)) = frozen {
            let timestamp = frozen.call("getTimestamp", vec![]).await.map(|t| t.to_int()).unwrap_or_default();
            laravel_rt::set_test_now(Some(timestamp));
        }
        run(call).await
    });
    out["requests"] = runtime
        .take_recorded()
        .into_iter()
        .map(|r| {
            let mut headers: Vec<(String, String)> = r
                .headers
                .into_iter()
                .map(|(k, v)| (k.to_ascii_lowercase(), v))
                .filter(|(k, _)| !matches!(k.as_str(), "user-agent" | "content-length" | "host"))
                .collect();
            headers.sort();
            serde_json::json!({
                "method": r.method,
                "url": r.url,
                "headers": headers.into_iter().map(|(k, v)| (k, serde_json::Value::String(v))).collect::<serde_json::Map<_, _>>(),
                "body": r.body.unwrap_or_default(),
            })
        })
        .collect();
    println!("\n__LARARUST__{out}");
}
