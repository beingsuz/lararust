use laravel::db::{self, col};
use laravel::model::{create, update};
use laravel::time::Timestamp;
use laravel::prelude::*;
use laravel::validation::Validate;
use laravel::view::View;
use livewire::{Cx, Links, Paginators};
use serde::Serialize;
use serde_json::json;

use crate::models::{Invoice, User, UserSession};

const PER_PAGE: u64 = 10;

fn notify(cx: &mut Cx<'_>, message: &str, kind: &str) {
    cx.dispatch("notify", (json!({"message": message, "type": kind}),));
}

fn livewire_url(cx: &Cx<'_>) -> String {
    let request = cx.request();
    match request.header("referer") {
        Some(referer) if !cx.is_mounting() => referer.to_owned(),
        _ => request.full_url(),
    }
}

fn breadcrumb(cx: &Cx<'_>, path: &str, name: &'static str) -> Option<&'static str> {
    (livewire_url(cx) == laravel::url::to(path)).then_some(name)
}

pub async fn base_boot(cx: &mut Cx<'_>) -> laravel::Result<()> {
    let session = cx.request().session()?;
    if let Some(notification) = session.get::<serde_json::Value>("notification") {
        session.forget("notification");
        let message = notification["message"].as_str().unwrap_or_default().to_owned();
        let kind = notification["type"].as_str().unwrap_or("success").to_owned();
        notify(cx, &message, &kind);
    }
    Ok(())
}

fn notify_after_redirect(cx: &Cx<'_>, message: &str, kind: &str) -> laravel::Result<()> {
    cx.request().session()?.put("notification", json!({"message": message, "type": kind}));
    Ok(())
}

async fn current_user(cx: &Cx<'_>) -> laravel::Result<User> {
    cx.request().user::<User>().await?.or_abort(401)
}

#[derive(Default, livewire::State, Validate)]
#[livewire(name = "auth.login")]
pub struct Login {
    #[validate(required, email)]
    pub email: String,
    #[validate(required)]
    pub password: String,
    pub remember: bool,
    pub captcha: String,
}

#[livewire::component]
impl Login {
    async fn boot(&mut self, cx: &mut Cx<'_>) -> laravel::Result<()> {
        base_boot(cx).await
    }

    pub async fn submit(&mut self, cx: &mut Cx<'_>) -> laravel::Result<()> {
        cx.validate(&*self).await?;
        let user = User::query().filter(User::email.eq(&self.email)).first().await?;
        let Some(user) = user.filter(|_| true) else {
            cx.add_error("email", "These credentials do not match our records.");
            return Ok(());
        };
        if !laravel::hash::check(&self.password, &user.password).await {
            cx.add_error("email", "These credentials do not match our records.");
            return Ok(());
        }
        let session = cx.request().session()?;
        if user.tfa_secret.is_some() {
            session.put("2fa", json!({"user_id": user.id, "remember": self.remember}));
            cx.navigate(laravel::url::to("/2fa"));
            return Ok(());
        }
        let request = cx.request();
        let user_session = create!(UserSession {
            ulid: laravel::str::ulid(),
            user: &user,
            ip_address: Some(request.ip()),
            user_agent: request.header("user-agent").map(|agent| agent.chars().take(512).collect::<String>()),
            last_activity: laravel::now(),
        })
        .await?;
        cx.auth::<User>().await?.login(&user).remember(self.remember).await?;
        let session = cx.request().session()?;
        session.put("user_session", user_session.ulid.to_string());
        let intended = session.pull::<String>("url.intended").unwrap_or_else(|| laravel::url::to("/dashboard"));
        if intended.starts_with(&laravel::url::to("/admin")) {
            cx.redirect(intended);
        } else {
            cx.navigate(intended);
        }
        Ok(())
    }

    fn render(&self) -> View {
        view("paymenter.login", ())
    }
}

#[derive(Default, livewire::State, Validate)]
#[livewire(name = "client.account")]
pub struct Account {
    #[validate(required, max_length(255))]
    pub first_name: String,
    #[validate(required, max_length(255))]
    pub last_name: String,
    #[validate(required, email, max_length(255))]
    pub email: String,
}

#[livewire::component]
impl Account {
    async fn boot(&mut self, cx: &mut Cx<'_>) -> laravel::Result<()> {
        base_boot(cx).await?;
        current_user(cx).await?;
        Ok(())
    }

    async fn mount(&mut self, cx: &mut Cx<'_>) -> laravel::Result<()> {
        let user = current_user(cx).await?;
        self.first_name = user.first_name.unwrap_or_default();
        self.last_name = user.last_name.unwrap_or_default();
        self.email = user.email;
        Ok(())
    }

    pub async fn submit(&mut self, cx: &mut Cx<'_>) -> laravel::Result<()> {
        cx.validate(&*self).await?;
        let mut user = current_user(cx).await?;
        let taken = User::query().filter(User::email.eq(&self.email)).filter(User::id.ne(user.id)).exists().await?;
        if taken {
            laravel::validation::invalid!(email => "The email has already been taken.");
        }
        let email_changed = user.email != self.email;
        let verified = if email_changed { None } else { user.email_verified_at };
        update!(user {
            first_name: Some(self.first_name.clone()),
            last_name: Some(self.last_name.clone()),
            email: self.email.clone(),
            email_verified_at: verified,
        })
        .await?;
        notify(cx, "Account updated successfully.", "success");
        Ok(())
    }

