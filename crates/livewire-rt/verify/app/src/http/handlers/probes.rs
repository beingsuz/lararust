use laravel::prelude::*;

use crate::components::{download, memo, page, paymenter, probes, synths, upload};

pub async fn counter(request: Request) -> laravel::Result<Response> {
    page::<probes::Counter>(request, "probe.layout").await
}

pub async fn form(request: Request) -> laravel::Result<Response> {
    page::<probes::Form>(request, "probe.layout").await
}

pub async fn host(request: Request) -> laravel::Result<Response> {
    page::<probes::Host>(request, "probe.layout").await
}

pub async fn pager(request: Request) -> laravel::Result<Response> {
    page::<probes::Pager>(request, "probe.layout").await
}

async fn guest(request: &Request) -> laravel::Result<Option<Response>> {
    let user: Option<crate::models::User> = request.user().await?;
    Ok(user.map(|_| Redirect::to(laravel::url::to("/dashboard")).into_response()))
}

#[laravel::auth::page(login)]
pub async fn login(request: Request) -> laravel::Result<Response> {
    if let Some(redirect) = guest(&request).await? {
        return Ok(redirect);
    }
    page::<paymenter::Login>(request, "paymenter.layout").await
}

pub async fn account(request: Request) -> laravel::Result<Response> {
    page::<paymenter::Account>(request, "paymenter.layout").await
}

pub async fn invoices(request: Request) -> laravel::Result<Response> {
    page::<paymenter::InvoicesIndex>(request, "paymenter.layout").await
}

pub async fn password_reset(Params(token): Params<String>, request: Request) -> laravel::Result<Response> {
    if let Some(redirect) = guest(&request).await? {
        return Ok(redirect);
    }
    let component = paymenter::PasswordReset { token, ..Default::default() };
    let mounted = livewire::page::<paymenter::PasswordReset, crate::components::Components>(request, component).await?;
    if let Some(url) = mounted.redirect.clone() {
        return Ok(Redirect::to(url).into_response());
    }
    Ok(view("paymenter.layout", ()).with_html("slot", mounted.html()).into_response())
}

pub async fn record(request: Request) -> laravel::Result<Response> {
    page::<probes::Record>(request, "probe.layout").await
}

pub async fn synths(request: Request) -> laravel::Result<Response> {
    page::<synths::Synths>(request, "probe.layout").await
}

pub async fn memo(request: Request) -> laravel::Result<Response> {
    page::<memo::Memo>(request, "probe.layout").await
}

pub async fn upload(request: Request) -> laravel::Result<Response> {
    page::<upload::Upload>(request, "probe.layout").await
}

pub async fn download(request: Request) -> laravel::Result<Response> {
    page::<download::Download>(request, "probe.layout").await
}
