use laravel::http::Redirect;
use laravel::inertia;

use crate::actions::drops::close_now as close_drop_now;
use crate::models::Drop;

pub async fn store(mut drop: Drop) -> laravel::Result<Redirect> {
    close_drop_now(&mut drop).await?;
    inertia::flash("toast", "The drop is closed")?;

    Ok(Redirect::back())
}