    fn render(&self, cx: &mut Cx<'_>) -> View {
        view("paymenter.account", data! { breadcrumb => breadcrumb(cx, "/account", "Account") })
    }
}

#[derive(Serialize)]
struct InvoiceRow {
    number: String,
    status: String,
    total: String,
    date: String,
    items: Vec<String>,
}

fn money(amount: f64) -> String {
    let cents = (amount * 100.0).round() as i64;
    let whole = (cents / 100).to_string();
    let mut grouped = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(c);
    }
    format!("${grouped}.{:02}", cents % 100)
}

#[derive(Default, livewire::State)]
#[livewire(name = "invoices")]
pub struct InvoicesIndex {
    #[livewire(pagination)]
    pub paginators: Paginators,
}

#[livewire::component]
impl InvoicesIndex {
    async fn boot(&mut self, cx: &mut Cx<'_>) -> laravel::Result<()> {
        base_boot(cx).await?;
        current_user(cx).await?;
        Ok(())
    }

    async fn render(&mut self, cx: &mut Cx<'_>) -> laravel::Result<View> {
        let user = current_user(cx).await?;
        let page = self.paginators.init("page");
        let invoices = Invoice::query()
            .filter(Invoice::user_id.eq(user.id))
            .order_by(Invoice::id.desc())
            .paginate(PER_PAGE)
            .page(page)
            .await?;
        let links = Links::new(invoices.current_page(), invoices.per_page(), invoices.total());
        let mut rows = Vec::with_capacity(invoices.items().len());
        for invoice in invoices.items() {
            let items = invoice.items().get().await?;
            let date = invoice.created_at.map(|t| t.format("%d %b %Y").to_string()).unwrap_or_default();
            rows.push(InvoiceRow {
                number: invoice.number.clone().unwrap_or_default(),
                status: invoice.status.clone(),
                total: money(invoice.total().await?),
                date,
                items: items.iter().map(|item| item.description.clone().unwrap_or_default()).collect(),
            });
        }
        let breadcrumb = breadcrumb(cx, "/invoices", "Invoices");
        Ok(view("paymenter.invoices", data! { invoices => rows, links, breadcrumb }))
    }
}

const TOKEN_LIFETIME_SECONDS: i64 = 60 * 60;

#[derive(db::FromRow)]
struct ResetToken {
    token: String,
    created_at: Option<Timestamp>,
}

async fn token_exists(email: &str, token: &str) -> laravel::Result<bool> {
    let row: Option<ResetToken> = db::table("password_reset_tokens").filter(col("email").eq(email)).first().await?;
    let Some(row) = row else {
        return Ok(false);
    };
    let fresh = row
        .created_at
        .is_some_and(|created| created.as_second() + TOKEN_LIFETIME_SECONDS > laravel::now().timestamp().as_second());
    Ok(fresh && laravel::hash::check(token, &row.token).await)
}

#[derive(Default, livewire::State, Validate)]
#[livewire(name = "auth.password.reset")]
pub struct PasswordReset {
    pub token: String,
    #[livewire(url, locked)]
    pub email: String,
    #[validate(required, min_length(8), confirmed)]
    pub password: String,
    #[validate(required)]
    pub password_confirmation: String,
    pub captcha: String,
}

#[livewire::component]
impl PasswordReset {
    async fn boot(&mut self, cx: &mut Cx<'_>) -> laravel::Result<()> {
        base_boot(cx).await
    }

    async fn mount(&mut self, cx: &mut Cx<'_>) -> laravel::Result<()> {
        let has_email = form_urlencoded::parse(cx.request().uri().query().unwrap_or_default().as_bytes()).any(|(k, _)| k == "email");
        if self.token.is_empty() || !has_email {
            return Err(laravel::abort(404));
        }
        let user = User::query().filter(User::email.eq(&self.email)).first().await?;
        if user.is_none() || !token_exists(&self.email, &self.token).await? {
            notify_after_redirect(cx, "This password reset token is invalid.", "error")?;
            cx.navigate(laravel::url::to("/password/request"));
        }
        Ok(())
    }

    pub async fn submit(&mut self, cx: &mut Cx<'_>) -> laravel::Result<()> {
        cx.validate(&*self).await?;
        let user = User::query().filter(User::email.eq(&self.email)).first().await?;
        let Some(mut user) = user else {
            notify(cx, "We can't find a user with that email address.", "error");
            return Ok(());
        };
        if !token_exists(&self.email, &self.token).await? {
            notify(cx, "This password reset token is invalid.", "error");
            return Ok(());
        }
        update!(user { password: self.password.as_str() }).await?;
        UserSession::query().filter(UserSession::user_id.eq(user.id)).delete().await?;
        db::table("password_reset_tokens").filter(col("email").eq(&self.email)).delete().await?;
        cx.redirect(laravel::url::to("/login"));
        Ok(())
    }

    fn render(&self) -> View {
        view("paymenter.reset", ())
    }
}
