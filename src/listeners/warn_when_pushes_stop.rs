use laravel::cache;
use laravel::event::{Event, listener};
use laravel::prelude::*;

use crate::events::PushNotificationFailed;
use crate::mail::in_house;
use crate::mail::pushes_stopped::PushesStoppedMail;
use crate::models::{PushSubscription, User};
use crate::services::web_push::PushDeliveryError;

const PUSHES_STOPPED_CACHE_KEY: &str = "pushes-stopped-emailed";

#[listener]
pub async fn warn_when_pushes_stop(event: Event<PushNotificationFailed>) -> laravel::Result<()> {
    if !event.expired {
        let status = event
            .status
            .map(|code| code.to_string())
            .unwrap_or_else(|| "no response".to_owned());

        laravel::report(PushDeliveryError(format!(
            "A push to the admin’s phone failed ({status}): {}",
            event.reason
        )));

        return Ok(());
    }

    let Some(owner) = User::find(event.user_id).await? else {
        return Ok(());
    };

    if PushSubscription::count_for_user(&owner).await? == 0
        && cache::add(PUSHES_STOPPED_CACHE_KEY, true, 1.day()).await?
        && let Err(err) = in_house::to(&owner.email).queue(PushesStoppedMail::default()).await
    {
        laravel::report(err);
    }

    Ok(())
}
