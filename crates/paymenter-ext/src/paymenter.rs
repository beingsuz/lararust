use std::sync::Arc;

use php_rt::{BoxFuture, Object, ObjectRef, Result, Value, arg};

use crate::host;

pub struct Opaque {
    class: String,
}

impl Object for Opaque {
    fn class(&self) -> &str {
        &self.class
    }
}

pub struct HtmlString {
    html: String,
}

impl Object for HtmlString {
    fn class(&self) -> &str {
        "Illuminate\\Support\\HtmlString"
    }

    fn call<'a>(&'a self, method: &'a str, _args: Vec<Value>) -> BoxFuture<'a, Result<Value>> {
        Box::pin(async move {
            match method.to_ascii_lowercase().as_str() {
                "tohtml" | "__tostring" => Ok(Value::Str(self.html.clone())),
                "isempty" => Ok(Value::Bool(self.html.is_empty())),
                "isnotempty" => Ok(Value::Bool(!self.html.is_empty())),
                _ => Err(php_rt::Error::of(
                    "BadMethodCallException",
                    format!("Call to undefined method Illuminate\\Support\\HtmlString::{method}()"),
                )),
            }
        })
    }

    fn to_string(&self) -> Option<String> {
        Some(self.html.clone())
    }
}

pub async fn static_call(class: &str, method: &str, args: Vec<Value>) -> Option<Result<Value>> {
    match class {
        "Filament\\Notifications\\Notification" if method.eq_ignore_ascii_case("make") => {
            Some(Ok(Value::Object(ObjectRef(Arc::new(Fluent { class: "Filament\\Notifications\\Notification".into() })))))
        }
        "Illuminate\\Support\\Facades\\Auth" | "Auth" => auth_facade(method).await,
        "Illuminate\\Support\\Facades\\Route" | "Route" => route_facade(method, &args).await,
        "App\\Helpers\\ExtensionHelper" | "ExtensionHelper" => extension_helper(method, args).await,
        "Illuminate\\Support\\Facades\\Crypt" | "Crypt" => crate::crypt::static_call(method, &args).await,
        _ => None,
    }
}

pub async fn new_object(class: &str, args: Vec<Value>) -> Option<Result<Value>> {
    if class == "Illuminate\\Support\\HtmlString" {
        let html = args.first().map(Value::to_php_string).unwrap_or_default();
        return Some(Ok(Value::Object(ObjectRef(Arc::new(HtmlString { html })))));
    }
    if class == "Illuminate\\Http\\Request" {
        return Some(Ok(crate::request::Request::create(&args.first().cloned().unwrap_or_default())));
    }
    if class.starts_with("App\\Rules\\") {
        return Some(Ok(Value::Object(ObjectRef(Arc::new(Opaque { class: class.to_owned() })))));
    }
    None
}

fn is_falsy(value: &Value) -> bool {
    !value.truthy()
}

async fn gateway_named(extension: &Value) -> Result<Value> {
    host::static_call("App\\Models\\Gateway", "where", vec![Value::from("extension"), extension.clone()])
        .await?
        .call("first", vec![])
        .await
}

async fn add_payment(args: &[Value], status: &str) -> Result<Value> {
    let invoice = arg(args, 0);
    let gateway = arg(args, 1);
    let amount = arg(args, 2);
    let fee = arg(args, 3);
    let transaction_id = arg(args, 4);
    let is_credit = args.get(6).cloned().unwrap_or(Value::Bool(false));
    let gateway = if gateway.is_null() { gateway } else { gateway_named(&gateway).await? };
    let invoice_id = match &invoice {
        Value::Object(_) => invoice.fetch("id").await?,
        other => other.clone(),
    };
    let invoice = host::static_call("App\\Models\\Invoice", "where", vec![Value::from("id"), invoice_id])
        .await?
        .call("firstOrFail", vec![])
        .await?;
    let gateway_id = if gateway.is_null() { Value::Null } else { gateway.fetch("id").await? };
    let transactions = invoice.call("transactions", vec![]).await?;
    if is_falsy(&transaction_id) {
        return transactions
            .call(
                "create",
                vec![php_rt::arr![
                    "gateway_id" => gateway_id,
                    "amount" => amount,
                    "fee" => fee,
                    "status" => status,
                    "is_credit_transaction" => is_credit,
                ]],
            )
            .await;
    }
    let mut update = php_rt::arr![
        "gateway_id" => gateway_id,
        "amount" => amount,
        "status" => status,
        "is_credit_transaction" => is_credit,
    ];
    if !fee.is_null() {
        *update.index_mut("fee")? = fee;
    }
    transactions
        .call("updateOrCreate", vec![php_rt::arr!["transaction_id" => transaction_id], update])
        .await
}

