use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use laravel::auth::Authenticated;
use laravel::http::{Json, Redirect, Request, Response};
use laravel::inertia::{self, Page, props};
use laravel::model::{create, update};
use laravel::prelude::*;
use rand::Rng;
use rand::distr::Alphanumeric;
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use webauthn_rs::prelude::{CredentialID, PasskeyRegistration, RegisterPublicKeyCredential};

use crate::config::shop;
use crate::http::handlers::admin::auth::{build_webauthn, remaining_recovery_codes_count};
use crate::models::{User, WebauthnCredential};

const REGISTRATION_STATE_SESSION_KEY: &str = "webauthn.registration_state";

#[derive(Clone, Debug, Serialize, Deserialize)]
struct StoredRegistrationState {
    user_id: i64,
    name: String,
    state: PasskeyRegistration,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PasskeyRow {
    pub id: i64,
    pub name: String,
    pub last_used_at: Option<String>,
    pub created_at: String,
}

#[laravel::input]
#[validate(authenticated)]
pub struct RegisterOptionsInput {
    #[validate(max_length(100))]
    pub name: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct RegisterVerifyPayload {
    pub name: Option<String>,
    pub credential: RegisterPublicKeyCredential,
}

pub async fn index(Authenticated(user): Authenticated<User>, request: Request) -> laravel::Result<Page> {
    let credentials = WebauthnCredential::query()
        .filter(WebauthnCredential::user_id.eq(user.id))
        .order_by(WebauthnCredential::created_at.desc())
        .order_by(WebauthnCredential::id.desc())
        .get()
        .await?;

    let passkeys: Vec<PasskeyRow> = credentials
        .iter()
        .map(|cred| PasskeyRow {
            id: cred.id,
            name: cred.name.clone(),
            last_used_at: cred.last_used_at.map(format_melbourne),
            created_at: format_melbourne(cred.created_at),
        })
        .collect();

    let recovery_codes_remaining = remaining_recovery_codes_count(&user);
    let can_delete_last_passkey = laravel::config().app.env.is_local() || passkeys.len() > 1;
    let new_recovery_codes = request
        .session()
        .ok()
        .and_then(|s| s.get::<Vec<String>>("new_recovery_codes"));

    Ok(inertia::render(
        "admin/Passkeys/Index",
        props! {
            passkeys => passkeys,
            recoveryCodesRemaining => recovery_codes_remaining,
            canDeleteLastPasskey => can_delete_last_passkey,
            newRecoveryCodes => new_recovery_codes,
        },
    ))
}

pub async fn register_options(
    Authenticated(user): Authenticated<User>,
    input: laravel::validation::ValidRequest<RegisterOptionsInput>,
) -> laravel::Result<Response> {
    let existing = WebauthnCredential::query()
        .filter(WebauthnCredential::user_id.eq(user.id))
        .get()
        .await?;

    let exclude: Vec<CredentialID> = existing
        .iter()
        .filter_map(|cred| cred.passkey().ok().map(|pk| pk.cred_id().clone()))
        .collect();

    let webauthn = build_webauthn(input.request())?;
    let user_uuid = Uuid::from_u128(user.id.unsigned_abs() as u128 + 1);
    let exclude_opt = (!exclude.is_empty()).then_some(exclude);

    let (ccr, reg_state) = webauthn
        .start_passkey_registration(user_uuid, &user.email, &user.name, exclude_opt)
        .map_err(|err| laravel::Error::msg(format!("Failed to start passkey registration: {err}")))?;

    let passkey_name = input
        .name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .unwrap_or("Passkey")
        .to_owned();

    let session = input.request().session()?;
    session.put(
        REGISTRATION_STATE_SESSION_KEY,
        StoredRegistrationState {
            user_id: user.id,
            name: passkey_name,
            state: reg_state,
        },
    );

    Ok(Json(ccr).into_response())
}

pub async fn register_verify(Authenticated(user): Authenticated<User>, request: Request) -> laravel::Result<Response> {
    let Ok(payload) =
        serde_json::from_slice::<RegisterVerifyPayload>(request.content().map(AsRef::as_ref).unwrap_or(&[]))
    else {
        return Ok(json_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Invalid passkey registration payload.",
        ));
    };
    let session = request.session()?.clone();

