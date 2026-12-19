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

pub async fn account(request: Request) -> laravel::Result<Response> {
    page::<paymenter::Account>(request, "paymenter.layout").await
}

pub async fn widgets(request: Request) -> laravel::Result<Response> {
    page::<probes::Widgets>(request, "probe.layout").await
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
