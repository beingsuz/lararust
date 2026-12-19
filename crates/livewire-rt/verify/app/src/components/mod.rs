pub mod download;
pub mod guards;
pub mod memo;
pub mod paymenter;
pub mod probes;
pub mod synths;
pub mod upload;

use laravel::prelude::*;
use laravel::view::Html;
use livewire::Component;

livewire::components! {
    pub struct Components {
        probes::Counter,
        probes::Form,
        probes::Host,
        probes::Child,
        probes::Pager,
        probes::Record,
        synths::Synths,
        memo::Memo,
        upload::Upload,
        download::Download,
        paymenter::Login,
        paymenter::Account,
        paymenter::InvoicesIndex,
        probes::Widgets,
    }
}

pub async fn page<T: Component>(request: Request, layout: &str) -> laravel::Result<Response> {
    let mounted = livewire::page::<T, (crate::livewire::Components, Components)>(request, T::default()).await?;
    if let Some(url) = mounted.redirect.clone() {
        return Ok(Redirect::to(url).into_response());
    }
    let slot: Html = mounted.html();
    Ok(view(layout, ()).with_html("slot", slot).into_response())
}