async fn extension_helper(method: &str, args: Vec<Value>) -> Option<Result<Value>> {
    Some(match method.to_ascii_lowercase().as_str() {
        "addpayment" => add_payment(&args, "succeeded").await,
        "addprocessingpayment" => add_payment(&args, "processing").await,
        "addfailedpayment" => add_payment(&args, "failed").await,
        "addpaymentfee" => add_payment_fee(&args).await,
        "makebillingagreement" => make_billing_agreement(&args).await,
        _ => return None,
    })
}

async fn add_payment_fee(args: &[Value]) -> Result<Value> {
    let transaction = host::static_call("App\\Models\\InvoiceTransaction", "where", vec![Value::from("transaction_id"), arg(args, 0)])
        .await?
        .call("firstOrFail", vec![])
        .await?;
    transaction.set_prop("fee", arg(args, 1))?;
    transaction.call("save", vec![]).await?;
    Ok(transaction)
}

async fn make_billing_agreement(args: &[Value]) -> Result<Value> {
    let user = arg(args, 0);
    let gateway = host::static_call("App\\Models\\Gateway", "where", vec![Value::from("extension"), arg(args, 1)])
        .await?
        .call("firstOrFail", vec![])
        .await?;
    host::static_call(
        "App\\Models\\BillingAgreement",
        "updateOrCreate",
        vec![
            php_rt::arr![
                "external_reference" => arg(args, 3),
                "user_id" => user.fetch("id").await?,
                "gateway_id" => gateway.fetch("id").await?,
            ],
            php_rt::arr!["name" => arg(args, 2), "type" => arg(args, 4), "expiry" => arg(args, 5)],
        ],
    )
    .await
}

fn cents(value: &Value) -> i64 {
    (value.to_float() * 100.0).round() as i64
}

async fn rows(table: &str, column: &str, id: &Value) -> Result<Vec<Value>> {
    let sql = format!("select * from `{table}` where `{column}` = ?");
    crate::runtime::runtime()?.select(sql, vec![id.clone()]).await
}

pub async fn invoice_total_cents(invoice_id: &Value) -> Result<i64> {
    let mut total = 0;
    for item in rows("invoice_items", "invoice_id", invoice_id).await? {
        total += cents(&item.index("price")) * item.index("quantity").to_int();
    }
    let mut debit = 0.0;
    let mut credit = 0.0;
    for note in rows("adjustment_notes", "invoice_id", invoice_id).await? {
        if note.index("status").to_php_string() != "active" {
            continue;
        }
        match note.index("type").to_php_string().as_str() {
            "debit" => debit += note.index("amount").to_float(),
            "credit" => credit += note.index("amount").to_float(),
            _ => {}
        }
    }
    Ok(total + cents(&Value::Float(debit)) + cents(&Value::Float(credit)))
}

pub async fn invoice_remaining(invoice_id: &Value) -> Result<f64> {
    let total = invoice_total_cents(invoice_id).await?;
    let mut paid = 0;
    for transaction in rows("invoice_transactions", "invoice_id", invoice_id).await? {
        if transaction.index("status").to_php_string() == "succeeded" {
            paid += cents(&transaction.index("amount")) - cents(&transaction.index("refunded_amount"));
        }
    }
    Ok((total - paid) as f64 / 100.0)
}

pub async fn saved(model: &Value, class: &str, created: bool, dirty: &php_rt::Array, previous: &php_rt::Array) -> Result<()> {
    match class {
        "App\\Models\\InvoiceTransaction" => settle(model).await,
        "App\\Models\\Invoice" if !created => {
            let paid_now = dirty.get_key(&php_rt::Key::from_str("status")).is_some_and(|v| v.to_php_string() == "paid");
            let _ = previous;
            if paid_now { invoice_paid(model).await } else { Ok(()) }
        }
        _ => Ok(()),
    }
}

