use std::sync::Mutex;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::support::errors::DomainError;
use crate::support::sms_text::SmsText;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SentSms {
    pub sid: String,
    pub segments: i16,
}

#[async_trait]
pub trait SmsGateway: Send + Sync {
    async fn send(&self, to: &str, body: &str) -> laravel::Result<SentSms>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordedSms {
    pub to: String,
    pub body: String,
    pub sid: String,
}

#[derive(Default)]
pub struct FakeSmsGateway {
    state: Mutex<FakeSmsState>,
}

#[derive(Default)]
struct FakeSmsState {
    sent: Vec<RecordedSms>,
    fail_next: Option<(String, Option<i32>)>,
    counter: u64,
}

impl FakeSmsGateway {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn fail_next(&self, message: impl Into<String>, error_code: Option<i32>) {
        self.state.lock().unwrap().fail_next = Some((message.into(), error_code));
    }

    pub fn sent(&self) -> Vec<RecordedSms> {
        self.state.lock().unwrap().sent.clone()
    }
}

#[async_trait]
impl SmsGateway for FakeSmsGateway {
    async fn send(&self, to: &str, body: &str) -> laravel::Result<SentSms> {
        let mut state = self.state.lock().unwrap();

        if let Some((message, error_code)) = state.fail_next.take() {
            return Err(DomainError::SmsNotSent { message, error_code }.into());
        }

        state.counter += 1;
        let sid = format!("SM{:032}", state.counter);
        let segments = SmsText::new(body).segments() as i16;

        state.sent.push(RecordedSms {
            to: to.to_owned(),
            body: body.to_owned(),
            sid: sid.clone(),
        });

        Ok(SentSms { sid, segments })
    }
}
