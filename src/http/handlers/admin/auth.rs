use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use laravel::auth::{Auth, Authenticated};
use laravel::http::{Json, Redirect, Request, Response};
use laravel::inertia::{self, Inertia, Page, props};
use laravel::model::update;
use laravel::prelude::*;
use laravel::rate_limit::{self, Limit};
use laravel::validation::{ValidRequest, invalid};
use serde::{Deserialize, Serialize};
use url::Url;
use webauthn_rs::prelude::{Passkey, PasskeyAuthentication, PublicKeyCredential, Webauthn, WebauthnBuilder};

use crate::config::shop;
use crate::http::middleware::require_passkey::PASSKEY_VERIFIED_SESSION_KEY;
use crate::models::{User, WebauthnCredential};

const LOGIN_AUTH_STATE_SESSION_KEY: &str = "webauthn.login_auth_state";
const CHALLENGE_AUTH_STATE_SESSION_KEY: &str = "webauthn.challenge_auth_state";

#[derive(Clone, Debug, Serialize, Deserialize)]
struct StoredAuthState {
    user_id: i64,
    state: PasskeyAuthentication,
}

#[laravel::input]
#[validate(anyone)]
pub struct LoginInput {
    #[transform(lowercase)]
    #[validate(required, email)]
    pub email: String,
    #[validate(required)]
    pub password: laravel::hash::Password,
}

#[laravel::input]
#[validate(anyone)]
pub struct PasskeyLoginOptionsInput {
    #[transform(lowercase)]
    pub email: Option<String>,
}

#[laravel::input]
#[validate(anyone)]
pub struct RecoveryCodeInput {
    #[validate(required)]
    pub code: String,
}

pub async fn show_login(request: Request) -> laravel::Result<Page> {
    let admin = User::admin().await?;
    let has_passkeys = match admin.as_ref() {
        Some(user) => {
            WebauthnCredential::query()
                .filter(WebauthnCredential::user_id.eq(user.id))
                .exists()
                .await?
        }
        None => false,
    };

    let default_email = laravel::config()
        .section::<shop::ShopConfig>()
        .admin_email
        .clone()
        .unwrap_or_default();

    let status = request.session().ok().and_then(|s| s.get::<String>("status"));

    Ok(inertia::render(
        "admin/Auth/Login",
        props! {
            hasPasskeys => has_passkeys,
            defaultEmail => default_email,
            status => status,
        },
    ))
}

pub async fn login(auth: Auth<User>, input: ValidRequest<LoginInput>) -> laravel::Result<Redirect> {
    let limit = Limit::per_minute(5);
    let key = format!("admin-login:{}|{}", input.email, input.request().ip());
    rate_limit::check(&key, limit).await??;

    let Some(user) = auth.validate(&input.email, &input.password).await? else {
        rate_limit::hit(&key, limit).await?;
        invalid!(email => "These credentials do not match our records.");
    };

    if !user.can_access_admin() {
        rate_limit::hit(&key, limit).await?;
        invalid!(email => "This account is not authorized to access the admin panel.");
    }

    rate_limit::clear(&key).await?;

    auth.login(&user).remember(true).await?;

    let session = input.request().session()?;
    session.forget(PASSKEY_VERIFIED_SESSION_KEY);

    if laravel::config().app.env.is_local() {
        return Ok(Redirect::intended(crate::http::handlers::admin::dashboard::show, ()));
    }

    Ok(Redirect::to("/admin/auth/challenge"))
}

pub async fn passkey_login_options(input: ValidRequest<PasskeyLoginOptionsInput>) -> laravel::Result<Response> {
    let limit = Limit::per_minute(10);
    let key = format!("admin-passkey-login:{}", input.request().ip());
    rate_limit::check(&key, limit).await??;
    rate_limit::hit(&key, limit).await?;

    let user = if let Some(email) = input.email.as_deref().map(str::trim).filter(|e| !e.is_empty()) {
        if !laravel::config().section::<shop::ShopConfig>().is_admin_email(email) {
            return Ok(json_error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "No passkeys found for that account.",
            ));
        }
        User::query()
            .filter(laravel::db::raw!("lower(email) = {email}"))
            .first()
            .await?
    } else {
        User::admin().await?
    };

    let Some(user) = user.filter(User::can_access_admin) else {
        return Ok(json_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "No admin account is configured.",
        ));
    };

    let passkeys = load_user_passkeys(user.id).await?;
    if passkeys.is_empty() {
        return Ok(json_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "No passkeys are enrolled for this account yet.",
        ));
    }

    let webauthn = build_webauthn(input.request())?;
    let (rcr, auth_state) = webauthn
        .start_passkey_authentication(&passkeys)
        .map_err(|err| laravel::Error::msg(format!("Failed to start passkey authentication: {err}")))?;

    let session = input.request().session()?;
    session.put(
        LOGIN_AUTH_STATE_SESSION_KEY,
        StoredAuthState {
            user_id: user.id,
            state: auth_state,
        },
    );

    Ok(Json(rcr).into_response())
}

