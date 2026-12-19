use laravel::http::middleware::PreventRequestForgery;
use laravel::auth::Authenticate;
use laravel::prelude::*;

use crate::http::handlers::{closures, probes, social_logins, ticket_attachments, updates};

pub fn routes(route: &mut Router) {
    route.get("/oauth/{provider}", social_logins::redirect);
    route.get("/oauth/{provider}/callback", social_logins::handle);
    route.get("/email/verify/{id}/{hash}", closures::get_email_verify);
    route.post("/admin/updates/run", updates::show)
        .without_middleware::<PreventRequestForgery>();
    route.get("/tickets/attachments/{attachment}", ticket_attachments::download);
    route.get("/probe/counter", probes::counter);
    route.get("/probe/form", probes::form);
    route.get("/probe/host", probes::host);
    route.get("/probe/pager", probes::pager);
    route.get("/probe/record", probes::record);
    route.get("/probe/synths", probes::synths);
    route.get("/probe/memo", probes::memo);
    route.get("/probe/upload", probes::upload);
    route.get("/probe/download", probes::download);
    route.get("/probe/widgets", probes::widgets).middleware(Authenticate);
    route.get("/login", probes::login);
    route.get("/account", probes::account).middleware(Authenticate);
    route.get("/invoices", probes::invoices).middleware(Authenticate);

    crate::livewire::routes(route);

    route
        .fallback(crate::http::front_door::forward)
        .without_middleware::<PreventRequestForgery>();
}
