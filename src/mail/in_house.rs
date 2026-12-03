use laravel::config::app::Environment;
use laravel::mail::{self, Mailable, PendingMail, PendingQueue, PendingSend, Recipients};

use crate::config::shop::ShopConfig;

pub fn should_keep_in_house() -> bool {
    !matches!(
        laravel::config().app.env,
        Environment::Production | Environment::Local | Environment::Testing
    )
}

pub fn redirect_address() -> String {
    laravel::config().section::<ShopConfig>().email().to_owned()
}

#[must_use = "an email is sent only by `send`, `queue`, or `send_background`"]
pub struct InHousePendingMail {
    inner: PendingMail,
    redirected: bool,
}

pub fn to(recipients: impl Recipients) -> InHousePendingMail {
    if should_keep_in_house() {
        InHousePendingMail {
            inner: mail::to(redirect_address()),
            redirected: true,
        }
    } else {
        InHousePendingMail {
            inner: mail::to(recipients),
            redirected: false,
        }
    }
}

pub fn mailer(name: impl Into<String>) -> InHousePendingMail {
    if should_keep_in_house() {
        InHousePendingMail {
            inner: mail::mailer(name).to(redirect_address()),
            redirected: true,
        }
    } else {
        InHousePendingMail {
            inner: mail::mailer(name),
            redirected: false,
        }
    }
}

#[track_caller]
pub fn send<M: Mailable>(mailable: M) -> PendingSend<M> {
    if should_keep_in_house() {
        mail::to(redirect_address()).send(mailable)
    } else {
        mail::send(mailable)
    }
}

#[track_caller]
pub fn queue<M: Mailable>(mailable: M) -> PendingQueue<M> {
    if should_keep_in_house() {
        mail::to(redirect_address()).queue(mailable)
    } else {
        mail::queue(mailable)
    }
}

#[track_caller]
pub fn send_background<M: Mailable>(mailable: M) -> laravel::Result<()> {
    if should_keep_in_house() {
        mail::to(redirect_address()).send_background(mailable)
    } else {
        mail::send_background(mailable)
    }
}

impl InHousePendingMail {
    pub fn to(mut self, recipients: impl Recipients) -> Self {
        if !self.redirected {
            self.inner = self.inner.to(recipients);
        }
        self
    }

    pub fn cc(mut self, recipients: impl Recipients) -> Self {
        if !self.redirected {
            self.inner = self.inner.cc(recipients);
        }
        self
    }

    pub fn bcc(mut self, recipients: impl Recipients) -> Self {
        if !self.redirected {
            self.inner = self.inner.bcc(recipients);
        }
        self
    }

    pub fn mailer(mut self, name: impl Into<String>) -> Self {
        self.inner = self.inner.mailer(name);
        self
    }

    #[track_caller]
    pub fn send<M: Mailable>(self, mailable: M) -> PendingSend<M> {
        self.inner.send(mailable)
    }

    #[track_caller]
    pub fn queue<M: Mailable>(self, mailable: M) -> PendingQueue<M> {
        self.inner.queue(mailable)
    }

    #[track_caller]
    pub fn send_background<M: Mailable>(self, mailable: M) -> laravel::Result<()> {
        self.inner.send_background(mailable)
    }
}
