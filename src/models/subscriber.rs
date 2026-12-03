use laravel::db::Condition;
use laravel::model::{Faker, HasMany, HasOne, IntoCreate, create, factory, model, update};
use laravel::time::Timestamp;

use crate::models::SmsMessage;
use crate::support::ad_campaign::AdCampaign;

#[model]
pub struct Subscriber {
    pub id: i64,
    pub first_name: Option<String>,
    pub phone: String,
    pub postcode: Option<String>,
    pub consented_at: Timestamp,
    pub consent_source: String,
    pub consent_wording: String,
    pub consent_ip: Option<String>,
    pub unsubscribed_at: Option<Timestamp>,
    pub utm_source: Option<String>,
    pub utm_medium: Option<String>,
    pub utm_campaign: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,

    #[has_many]
    pub messages: HasMany<SmsMessage>,
    #[has_one(filter = SmsMessage::is_sign_up_confirmation.eq(true))]
    pub sign_up_confirmation: HasOne<Option<SmsMessage>>,
}

impl Subscriber {
    pub const CONSENT_WORDING: &'static str =
        "I agree to receive Ferguson Livestock text messages about beef drops. I can opt out at any time.";

    pub const KLAVIYO_CONSENT_WORDING: &'static str = "Agreed to Ferguson Livestock text messages on a Klaviyo sign-up form. Klaviyo recorded the date; its export doesn’t include the form’s wording.";

    pub const TEXT_REPLY_CONSENT_WORDING: &'static str =
        "Texted the shop’s number asking to receive Ferguson Livestock text messages about beef drops again.";

    pub fn subscribed() -> Condition {
        Self::unsubscribed_at.is_null()
    }

    pub fn is_subscribed(&self) -> bool {
        self.unsubscribed_at.is_none()
    }

    pub fn can_be_sent_confirmation(&self) -> bool {
        self.is_subscribed() && self.sign_up_confirmation.is_none()
    }

    pub async fn opt_out(&mut self) -> laravel::Result<()> {
        if self.unsubscribed_at.is_none() {
            update!(self {
                unsubscribed_at: laravel::now()
            })
            .await?;
        }

        Ok(())
    }

    pub async fn opt_in(&mut self) -> laravel::Result<()> {
        self.opt_back_in().await
    }

    pub async fn opt_back_in(&mut self) -> laravel::Result<()> {
        if self.is_subscribed() {
            return Ok(());
        }

        update!(self {
            consented_at: laravel::now(),
            consent_source: "text reply",
            consent_wording: Self::TEXT_REPLY_CONSENT_WORDING,
            consent_ip: None::<String>,
            unsubscribed_at: None::<Timestamp>,
        })
        .await?;

        Ok(())
    }

    pub async fn record_sign_up(
        first_name: &str,
        phone: &str,
        postcode: &str,
        ip: Option<&str>,
        campaign: Option<&AdCampaign>,
    ) -> laravel::Result<Self> {
        if let Some(mut existing) = Self::first_where(Self::phone.eq(phone)).await? {
            if !existing.is_subscribed() {
                return Ok(existing);
            }

            update!(existing {
                first_name: Some(first_name.to_owned()),
                postcode: Some(postcode.to_owned()),
                consented_at: laravel::now(),
                consent_source: "website wait list",
                consent_wording: Self::CONSENT_WORDING,
                consent_ip: ip.map(str::to_owned),
            })
            .await?;

            return Ok(existing);
        }

        create!(Subscriber {
            first_name: Some(first_name.to_owned()),
            phone,
            postcode: Some(postcode.to_owned()),
            consented_at: laravel::now(),
            consent_source: "website wait list",
            consent_wording: Self::CONSENT_WORDING,
            consent_ip: ip.map(str::to_owned),
            utm_source: campaign.map(|c| c.source.clone()),
            utm_medium: campaign.and_then(|c| c.medium.clone()),
            utm_campaign: campaign.and_then(|c| c.campaign.clone()),
        })
        .await
    }
}

#[factory(Subscriber)]
pub struct SubscriberFactory;

impl SubscriberFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<Subscriber> {
        let digits: u32 = fake.unique().number(10_000_000..=99_999_999);

        create!(Subscriber {
            first_name: Some(fake.first_name()),
            phone: format!("+614{digits:08}"),
            postcode: Some("3350".to_owned()),
            consented_at: laravel::now(),
            consent_source: "website wait list",
            consent_wording: Subscriber::CONSENT_WORDING,
            consent_ip: Some("203.0.113.10".to_owned()),
        })
    }

    pub fn unsubscribed(self) -> Self {
        self.state(|sub, _| sub.unsubscribed_at(laravel::now()))
    }
}