pub async fn passkey_login_verify(auth: Auth<User>, request: Request) -> laravel::Result<Response> {
    let limit = Limit::per_minute(10);
    let key = format!("admin-passkey-verify:{}", request.ip());
    rate_limit::check(&key, limit).await??;
    rate_limit::hit(&key, limit).await?;

    let Ok(credential) =
        serde_json::from_slice::<PublicKeyCredential>(request.content().map(AsRef::as_ref).unwrap_or(&[]))
    else {
        return Ok(json_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Invalid passkey credential.",
        ));
    };
    let session = request.session()?.clone();

    let Some(stored) = session.pull::<StoredAuthState>(LOGIN_AUTH_STATE_SESSION_KEY) else {
        return Ok(json_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Passkey challenge expired. Please try again.",
        ));
    };

    let Some(user) = User::find(stored.user_id).await? else {
        return Ok(json_error(StatusCode::UNPROCESSABLE_ENTITY, "Admin user not found."));
    };

    if !user.can_access_admin() {
        return Ok(json_error(
            StatusCode::FORBIDDEN,
            "You are not authorized to access the admin panel.",
        ));
    }

    let webauthn = build_webauthn(&request)?;
    let auth_result = match webauthn.finish_passkey_authentication(&credential, &stored.state) {
        Ok(res) => res,
        Err(_) => {
            return Ok(json_error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "Passkey verification failed. Please try again.",
            ));
        }
    };

    update_used_credential(user.id, &auth_result).await?;

    auth.login(&user).remember(true).await?;
    session.put(PASSKEY_VERIFIED_SESSION_KEY, laravel::now().timestamp().as_second());
    rate_limit::clear(&key).await?;

    Ok(Json(serde_json::json!({ "redirect": "/admin" })).into_response())
}

pub async fn show_challenge(Authenticated(user): Authenticated<User>, request: Request) -> laravel::Result<Response> {
    if laravel::config().app.env.is_local()
        || request
            .session()
            .ok()
            .and_then(|s| s.get::<i64>(PASSKEY_VERIFIED_SESSION_KEY))
            .is_some()
    {
        return Ok(Redirect::to("/admin").into_response());
    }

    let has_passkeys = WebauthnCredential::query()
        .filter(WebauthnCredential::user_id.eq(user.id))
        .exists()
        .await?;
    let has_recovery_codes = remaining_recovery_codes_count(&user) > 0;

    Ok(inertia::render(
        "admin/Auth/Challenge",
        props! {
            hasPasskeys => has_passkeys,
            hasRecoveryCodes => has_recovery_codes,
        },
    )
    .into_response())
}

pub async fn challenge_options(
    Authenticated(user): Authenticated<User>,
    request: Request,
) -> laravel::Result<Response> {
    let passkeys = load_user_passkeys(user.id).await?;
    if passkeys.is_empty() {
        return Ok(json_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "No passkeys are enrolled for this account. Use a recovery code instead.",
        ));
    }

    let webauthn = build_webauthn(&request)?;
    let (rcr, auth_state) = webauthn
        .start_passkey_authentication(&passkeys)
        .map_err(|err| laravel::Error::msg(format!("Failed to start passkey challenge: {err}")))?;

    let session = request.session()?;
    session.put(
        CHALLENGE_AUTH_STATE_SESSION_KEY,
        StoredAuthState {
            user_id: user.id,
            state: auth_state,
        },
    );

    Ok(Json(rcr).into_response())
}

pub async fn challenge_verify(Authenticated(user): Authenticated<User>, request: Request) -> laravel::Result<Response> {
    let Ok(credential) =
        serde_json::from_slice::<PublicKeyCredential>(request.content().map(AsRef::as_ref).unwrap_or(&[]))
    else {
        return Ok(json_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Invalid passkey credential.",
        ));
    };
    let session = request.session()?.clone();

    let Some(stored) = session.pull::<StoredAuthState>(CHALLENGE_AUTH_STATE_SESSION_KEY) else {
        return Ok(json_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Passkey challenge expired. Please try again.",
        ));
    };

    if stored.user_id != user.id {
        return Ok(json_error(StatusCode::FORBIDDEN, "Challenge mismatch."));
    }

    let webauthn = build_webauthn(&request)?;
    let auth_result = match webauthn.finish_passkey_authentication(&credential, &stored.state) {
        Ok(res) => res,
        Err(_) => {
            return Ok(json_error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "Passkey verification failed. Please try again.",
            ));
        }
    };

    update_used_credential(user.id, &auth_result).await?;
    session.put(PASSKEY_VERIFIED_SESSION_KEY, laravel::now().timestamp().as_second());

    Ok(Json(serde_json::json!({ "redirect": "/admin" })).into_response())
}

