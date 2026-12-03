use std::collections::BTreeMap;

use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use serde_json::json;

use crate::models::Drop;
use crate::support::australian_mobile;
use crate::support::delivery_run::DeliveryRun;

pub async fn show(drop: Drop) -> laravel::Result<Page> {
    let run = DeliveryRun::for_drop(&drop).await?;

    let mut delivery_groups: BTreeMap<String, Vec<serde_json::Value>> = BTreeMap::new();
    for order in &run.deliveries {
        let day_label = order
            .delivery_day
            .map(|d| d.format("%A %-d %B"))
            .unwrap_or_else(|| "Either night".to_owned());

        let addr = order.shipping_address.as_ref();
        delivery_groups.entry(day_label).or_default().push(json!({
            "id": order.id,
            "reference": order.reference(),
            "customerName": order.customer_name,
            "phoneReadable": order.phone.as_deref().map(australian_mobile::readable),
            "line1": addr.and_then(|a| a.line1.clone()),
            "line2": addr.and_then(|a| a.line2.clone()),
            "city": addr.and_then(|a| a.city.clone()),
            "postalCode": addr.and_then(|a| a.postal_code.clone()),
            "items": DeliveryRun::items(order),
            "cashToCollect": DeliveryRun::cash_to_collect(order),
        }));
    }

    let delivery_day_sections: Vec<serde_json::Value> = delivery_groups
        .into_iter()
        .map(|(day, orders)| json!({ "day": day, "orders": orders }))
        .collect();

    let pickups: Vec<serde_json::Value> = run
        .pickups
        .iter()
        .map(|order| {
            json!({
                "id": order.id,
                "reference": order.reference(),
                "customerName": order.customer_name,
                "phoneReadable": order.phone.as_deref().map(australian_mobile::readable),
                "items": DeliveryRun::items(order),
                "cashToCollect": DeliveryRun::cash_to_collect(order),
            })
        })
        .collect();

    Ok(inertia::render(
        "admin/Orders/PrintDeliveryRun",
        props! {
            drop => json!({ "id": drop.id, "name": drop.name }),
            deliveriesCount => run.deliveries.len(),
            deliveryGroups => delivery_day_sections,
            pickupsCount => run.pickups.len(),
            pickups => pickups,
        },
    ))
}

pub mod csv {
    use laravel::http::{Download, Response};
    use laravel::prelude::*;

    use crate::models::Drop;
    use crate::support::delivery_run::DeliveryRun;

    pub async fn show(drop: Drop) -> laravel::Result<Response> {
        let run = DeliveryRun::for_drop(&drop).await?;
        let csv = run.to_csv()?;
        let slug = drop.name.slug();

        Ok(Download::new(format!("delivery-run-{slug}.csv"), csv)
            .content_type("text/csv; charset=utf-8")
            .into_response())
    }
}
