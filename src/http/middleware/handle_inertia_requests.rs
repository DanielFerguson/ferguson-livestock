use laravel::inertia::{self, Props, RootPage, props};
use laravel::prelude::*;
use laravel::view::Html;
use serde::Serialize;

use crate::config::services::VapidConfig;
use crate::models::{Notification, PushSubscription, User};
use crate::services::web_push::AdminPush;
use crate::sms::conversation_list::ConversationList;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SharedUser {
    id: i64,
    name: String,
    email: String,
}

pub struct HandleInertiaRequests;

impl inertia::Middleware for HandleInertiaRequests {
    fn root_view(&self, page: &RootPage<'_>) -> laravel::Result<Html> {
        page.view("admin")
            .with_html(
                "font_tags",
                Html::raw(crate::http::handlers::pages::font_tags(&["source-sans", "cormorant"])),
            )
            .render()
    }

    async fn share(&self, request: &Request) -> laravel::Result<Props> {
        let user: Option<User> = request.user().await?;
        let admin_user = user.filter(User::can_access_admin);

        let is_admin = admin_user.is_some();
        let admin_id = admin_user.as_ref().map(|u| u.id);
        let shared_user = admin_user.as_ref().map(|u| SharedUser {
            id: u.id,
            name: u.name.clone(),
            email: u.email.clone(),
        });

        let has_push_subscription = match admin_user.as_ref() {
            Some(admin) => PushSubscription::count_for_user(admin).await? > 0,
            None => false,
        };

        let config = laravel::config();
        let vapid = config.section::<VapidConfig>();
        let push_is_set_up = AdminPush::is_set_up();
        let web_push_public_key = if push_is_set_up {
            vapid
                .public_key
                .as_deref()
                .map(str::trim)
                .filter(|k| !k.is_empty())
                .map(str::to_owned)
        } else {
            None
        };

        let session = request.session().ok();
        let status = session.and_then(|s| s.get::<String>("status"));
        let csrf_token = session.map(|s| s.token()).unwrap_or_default();

        Ok(props! {
            auth => serde_json::json!({ "user": shared_user }),
            appName => config.app.name.clone(),
            appEnv => config.app.env.as_str().to_owned(),
            status => status,
            csrfToken => csrf_token,
            webPushPublicKey => web_push_public_key,
            pushIsSetUp => push_is_set_up,
            hasPushSubscription => has_push_subscription,
            adminAttentionCount => inertia::lazy(async move || -> laravel::Result<u64> {
                if !is_admin {
                    return Ok(0);
                }
                ConversationList::attention_count().await
            }),
            notificationsCount => inertia::lazy(async move || -> laravel::Result<u64> {
                let Some(id) = admin_id else {
                    return Ok(0);
                };
                let Some(user) = User::find(id).await? else {
                    return Ok(0);
                };
                Notification::unread_count_for_user(&user).await
            }),
        })
    }

    fn error_page(&self) -> Option<&str> {
        Some("admin/Error")
    }

    fn configure(&self, config: inertia::Config) -> inertia::Config {
        config.encrypt_history(true)
    }
}
