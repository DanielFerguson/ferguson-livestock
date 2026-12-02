use std::collections::BTreeMap;

use laravel::errors::Status;

use crate::models::Drop;

pub const TURNSTILE_FAILED_MESSAGE: &str =
    "Please wait for the security check above the button to show a tick, then try again.";

pub const TWILIO_RECIPIENT_OPTED_OUT: i32 = 21610;

#[derive(Debug, thiserror::Error, Status)]
pub enum DomainError {
    #[error("{message}")]
    #[status(422)]
    CannotChangeBroadcast { title: String, message: String },

    #[error("{0}")]
    #[status(422)]
    CannotChangeDrop(String),

    #[error("{0}")]
    #[status(422)]
    CannotChangeOrder(String),

    #[error("{0}")]
    #[status(422)]
    CannotRecordOrder(String),

    #[error("{0}")]
    #[status(422)]
    CannotReply(String),

    #[error("We’re very busy right now and couldn’t hold your order. Please try again in a few seconds.")]
    #[status(503)]
    CheckoutBusy,

    #[error("This drop isn’t taking orders right now.")]
    #[status(422)]
    DropNotOpen,

    #[error("{TURNSTILE_FAILED_MESSAGE}")]
    #[status(422)]
    FailedBotCheck,

    #[error("There isn’t enough left for part of this order.")]
    #[status(409)]
    InsufficientStock { available: BTreeMap<i64, i32> },

    #[error("{0}")]
    #[status(422)]
    InvalidCheckout(String),

    #[error("{0}")]
    #[status(503)]
    PaymentProviderUnavailable(String),

    #[error("{committed} units are already held or sold, so the quantity can't be lower than that.")]
    #[status(422)]
    QuantityBelowCommitted { committed: i32 },

    #[error("{message}")]
    #[status(502)]
    SmsNotSent { message: String, error_code: Option<i32> },

    #[error("{}", format_retry_message(*.retry_after_seconds))]
    #[status(429)]
    TooManyCheckoutAttempts { retry_after_seconds: u64 },
}

fn format_retry_message(retry_after_seconds: u64) -> String {
    let minutes = retry_after_seconds.div_ceil(60).max(1);
    let unit = if minutes == 1 { "minute" } else { "minutes" };
    format!("That’s a lot of tries in a short time. Please wait {minutes} {unit} and try again.")
}

impl DomainError {
    pub fn cannot_change_broadcast(message: impl Into<String>) -> Self {
        Self::CannotChangeBroadcast {
            title: "That can’t be done".to_owned(),
            message: message.into(),
        }
    }

    pub fn cannot_change_broadcast_titled(title: impl Into<String>, message: impl Into<String>) -> Self {
        Self::CannotChangeBroadcast {
            title: title.into(),
            message: message.into(),
        }
    }

    pub fn reply_opted_out() -> Self {
        Self::CannotReply("They’ve opted out of texts, so you can’t text them.".to_owned())
    }

    pub fn reply_never_texted_in() -> Self {
        Self::CannotReply("They haven’t texted you, so you can only reach them with a broadcast.".to_owned())
    }

    pub fn reply_empty() -> Self {
        Self::CannotReply("Write something to send.".to_owned())
    }

    pub fn reply_too_long(limit: usize) -> Self {
        Self::CannotReply(format!("That’s too long: keep it to {limit} characters."))
    }

    pub fn recipient_opted_out(&self) -> bool {
        matches!(
            self,
            Self::SmsNotSent {
                error_code: Some(TWILIO_RECIPIENT_OPTED_OUT),
                ..
            }
        )
    }

    pub fn describe_insufficient_stock(available: &BTreeMap<i64, i32>, drop: &Drop) -> String {
        let mut parts = Vec::new();

        for (&drop_item_id, &left) in available {
            let name = drop
                .items
                .iter()
                .find(|item| item.id == drop_item_id)
                .map(|item| item.product.name.as_str())
                .unwrap_or("One of the items");

            if left > 0 {
                parts.push(format!("Only {left} × {name} left."));
            } else {
                parts.push(format!("{name} is sold out."));
            }
        }

        if parts.is_empty() {
            "There isn’t enough stock left for this order.".to_owned()
        } else {
            parts.join(" ")
        }
    }
}