async fn settle(transaction: &Value) -> Result<()> {
    settle_invoice(transaction).await?;
    if transaction.fetch("status").await?.to_php_string() == "failed" {
        let invoice = host::static_call("App\\Models\\Invoice", "find", vec![transaction.fetch("invoice_id").await?]).await?;
        if !invoice.is_null() {
            invoice_notification(&invoice, "invoice_payment_failed").await?;
        }
    }
    Ok(())
}

async fn settle_invoice(transaction: &Value) -> Result<()> {
    let invoice_id = transaction.fetch("invoice_id").await?;
    let invoice = host::static_call("App\\Models\\Invoice", "find", vec![invoice_id.clone()]).await?;
    if invoice.is_null() {
        return Ok(());
    }
    let status = invoice.fetch("status").await?.to_php_string();
    if status != "cancelled" && status != "paid" && invoice_remaining(&invoice_id).await? <= 0.0 {
        invoice.set_prop("status", "paid")?;
        invoice.call("save", vec![]).await?;
    }
    Ok(())
}

async fn invoice_paid(invoice: &Value) -> Result<()> {
    let id = invoice.fetch("id").await?;
    for item in rows("invoice_items", "invoice_id", &id).await? {
        if item.index("reference_type").to_php_string() == "App\\Models\\Credit" {
            credit_item(invoice, &item).await?;
        }
    }
    create_snapshot(invoice).await?;
    invoice_notification(invoice, "invoice_paid").await
}

async fn config(key: &str, default: Value) -> Result<Value> {
    Ok(crate::runtime::runtime()?
        .function("config", vec![Value::from(key), default.clone()])
        .await
        .transpose()?
        .unwrap_or(default))
}

fn unsupported(what: &str) -> php_rt::Error {
    php_rt::Error::of("LararustUnsupported", format!("{what} is not reproduced by the test runtime"))
}

async fn create_snapshot(invoice: &Value) -> Result<()> {
    if !config("settings.invoice_snapshot", Value::Bool(true)).await?.truthy() {
        return Ok(());
    }
    let id = invoice.fetch("id").await?;
    if !rows("invoice_snapshots", "invoice_id", &id).await?.is_empty() {
        return Ok(());
    }
    let user_id = invoice.fetch("user_id").await?;
    let user = host::static_call("App\\Models\\User", "find", vec![user_id.clone()]).await?;
    let name = if user.is_null() { Value::Null } else { user.fetch("name").await? };
    let sql = "select p.`key` as k, p.value as v from properties p join custom_properties c on c.id = p.custom_property_id where p.model_type = 'App\\Models\\User' and p.model_id = ? and c.show_on_invoice = 1 order by p.id";
    let mut properties = php_rt::Array::new();
    for row in crate::runtime::runtime()?.select(sql.to_owned(), vec![user_id.clone()]).await? {
        properties.insert_key(php_rt::Key::from_str(&row.index("k").to_php_string()), row.index("v"));
    }
    let company = config("settings.company_name", Value::Null).await?;
    let mut data = php_rt::arr![
        "name" => name,
        "properties" => Value::from(properties),
        "bill_to" => config("settings.bill_to_text", company).await?,
        "invoice_id" => id,
    ];
    let country_rows = crate::runtime::runtime()?
        .select(
            "select value from properties where model_type = 'App\\Models\\User' and model_id = ? and `key` = 'country' limit 1".to_owned(),
            vec![user_id],
        )
        .await?;
    if !country_rows.is_empty() {
        return Err(unsupported("tax lookup by user country"));
    }
    let rate = crate::runtime::runtime()?
        .select("select * from tax_rates where country in (null, 'all') order by country = null desc limit 1".to_owned(), vec![])
        .await?;
    if let Some(rate) = rate.first() {
        *data.index_mut("tax_name")? = rate.index("name");
        *data.index_mut("tax_rate")? = rate.index("rate");
        *data.index_mut("tax_country")? = rate.index("country");
    }
    host::static_call("App\\Models\\InvoiceSnapshot", "create", vec![data]).await?;
    Ok(())
}

