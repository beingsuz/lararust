use laravel::model::update;
use laravel::prelude::*;
use laravel::validation::Validate;
use laravel::view::View;
use livewire::Cx;
use serde_json::json;

use crate::models::User;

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

async fn current_user(cx: &Cx<'_>) -> laravel::Result<User> {
    cx.request().user::<User>().await?.or_abort(401)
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