pub async fn verify_recovery_code(
    Authenticated(mut user): Authenticated<User>,
    input: ValidRequest<RecoveryCodeInput>,
) -> laravel::Result<Redirect> {
    let limit = Limit::per_minute(5);
    let key = format!("admin-recovery:{}|{}", user.id, input.request().ip());
    rate_limit::check(&key, limit).await??;

    if !user.verify_recovery_code(&input.code).await? {
        rate_limit::hit(&key, limit).await?;
        invalid!(code => "That recovery code is invalid or has already been used.");
    }

    rate_limit::clear(&key).await?;

    let session = input.request().session()?;
    session.put(PASSKEY_VERIFIED_SESSION_KEY, laravel::now().timestamp().as_second());

    inertia::flash("toast", "Signed in with a recovery code.")?;

    Ok(Redirect::to("/admin"))
}

pub async fn logout(auth: Auth<User>, inertia: Inertia, request: Request) -> laravel::Result<Redirect> {
    if let Ok(session) = request.session() {
        session.forget(PASSKEY_VERIFIED_SESSION_KEY);
    }

    auth.logout().await?;
    inertia.clear_history();

    Ok(Redirect::to("/admin/login"))
}

pub(crate) fn build_webauthn(request: &Request) -> laravel::Result<Webauthn> {
    let origin_str = request.origin();
    let origin = Url::parse(&origin_str)
        .or_else(|_| Url::parse(&laravel::config().app.url))
        .map_err(|err| laravel::Error::msg(format!("Invalid origin URL for WebAuthn: {err}")))?;

    let rp_id = origin.domain().unwrap_or("localhost");

    WebauthnBuilder::new(rp_id, &origin)
        .map_err(|err| laravel::Error::msg(format!("Invalid WebAuthn RP configuration: {err}")))?
        .rp_name(shop::NAME)
        .allow_any_port(true)
        .build()
        .map_err(|err| laravel::Error::msg(format!("Failed to build WebAuthn instance: {err}")))
}

pub(crate) fn remaining_recovery_codes_count(user: &User) -> usize {
    let Some(encrypted) = user.app_authentication_recovery_codes.as_deref() else {
        return 0;
    };

    serde_json::from_str::<Vec<String>>(encrypted)
        .map(|codes| codes.len())
        .unwrap_or(0)
}

async fn load_user_passkeys(user_id: i64) -> laravel::Result<Vec<Passkey>> {
    let rows = WebauthnCredential::query()
        .filter(WebauthnCredential::user_id.eq(user_id))
        .order_by(WebauthnCredential::id)
        .get()
        .await?;

    let mut passkeys = Vec::with_capacity(rows.len());
    for row in rows {
        if let Ok(pk) = row.passkey() {
            passkeys.push(pk);
        }
    }

    Ok(passkeys)
}

async fn update_used_credential(
    user_id: i64,
    auth_result: &webauthn_rs::prelude::AuthenticationResult,
) -> laravel::Result<()> {
    let cred_id = URL_SAFE_NO_PAD.encode(auth_result.cred_id().as_ref());
    let Some(mut record) = WebauthnCredential::query()
        .filter(WebauthnCredential::user_id.eq(user_id) & WebauthnCredential::credential_id.eq(&cred_id))
        .first()
        .await?
    else {
        return Ok(());
    };

    let mut next_passkey_json = record.passkey_json.clone();
    if auth_result.needs_update()
        && let Ok(mut passkey) = record.passkey()
        && passkey.update_credential(auth_result).is_some()
        && let Ok(serialized) = serde_json::to_value(&passkey)
    {
        next_passkey_json = serialized;
    }

    let now = laravel::now().timestamp();
    update!(record {
        passkey_json: next_passkey_json,
        last_used_at: Some(now),
    })
    .await?;

    Ok(())
}

pub async fn redirect_after_challenge() -> Redirect {
    Redirect::to("/admin")
}

fn json_error(status: StatusCode, message: &str) -> Response {
    (status, Json(serde_json::json!({ "message": message }))).into_response()
}
