use laravel::mail::Mailable;

use crate::models::{Order, OrderFeedback};

#[derive(Mailable)]
#[mail(
    subject = "{stars} from {customer_name} for {reference}",
    view = "mail.orders.new-feedback"
)]
pub struct NewFeedbackNotification {
    pub feedback: OrderFeedback,
    pub order: Order,
    pub edited: bool,
    pub stars: String,
    pub reference: String,
    pub customer_name: String,
    pub comment: Option<String>,
}

impl NewFeedbackNotification {
    pub fn new(feedback: OrderFeedback, order: Order, edited: bool) -> Self {
        let stars = feedback.stars();
        let comment = feedback.comment.clone();
        let reference = order.reference();
        let customer_name = order.customer_name.clone().unwrap_or_default();

        Self {
            feedback,
            order,
            edited,
            stars,
            reference,
            customer_name,
            comment,
        }
    }

    pub async fn for_feedback(mut feedback: OrderFeedback, edited: bool) -> laravel::Result<Self> {
        feedback.load_missing(OrderFeedback::order).await?;
        let order = (*feedback.order).clone();
        Ok(Self::new(feedback, order, edited))
    }
}
