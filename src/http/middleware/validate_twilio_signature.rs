use std::collections::BTreeMap;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use hmac::{Hmac, KeyInit, Mac};
use laravel::config::Section;
use laravel::http::{Next, Request, Response, middleware};
use sha1::Sha1;
use subtle::ConstantTimeEq;

use crate::config::services::TwilioConfig;

type HmacSha1 = Hmac<Sha1>;

#[middleware]
pub async fn validate_twilio_signature(
    twilio: Section<TwilioConfig>,
    mut request: Request,
    next: Next,
) -> laravel::Result<Response> {
    let Some(token) = twilio.token() else {
        laravel::abort!(403);
    };

    let Some(signature) = request.header("x-twilio-signature").map(str::to_owned) else {
        laravel::abort!(403);
    };

    request.load_input().await?;

    let raw_body: &[u8] = request.content().map_or(&[], |bytes| bytes.as_ref());
    let mut params: BTreeMap<String, String> = BTreeMap::new();
    for (key, value) in url::form_urlencoded::parse(raw_body) {
        params.insert(key.into_owned(), value.into_owned());
    }

    let expected = compute_signature_from_map(token, &request.full_url(), &params);
    let matches = expected.len() == signature.len() && bool::from(expected.as_bytes().ct_eq(signature.as_bytes()));

    if !matches {
        laravel::abort!(403);
    }

    Ok(next.run(request).await)
}

pub fn compute_twilio_signature(token: &str, full_url: &str, params: &[(&str, &str)]) -> String {
    let mut sorted = BTreeMap::new();
    for &(key, value) in params {
        sorted.insert(key.to_owned(), value.to_owned());
    }
    compute_signature_from_map(token, full_url, &sorted)
}

fn compute_signature_from_map(token: &str, full_url: &str, params: &BTreeMap<String, String>) -> String {
    let mut data = String::from(full_url);
    for (key, value) in params {
        data.push_str(key);
        data.push_str(value);
    }

    let mut mac = HmacSha1::new_from_slice(token.as_bytes()).expect("HMAC accepts keys of any length");
    mac.update(data.as_bytes());
    let digest = mac.finalize().into_bytes();

    STANDARD.encode(digest)
}
