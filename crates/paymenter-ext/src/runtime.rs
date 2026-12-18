use std::sync::{Arc, RwLock};

use php_rt::{BoxFuture, Error, Result, Value};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct HttpRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
    pub verify_tls: bool,
    pub timeout_secs: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

pub struct Write {
    pub affected: u64,
    pub last_insert_id: i64,
}

pub trait Runtime: Send + Sync {
    fn http(&self, request: HttpRequest) -> BoxFuture<'_, Result<HttpResponse>>;

    fn select(&self, sql: String, bindings: Vec<Value>) -> BoxFuture<'_, Result<Vec<Value>>>;

    fn execute(&self, sql: String, bindings: Vec<Value>) -> BoxFuture<'_, Result<Write>>;

    fn function<'a>(&'a self, name: &'a str, args: Vec<Value>) -> BoxFuture<'a, Option<Result<Value>>> {
        let _ = (name, args);
        Box::pin(async { None })
    }

    fn static_call<'a>(&'a self, class: &'a str, method: &'a str, args: Vec<Value>) -> BoxFuture<'a, Option<Result<Value>>> {
        let _ = (class, method, args);
        Box::pin(async { None })
    }

    fn new_object<'a>(&'a self, class: &'a str, args: Vec<Value>) -> BoxFuture<'a, Option<Result<Value>>> {
        let _ = (class, args);
        Box::pin(async { None })
    }

    fn class_const<'a>(&'a self, class: &'a str, name: &'a str) -> BoxFuture<'a, Option<Result<Value>>> {
        let _ = (class, name);
        Box::pin(async { None })
    }

    fn constant(&self, name: &str) -> Option<Value> {
        let _ = name;
        None
    }

    fn decrypt(&self, value: &str) -> Result<String> {
        Ok(value.to_owned())
    }

    fn echo(&self, text: &str) {
        let _ = text;
    }
}

static RUNTIME: RwLock<Option<Arc<dyn Runtime>>> = RwLock::new(None);

pub fn install(runtime: Arc<dyn Runtime>) {
    crate::host::install_hooks();
    *RUNTIME.write().expect("runtime lock") = Some(runtime);
}

pub fn runtime() -> Result<Arc<dyn Runtime>> {
    RUNTIME
        .read()
        .expect("runtime lock")
        .clone()
        .ok_or_else(|| Error::of("RuntimeException", "no paymenter-ext runtime installed"))
}

pub struct NullRuntime;

impl Runtime for NullRuntime {
    fn http(&self, request: HttpRequest) -> BoxFuture<'_, Result<HttpResponse>> {
        Box::pin(async move { Err(Error::of("RuntimeException", format!("no HTTP in this runtime: {}", request.url))) })
    }

    fn select(&self, _: String, _: Vec<Value>) -> BoxFuture<'_, Result<Vec<Value>>> {
        Box::pin(async { Err(Error::of("RuntimeException", "no database in this runtime")) })
    }

    fn execute(&self, _: String, _: Vec<Value>) -> BoxFuture<'_, Result<Write>> {
        Box::pin(async { Err(Error::of("RuntimeException", "no database in this runtime")) })
    }
}
