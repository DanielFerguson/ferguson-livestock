use rmcp::ErrorData;
use rmcp::model::{ListResourcesResult, ReadResourceResult, Resource, ResourceContents};
use serde_json::json;

use crate::mcp::support::Presenter;
use crate::models::Drop;

pub const BUSINESS_RULES_URI: &str = "ferguson://business-rules";
pub const SMS_RULES_URI: &str = "ferguson://sms-rules";
pub const CURRENT_DROP_URI: &str = "ferguson://current-drop";

const BUSINESS_RULES_MD: &str = r#"# How Ferguson Livestock works

## Drops
- A drop is a timed sale. It has an opening time, an optional closing time, and a list of items (a product with a price, a Stripe price id and a stock quantity).
- Status is derived, never stored: **Draft** (not published) → **Announced** (draft whose date is on the website) → **Scheduled** (published, before it opens) → **Live** → **Sold out** (open, nothing left) → **Closed**.
- "Going live" = publishing. The drop opens by itself at its opening time.
- **Early access**: a drop can have a secret link (enable-early-access-tool) so family and close friends can order before it is public. It works on a Draft, Announced or Scheduled drop and keeps working after it opens; orders use the same stock as everyone else's. A published drop is already visible on the order page before it opens, so keep it unpublished until the public should see it. Replacing or disabling the link stops the old one; orders already placed stand. The owner shares the link themselves; it is never texted by broadcast.
- Two published drops can't overlap. A drop also ends when the next published drop opens.
- A pre-flight check runs automatically 10 minutes before opening (and on demand). It checks stock, delivery days, Stripe prices and webhook, and the site's infrastructure.

## Stock
- `quantity` is the total for sale; `available` is what's left after sales and checkout holds. Units are held while a customer is at Stripe's payment page (15 minutes by default; the shop closes the page itself when that runs out).
- You can raise or lower `quantity`, but never below the units already held or sold.
- A **bundle** is a product sold as several units of another product: the 10kg beef box is 2 × the 5kg box, a 5kg mince pack is 10 × the 500g mince. Selling one uses up that many of the component's stock, so they can never be oversold together. A bundle has no quantity of its own: set the component's quantity, and the component must be on the same drop. A bundle keeps the rules of its type (a bundled box is still a box; a mince pack is an extra).
- Delivery is a product with no stock.

## Orders
- Pending (at checkout, stock held) → Processing (slow payment such as a bank debit) → Paid → Fulfilled. Expired and Failed release the stock.
- Customers see the reference `FL-` plus the last six characters of the order's public id.
- Refunds are made in the Stripe dashboard; the site records them when Stripe says so and does not restock.

## Money and time
- Money is integer cents in AUD. Times are Australia/Melbourne."#;

const SMS_RULES_MD: &str = r#"# Texting customers

## Who can be texted
- Only people on the wait list who agreed to receive texts and have not opted out. Broadcasts always exclude opted-out people.
- A person opts out by replying STOP (or similar). They can only opt back in by texting START from their own phone. Never opt anyone back in on their behalf.
- Replies can only go to a number that has texted the shop first, and never to someone who has opted out.
- Customers with a paid order get one text about it (order confirmations below), wait list or not, unless their number has opted out.

## Broadcasts
- The text "Ferguson Livestock: " is added at the start and "Reply STOP to opt out" at the end. Don't write either yourself.
- Audience is everyone subscribed, chosen postcodes, or a hand-picked list of subscribers (for testing).
- Start with the test text to the owner's phone. Then preview, then send.
- Do not send or schedule between 8pm and 8am Melbourne time unless the owner has said to.

## Sign-up confirmations
- Someone new to the wait list gets one automatic text saying they're on it, with the same prefix and suffix as a broadcast. A number only ever gets one, it waits until 8am during quiet hours, and it stops for the day at a daily limit. Nothing needs doing to send it. The owner can send it by hand from the subscribers page, one at a time or to a selection, for people who joined before these were sent.

## Order confirmations
- A paid website order is texted what was ordered and when: pickup times and the farm address, or "after 4pm on" their delivery night. It names the shop but has no STOP line, as it's about their order. It's sent automatically when paid, waiting until 8am in quiet hours. Each order is only ever texted once.
- prepare-order-texts / send-order-texts send a drop's waiting ones together, one text per person. Show the owner every text first.

## Replies
- One-to-one, no prefix or suffix. Keep them short, warm, plain and specific. Never invent stock, prices or delivery promises: check the drop first.

## Length and cost
- Up to 640 characters. A text holds 160 characters (70 if it contains characters outside the standard text alphabet, such as curly quotes or emoji), and longer ones split into segments that each cost.
- Prefer straight quotes and plain punctuation."#;

pub fn list_resources() -> ListResourcesResult {
    ListResourcesResult::with_all_items(vec![
        Resource::new(BUSINESS_RULES_URI, "business-rules")
            .with_mime_type("text/markdown")
            .with_description(
                "How drops, stock, orders and checkout work, so you can answer questions and make changes without guessing.",
            ),
        Resource::new(SMS_RULES_URI, "sms-rules")
            .with_mime_type("text/markdown")
            .with_description(
                "The rules for texting customers: consent, opt-out, quiet hours, length and cost. Read before drafting or sending any message.",
            ),
        Resource::new(CURRENT_DROP_URI, "current-drop")
            .with_mime_type("application/json")
            .with_description(
                "The drop customers can order from right now, or the next scheduled one: items, prices and what is left.",
            ),
    ])
}

pub async fn read_resource(uri: &str) -> Result<ReadResourceResult, ErrorData> {
    match uri {
        BUSINESS_RULES_URI => Ok(ReadResourceResult::new(vec![
            ResourceContents::text(BUSINESS_RULES_MD, uri).with_mime_type("text/markdown"),
        ])),
        SMS_RULES_URI => Ok(ReadResourceResult::new(vec![
            ResourceContents::text(SMS_RULES_MD, uri).with_mime_type("text/markdown"),
        ])),
        CURRENT_DROP_URI => {
            let drop = Drop::featured()
                .await
                .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
            let payload = match drop.as_ref() {
                Some(d) => Presenter::drop(d, true)
                    .await
                    .map_err(|e| ErrorData::internal_error(e.to_string(), None))?,
                None => json!({ "drop": null }),
            };
            let pretty =
                serde_json::to_string_pretty(&payload).map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

            Ok(ReadResourceResult::new(vec![
                ResourceContents::text(pretty, uri).with_mime_type("application/json"),
            ]))
        }
        _ => Err(ErrorData::resource_not_found(
            format!("Resource not found: {uri}"),
            None,
        )),
    }
}
