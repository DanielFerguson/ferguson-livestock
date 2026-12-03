use laravel::http::Redirect;
use laravel::inertia;

use crate::models::Subscriber;

pub async fn store(mut subscriber: Subscriber) -> laravel::Result<Redirect> {
    subscriber.opt_out().await?;
    inertia::flash("toast", "Opted out")?;

    Ok(Redirect::back())
}
