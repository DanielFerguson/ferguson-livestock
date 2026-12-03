use rmcp::ErrorData;
use rmcp::model::{
    GetPromptRequestParams, GetPromptResult, ListPromptsResult, Prompt, PromptArgument, PromptMessage, Role,
};

use crate::models::SmsDirection;
use crate::sms::conversation_list::ConversationList;
use crate::support::australian_mobile;

pub fn list_prompts() -> ListPromptsResult {
    ListPromptsResult::with_all_items(vec![
        Prompt::new(
            "new-drop-setup",
            Some(
                "Walk through setting up a new drop: dates, products, Stripe prices, stock, delivery days, pre-flight, then publishing.",
            ),
            Some(vec![
                PromptArgument::new("notes")
                    .with_description("Anything already decided, e.g. \"opens Saturday 14 Nov 9am, 20 boxes\".")
                    .with_required(false),
            ]),
        ),
        Prompt::new(
            "draft-reply",
            Some(
                "Read a customer's text conversation and draft a reply in the owner's voice, ready to approve and send.",
            ),
            Some(vec![
                PromptArgument::new("phone")
                    .with_description("The customer's number, from list-conversations.")
                    .with_required(true),
            ]),
        ),
        Prompt::new(
            "plan-broadcast",
            Some("Plan, draft, test and (once approved) schedule or send a text broadcast to the wait list."),
            Some(vec![
                PromptArgument::new("topic")
                    .with_description("What the text is about, e.g. \"the November drop opening\".")
                    .with_required(false),
            ]),
        ),
    ])
}

pub async fn get_prompt(params: GetPromptRequestParams) -> Result<GetPromptResult, ErrorData> {
    let args = params.arguments.as_ref();

    let arg_str = |key: &str| -> Option<String> {
        args.and_then(|map| map.get(key))
            .and_then(|val| val.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };

    match params.name.as_str() {
        "new-drop-setup" => {
            let notes = arg_str("notes").unwrap_or_else(|| "nothing yet.".to_owned());
            let body = format!(
                "Help me set up a new drop. Work through this in order, asking me for anything you can't find out yourself.\n\n\
1. get-overview and list-drops: is there already a draft or upcoming drop I should reuse or copy (duplicate-drop)?\n\
2. Ask for the name and opening time (and closing time if any). Remember times are Melbourne time.\n\
3. list-products and list-stripe-prices: match each product to its Stripe price, and ask me how many of each I'm selling. Delivery is a product with a Stripe price and no stock. A bundle (e.g. the 10kg box, a mince pack) has no quantity of its own: set its component's quantity and add the component first.\n\
4. Ask for the delivery days.\n\
5. create-drop (or update-drop and set-drop-item on a copy). Show me the result with each item's price and stock.\n\
6. run-drop-preflight and fix or explain anything it finds.\n\
7. When I'm happy: prepare-publish-drop, show me what will happen, and only publish-drop after I say yes.\n\
8. Offer to draft the announcement text (draft-drop-announcement) and send me a test.\n\n\
Anything I've already told you: {notes}"
            );

            Ok(GetPromptResult::new(vec![PromptMessage::new_text(Role::User, body)]))
        }
        "plan-broadcast" => {
            let about = arg_str("topic").unwrap_or_else(|| "the next drop".to_owned());
            let body = format!(
                "Help me text the wait list about: {about}.\n\n\
1. get-overview (and get-drop if it's about a drop) so every date, price and quantity you mention is true. Read the sms-rules resource.\n\
2. Ask who it's for if it isn't obvious: everyone, certain postcodes (count-audience will size it), or a few chosen people.\n\
3. Draft the message with draft-broadcast (or draft-drop-announcement for a drop opening). Write only the message: the sender name and the STOP line are added automatically. Short, plain, no hype, straight quotes.\n\
4. Offer send-broadcast-test so I can see it on my phone.\n\
5. When I'm happy, preview-broadcast (with send_at if it's to be scheduled). Show me exactly: the message as sent, how many people, the cost, and any warnings such as quiet hours. Wait for my yes.\n\
6. Only then schedule-broadcast or send-broadcast-now with the confirmation_token. Never text between 8pm and 8am Melbourne time unless I've said so."
            );

            Ok(GetPromptResult::new(vec![PromptMessage::new_text(Role::User, body)]))
        }
        "draft-reply" => {
            let given =
                arg_str("phone").ok_or_else(|| ErrorData::invalid_params("The `phone` argument is required.", None))?;
            let phone = australian_mobile::to_e164(&given).unwrap_or(given);
            let thread = ConversationList::thread(&phone)
                .await
                .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;

            let transcript = if thread.is_empty() {
                "(no messages found for that number)".to_owned()
            } else {
                thread
                    .iter()
                    .map(|msg| {
                        let speaker = if msg.direction == SmsDirection::Inbound {
                            "Customer"
                        } else {
                            "Us"
                        };
                        format!("{speaker}: {}", msg.body)
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            };

            let body = format!(
                "Draft a reply to this customer for me to approve. Don't send anything yet.\n\n\
Conversation with {phone}:\n\
{transcript}\n\n\
Rules:\n\
- Answer what they actually asked. If it depends on stock, prices, delivery days or an order, check get-overview, get-drop or get-order first rather than guessing.\n\
- Plain, warm and brief, like a farmer texting a neighbour. No hype, no emoji, no sales pitch. Straight quotes and plain punctuation only.\n\
- Under 640 characters, ideally one or two texts. Don't add a sign-off line or opt-out wording.\n\
- Show me the draft. When I approve it, call prepare-reply, show me the final text and cost, and only call send-reply after I confirm."
            );

            Ok(GetPromptResult::new(vec![PromptMessage::new_text(Role::User, body)]))
        }
        unknown => Err(ErrorData::invalid_params(format!("Unknown prompt: {unknown}"), None)),
    }
}
