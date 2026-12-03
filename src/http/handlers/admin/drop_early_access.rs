use laravel::http::Redirect;
use laravel::inertia;
use laravel::prelude::*;

use crate::actions::drops::{
    disable_early_access as disable_drop_early_access, enable_early_access as enable_drop_early_access,
};
use crate::http::handlers::admin::drops;
use crate::models::Drop;

#[laravel::input]
#[validate(authenticated)]
pub struct EarlyAccessBody {
    #[serde(default)]
    pub new_link: bool,
}

pub async fn store(mut drop: Drop, Valid(body): Valid<EarlyAccessBody>) -> laravel::Result<Redirect> {
    match enable_drop_early_access(&mut drop, body.new_link).await {
        Ok(_) => {
            let msg = if body.new_link {
                "New link made. Copy it below."
            } else {
                "Early access is on. Copy the link below."
            };
            inertia::flash("toast", msg)?;
        }
        Err(err) => {
            inertia::flash("toast_error", err.to_string())?;
        }
    }

    Ok(redirect!(drops::edit, &drop))
}

pub async fn destroy(mut drop: Drop) -> laravel::Result<Redirect> {
    match disable_drop_early_access(&mut drop).await {
        Ok(_) => {
            inertia::flash("toast", "Early access is off.")?;
        }
        Err(err) => {
            inertia::flash("toast_error", err.to_string())?;
        }
    }

    Ok(redirect!(drops::edit, &drop))
}
