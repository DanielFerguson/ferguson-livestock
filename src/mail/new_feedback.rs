use laravel::mail::{Mailable, Message};
use laravel::view::{data, view};

use crate::models::{Order, OrderFeedback};

pub struct NewFeedbackNotification {
    pub feedback: OrderFeedback,
    pub order: Order,
    pub edited: bool,
}

impl NewFeedbackNotification {
    pub fn new(feedback: OrderFeedback, order: Order, edited: bool) -> Self {
        Self {
            feedback,
            order,
            edited,
        }
    }

    pub async fn for_feedback(mut feedback: OrderFeedback, edited: bool) -> laravel::Result<Self> {
        feedback.load_missing(OrderFeedback::order).await?;
        let order = (*feedback.order).clone();
        Ok(Self {
            feedback,
            order,
            edited,
        })
    }
}

impl Mailable for NewFeedbackNotification {
    fn build(&self) -> laravel::Result<Message> {
        let stars = self.feedback.stars();
        let customer_name = self.order.customer_name.as_deref().unwrap_or("");
        let reference = self.order.reference();

        Ok(Message::new()
            .subject(format!("{stars} from {customer_name} for {reference}"))
            .view(view(
                "mail.orders.new-feedback",
                data! {
                    stars,
                    reference,
                    customer_name,
                    edited => self.edited,
                    comment => self.feedback.comment.as_deref(),
                },
            )))
    }
}
