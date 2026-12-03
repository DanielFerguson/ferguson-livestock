use laravel::http::Redirect;
use laravel::inertia;

use crate::models::Subscriber;
use crate::sms::quiet_hours::QuietHours;
use crate::workflows::SignUpConfirmationWorkflow;

pub async fn store(subscriber: Subscriber) -> laravel::Result<Redirect> {
    let queued = SignUpConfirmationWorkflow::queue_if_needed(&subscriber).await?;

    if queued {
        let msg = if QuietHours::contains(laravel::now().timestamp()) {
            "Confirmation text queued for 8am"
        } else {
            "Confirmation text on its way"
        };
        inertia::flash("toast", msg)?;
    } else {
        inertia::flash("toast", "They’ve opted out or already have a confirmation text.")?;
    }

    Ok(Redirect::back())
}

pub mod bulk {
    use laravel::http::Redirect;
    use laravel::inertia;
    use laravel::prelude::*;

    use crate::models::Subscriber;
    use crate::sms::quiet_hours::QuietHours;
    use crate::workflows::SignUpConfirmationWorkflow;

    #[laravel::input]
    #[validate(authenticated)]
    pub struct BulkSendConfirmationRequest {
        #[validate(required)]
        pub subscriber_ids: Vec<i64>,
    }

    pub async fn store(Valid(input): Valid<BulkSendConfirmationRequest>) -> laravel::Result<Redirect> {
        let subscribers = Subscriber::query()
            .filter(Subscriber::id.is_in(&input.subscriber_ids))
            .get()
            .await?;

        let mut queued = 0usize;
        for sub in &subscribers {
            if SignUpConfirmationWorkflow::queue_if_needed(sub).await? {
                queued += 1;
            }
        }

        if queued == 0 {
            inertia::flash("toast_error", "Nobody selected can have a confirmation text")?;
            return Ok(Redirect::back());
        }

        let noun = if queued == 1 { "text" } else { "texts" };
        let msg = if QuietHours::contains(laravel::now().timestamp()) {
            format!("{queued} confirmation {noun} queued for 8am")
        } else {
            let pronoun = if queued == 1 { "its" } else { "their" };
            format!("{queued} confirmation {noun} on {pronoun} way")
        };
        inertia::flash("toast", msg)?;

        Ok(Redirect::back())
    }
}