fn blade_escape(text: &str) -> String {
    php_rt::builtins::htmlspecialchars(&[Value::from(text)]).map(|v| v.to_php_string()).unwrap_or_default()
}

async fn blade_value(expression: &str, invoice: &Value) -> Result<String> {
    let expression = expression.trim();
    match expression {
        "$invoice->id" => Ok(invoice.fetch("id").await?.to_php_string()),
        "$invoice->formattedTotal" => formatted_total(invoice).await,
        "route(\"invoices.show\", $invoice)" => Ok(crate::host::function("route", vec![Value::from("invoices.show"), invoice.clone()])
            .await?
            .to_php_string()),
        other => Err(unsupported(&format!("notification template expression {other}"))),
    }
}

async fn formatted_total(invoice: &Value) -> Result<String> {
    let total = invoice_total_cents(&invoice.fetch("id").await?).await? as f64 / 100.0;
    let currency = crate::runtime::runtime()?
        .select("select * from currencies where code = ?".to_owned(), vec![invoice.fetch("currency_code").await?])
        .await?;
    let Some(currency) = currency.first() else { return Ok("Not available in your currency".into()) };
    let (decimals, thousands) = match currency.index("format").to_php_string().as_str() {
        "1.000,00" => (",", "."),
        "1,000.00" => (".", ","),
        "1 000,00" => (",", " "),
        "1 000.00" => (".", " "),
        _ => ("", ""),
    };
    let amount = if decimals.is_empty() {
        Value::Float(total).to_php_string()
    } else {
        php_rt::builtins::number_format(&[Value::Float(total), Value::Int(2), Value::from(decimals), Value::from(thousands)])?.to_php_string()
    };
    Ok(format!("{}{amount}{}", currency.index("prefix").to_php_string(), currency.index("suffix").to_php_string()))
}

async fn blade_render(template: &str, invoice: &Value) -> Result<String> {
    let mut out = String::new();
    let mut rest = template;
    while let Some(open) = rest.find("{{") {
        out.push_str(&rest[..open]);
        let Some(close) = rest[open..].find("}}") else { break };
        let expression = &rest[open + 2..open + close];
        out.push_str(&blade_escape(&blade_value(expression, invoice).await?));
        rest = &rest[open + close + 2..];
    }
    out.push_str(rest);
    Ok(out)
}

fn enabled_for(template: &Value, column: &str, preference: Option<&Value>) -> bool {
    match template.index(column).to_php_string().as_str() {
        "force" => true,
        "never" => false,
        other => match preference {
            Some(p) => p.index(column).truthy(),
            None => other == "choice_on",
        },
    }
}

async fn invoice_notification(invoice: &Value, key: &str) -> Result<()> {
    let runtime = crate::runtime::runtime()?;
    let templates = runtime.select("select * from notification_templates where `key` = ? limit 1".to_owned(), vec![Value::from(key)]).await?;
    let Some(template) = templates.first() else { return Ok(()) };
    if !template.index("enabled").truthy() {
        return Ok(());
    }
    let user_id = invoice.fetch("user_id").await?;
    let preferences = runtime
        .select(
            "select * from notification_preferences where user_id = ? and notification_template_id = ? limit 1".to_owned(),
            vec![user_id.clone(), template.index("id")],
        )
        .await?;
    let preference = preferences.first();
    if enabled_for(template, "mail_enabled", preference) && !config("settings.mail_disable", Value::Null).await?.truthy() {
        return Err(unsupported("mail notifications"));
    }
    if !enabled_for(template, "in_app_enabled", preference) {
        return Ok(());
    }
    let url = template.index("in_app_url");
    let mut data = php_rt::arr![
        "user_id" => user_id,
        "title" => blade_render(&template.index("in_app_title").to_php_string(), invoice).await?,
        "body" => blade_render(&template.index("in_app_body").to_php_string(), invoice).await?,
        "show_in_app" => true,
        "show_as_push" => true,
    ];
    if !url.is_null() {
        *data.index_mut("url")? = Value::Str(blade_render(&url.to_php_string(), invoice).await?);
    }
    host::static_call("App\\Models\\Notification", "create", vec![data]).await?;
    Ok(())
}