    let Some(stored) = session.pull::<StoredRegistrationState>(REGISTRATION_STATE_SESSION_KEY) else {
        return Ok(json_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Passkey registration session expired. Please try again.",
        ));
    };

    if stored.user_id != user.id {
        return Ok(json_error(StatusCode::FORBIDDEN, "Registration session mismatch."));
    }

    let webauthn = build_webauthn(&request)?;
    let passkey = match webauthn.finish_passkey_registration(&payload.credential, &stored.state) {
        Ok(pk) => pk,
        Err(_) => {
            return Ok(json_error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "Passkey registration failed. Please try again.",
            ));
        }
    };

    let cred_id = URL_SAFE_NO_PAD.encode(passkey.cred_id().as_ref());
    if WebauthnCredential::query()
        .filter(WebauthnCredential::credential_id.eq(&cred_id))
        .exists()
        .await?
    {
        return Ok(json_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "This passkey is already enrolled.",
        ));
    }

    let label = payload
        .name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .unwrap_or(&stored.name)
        .to_owned();

    let passkey_json = serde_json::to_value(&passkey)?;
    let saved = create!(WebauthnCredential {
        user_id: user.id,
        name: label,
        credential_id: cred_id,
        passkey_json,
    })
    .await?;

    inertia::flash("toast", format!("Passkey “{}” added.", saved.name))?;

    Ok(Json(serde_json::json!({
        "passkey": {
            "id": saved.id,
            "name": saved.name,
            "createdAt": format_melbourne(saved.created_at),
        }
    }))
    .into_response())
}

pub async fn destroy(
    Authenticated(user): Authenticated<User>,
    Params(credential_id): Params<i64>,
) -> laravel::Result<Redirect> {
    let credential = WebauthnCredential::query()
        .filter(WebauthnCredential::id.eq(credential_id) & WebauthnCredential::user_id.eq(user.id))
        .first()
        .await?
        .or_abort(404)?;

    let total = WebauthnCredential::query()
        .filter(WebauthnCredential::user_id.eq(user.id))
        .count()
        .await?;

    if !laravel::config().app.env.is_local() && total <= 1 {
        inertia::flash(
            "toast_error",
            "You can’t remove your last passkey outside local development. Add another passkey first.",
        )?;
        return Ok(Redirect::to("/admin/passkeys"));
    }

    let name = credential.name.clone();
    WebauthnCredential::query()
        .filter(WebauthnCredential::id.eq(credential.id))
        .delete()
        .await?;

    inertia::flash("toast", format!("Removed passkey “{name}”."))?;

    Ok(Redirect::to("/admin/passkeys"))
}

pub async fn regenerate_recovery(
    Authenticated(mut user): Authenticated<User>,
    request: Request,
) -> laravel::Result<Redirect> {
    let codes = generate_recovery_codes();
    let serialized = serde_json::to_string(&codes)?;
    update!(user {
        app_authentication_recovery_codes: Some(serialized),
    })
    .await?;

    request.session()?.flash("new_recovery_codes", &codes);
    inertia::flash(
        "toast",
        "New recovery codes generated. Save them now — they’re shown once.",
    )?;

    Ok(Redirect::to("/admin/passkeys"))
}

fn generate_recovery_codes() -> Vec<String> {
    let mut codes = Vec::with_capacity(8);
    let mut rng = rand::rng();

    for _ in 0..8 {
        let raw: String = (&mut rng)
            .sample_iter(&Alphanumeric)
            .take(8)
            .map(char::from)
            .collect::<String>()
            .to_ascii_uppercase();
        codes.push(format!("{}-{}", &raw[..4], &raw[4..]));
    }

    codes
}

fn json_error(status: StatusCode, message: &str) -> Response {
    (status, Json(serde_json::json!({ "message": message }))).into_response()
}

fn format_melbourne(ts: laravel::time::Timestamp) -> String {
    ts.in_tz(shop::TIMEZONE)
        .map(|z| z.format("%a %-d %b %Y, %-I:%M%P"))
        .unwrap_or_else(|_| ts.format("%a %-d %b %Y, %-I:%M%P"))
}
