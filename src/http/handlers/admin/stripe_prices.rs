use laravel::http::{Json, Response};
use laravel::prelude::*;
use serde_json::json;

use crate::services::PaymentGateway;
use crate::support::money;

pub async fn index() -> laravel::Result<Response> {
    Ok(Json(load_options().await).into_response())
}

pub(crate) async fn load_options() -> Vec<serde_json::Value> {
    let Ok(gateway) = laravel::resolve::<dyn PaymentGateway>().await else {
        return Vec::new();
    };
    let Ok(mut prices) = gateway.active_prices().await else {
        return Vec::new();
    };

    prices.sort_by(|a, b| {
        let a_name = a.product_name.as_deref().unwrap_or("").to_ascii_lowercase();
        let b_name = b.product_name.as_deref().unwrap_or("").to_ascii_lowercase();
        a_name.cmp(&b_name).then_with(|| a.unit_amount.cmp(&b.unit_amount))
    });

    prices
        .into_iter()
        .map(|price| {
            let mut label_parts = Vec::new();
            if let Some(ref name) = price.product_name
                && !name.is_empty()
            {
                label_parts.push(name.clone());
            }
            if let Some(amount) = price.unit_amount {
                label_parts.push(money::format(amount));
            }
            label_parts.push(price.id.clone());

            json!({
                "id": price.id,
                "label": label_parts.join(" · "),
                "unitAmount": price.unit_amount,
                "productName": price.product_name,
            })
        })
        .collect()
}