async fn credit_item(invoice: &Value, item: &Value) -> Result<()> {
    let user_id = invoice.fetch("user_id").await?;
    let currency = invoice.fetch("currency_code").await?;
    let existing = host::static_call("App\\Models\\Credit", "where", vec![Value::from("user_id"), user_id.clone()])
        .await?
        .call("where", vec![Value::from("currency_code"), currency.clone()])
        .await?
        .call("first", vec![])
        .await?;
    if existing.is_null() {
        host::static_call(
            "App\\Models\\Credit",
            "create",
            vec![php_rt::arr!["user_id" => user_id, "currency_code" => currency, "amount" => item.index("price")]],
        )
        .await?;
    } else {
        existing.call("increment", vec![Value::from("amount"), item.index("price")]).await?;
    }
    Ok(())
}

pub struct View {
    name: String,
    data: std::sync::Mutex<php_rt::Array>,
}

impl Object for View {
    fn class(&self) -> &str {
        "Illuminate\\View\\View"
    }

    fn call<'a>(&'a self, method: &'a str, args: Vec<Value>) -> BoxFuture<'a, Result<Value>> {
        Box::pin(async move {
            match method.to_ascii_lowercase().as_str() {
                "name" | "getname" => Ok(Value::Str(self.name.clone())),
                "getdata" => Ok(Value::from(self.data.lock().expect("view").clone())),
                "with" => {
                    self.data.lock().expect("view").insert(arg(&args, 0), arg(&args, 1));
                    Ok(Value::Null)
                }
                _ => Err(php_rt::Error::of(
                    "BadMethodCallException",
                    format!("Method Illuminate\\View\\View::{method} does not exist."),
                )),
            }
        })
    }
}

pub struct JsonResponse {
    data: Value,
    status: i64,
}

impl Object for JsonResponse {
    fn class(&self) -> &str {
        "Illuminate\\Http\\JsonResponse"
    }

    fn call<'a>(&'a self, method: &'a str, _args: Vec<Value>) -> BoxFuture<'a, Result<Value>> {
        Box::pin(async move {
            match method.to_ascii_lowercase().as_str() {
                "getstatuscode" => Ok(Value::Int(self.status)),
                "getcontent" => php_rt::builtins::json_encode(&[self.data.clone()]),
                "getdata" => Ok(self.data.clone()),
                _ => Err(php_rt::Error::of(
                    "BadMethodCallException",
                    format!("Method Illuminate\\Http\\JsonResponse::{method} does not exist."),
                )),
            }
        })
    }
}

pub struct ResponseFactory;

impl Object for ResponseFactory {
    fn class(&self) -> &str {
        "Illuminate\\Routing\\ResponseFactory"
    }

    fn call<'a>(&'a self, method: &'a str, args: Vec<Value>) -> BoxFuture<'a, Result<Value>> {
        Box::pin(async move {
            match method.to_ascii_lowercase().as_str() {
                "json" => {
                    let status = if args.len() > 1 { arg(&args, 1).to_int() } else { 200 };
                    Ok(Value::Object(ObjectRef(Arc::new(JsonResponse { data: arg(&args, 0), status }))))
                }
                _ => Err(php_rt::Error::of(
                    "BadMethodCallException",
                    format!("Method Illuminate\\Routing\\ResponseFactory::{method} does not exist."),
                )),
            }
        })
    }
}

pub struct RedirectResponse {
    target: String,
}

impl Object for RedirectResponse {
    fn class(&self) -> &str {
        "Illuminate\\Http\\RedirectResponse"
    }

    fn call<'a>(&'a self, method: &'a str, _args: Vec<Value>) -> BoxFuture<'a, Result<Value>> {
        Box::pin(async move {
            match method.to_ascii_lowercase().as_str() {
                "with" | "witherrors" | "withinput" => Ok(Value::Object(ObjectRef(Arc::new(RedirectResponse { target: self.target.clone() })))),
                "gettargeturl" => Ok(Value::Str(self.target.clone())),
                "getstatuscode" => Ok(Value::Int(302)),
                _ => Err(php_rt::Error::of(
                    "BadMethodCallException",
                    format!("Method Illuminate\\Http\\RedirectResponse::{method} does not exist."),
                )),
            }
        })
    }
}

