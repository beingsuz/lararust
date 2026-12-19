use laravel::prelude::*;
use livewire::OriginalRoute;

use crate::models::User;

pub async fn must_verify_email(request: Request, _route: OriginalRoute) -> laravel::Result<Option<Response>> {
    if !crate::settings::flag("mail_must_verify").await?.unwrap_or(false) {
        return Ok(None);
    }
    let user: Option<User> = request.user().await?;
    match user {
        Some(user) if user.email_verified_at.is_none() => Ok(Some(Redirect::to(laravel::url::to("/email/verify")).into_response())),
        _ => Ok(None),
    }
}