pub struct Redirector;

impl Object for Redirector {
    fn class(&self) -> &str {
        "Illuminate\\Routing\\Redirector"
    }

    fn call<'a>(&'a self, method: &'a str, args: Vec<Value>) -> BoxFuture<'a, Result<Value>> {
        Box::pin(async move {
            let target = match method.to_ascii_lowercase().as_str() {
                "route" => host::function("route", vec![arg(&args, 0), arg(&args, 1)]).await?.to_php_string(),
                "to" | "away" => host::function("url", vec![arg(&args, 0)]).await?.to_php_string(),
                _ => {
                    return Err(php_rt::Error::of(
                        "BadMethodCallException",
                        format!("Method Illuminate\\Routing\\Redirector::{method} does not exist."),
                    ));
                }
            };
            Ok(Value::Object(ObjectRef(Arc::new(RedirectResponse { target }))))
        })
    }
}

pub async fn function(name: &str, args: Vec<Value>) -> Option<Result<Value>> {
    match name {
        "view" => {
            let data = match arg(&args, 1) {
                Value::Array(a) => (*a).clone(),
                _ => php_rt::Array::new(),
            };
            Some(Ok(Value::Object(ObjectRef(Arc::new(View { name: arg(&args, 0).to_php_string(), data: std::sync::Mutex::new(data) })))))
        }
        "response" => Some(Ok(Value::Object(ObjectRef(Arc::new(ResponseFactory))))),
        "redirect" => {
            touch_session();
            if args.is_empty() {
                return Some(Ok(Value::Object(ObjectRef(Arc::new(Redirector)))));
            }
            Some(host::function("url", vec![arg(&args, 0)]).await.map(|target| {
                Value::Object(ObjectRef(Arc::new(RedirectResponse { target: target.to_php_string() })))
            }))
        }
        "http_response_code" => Some(Ok(Value::Bool(true))),
        _ => None,
    }
}

async fn route_facade(method: &str, args: &[Value]) -> Option<Result<Value>> {
    match method.to_ascii_lowercase().as_str() {
        "has" => Some(match crate::runtime::runtime() {
            Ok(runtime) => runtime
                .function("__route_has", vec![arg(args, 0)])
                .await
                .unwrap_or_else(|| Ok(Value::Bool(false))),
            Err(e) => Err(e),
        }),
        "getroutes" => Some(Ok(Value::Object(ObjectRef(Arc::new(Opaque { class: "Illuminate\\Routing\\RouteCollection".into() }))))),
        _ => None,
    }
}

pub struct Fluent {
    class: String,
}

impl Object for Fluent {
    fn class(&self) -> &str {
        &self.class
    }

    fn call<'a>(&'a self, _method: &'a str, _args: Vec<Value>) -> BoxFuture<'a, Result<Value>> {
        Box::pin(async move { Ok(Value::Object(ObjectRef(Arc::new(Fluent { class: self.class.clone() })))) })
    }
}

static AUTH_USER: std::sync::Mutex<Option<Value>> = std::sync::Mutex::new(None);

static SESSION_STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn touch_session() {
    if !SESSION_STARTED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        laravel_rt::random_bytes(42);
    }
}

pub fn set_auth_user(user: Option<Value>) {
    if user.is_some() {
        touch_session();
    }
    *AUTH_USER.lock().expect("auth") = user;
}

async fn auth_facade(method: &str) -> Option<Result<Value>> {
    let user = AUTH_USER.lock().expect("auth").clone();
    match method.to_ascii_lowercase().as_str() {
        "user" => Some(Ok(user.unwrap_or_default())),
        "id" => Some(match user {
            Some(user) => user.fetch("id").await,
            None => Ok(Value::Null),
        }),
        "check" => Some(Ok(Value::Bool(user.is_some()))),
        "guest" => Some(Ok(Value::Bool(user.is_none()))),
        _ => None,
    }
}
