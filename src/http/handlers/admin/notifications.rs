use laravel::auth::Authenticated;
use laravel::http::{Json, Redirect, Request, Response};
use laravel::prelude::*;
use serde::Serialize;
use uuid::Uuid;

use crate::config::shop;
use crate::models::{Notification, USER_SUBSCRIBABLE_TYPE, User};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationActionItem {
    pub name: String,
    pub label: String,
    pub url: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationItem {
    pub id: String,
    pub title: String,
    pub body: Option<String>,
    pub status: String,
    pub read_at: Option<String>,
    pub created_at: String,
    pub actions: Vec<NotificationActionItem>,
}

pub async fn index(Authenticated(user): Authenticated<User>) -> laravel::Result<Response> {
    let rows = Notification::for_user(&user).await?;
    let unread_count = rows.iter().filter(|n| n.read_at.is_none()).count();

    let items: Vec<NotificationItem> = rows
        .into_iter()
        .map(|row| {
            let title = row
                .data
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("Notification")
                .to_owned();
            let body = row.data.get("body").and_then(|v| v.as_str()).map(str::to_owned);
            let status = row
                .data
                .get("status")
                .and_then(|v| v.as_str())
                .unwrap_or("info")
                .to_owned();
            let actions = row
                .data
                .get("actions")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|item| {
                            Some(NotificationActionItem {
                                name: item.get("name")?.as_str()?.to_owned(),
                                label: item.get("label")?.as_str()?.to_owned(),
                                url: item.get("url")?.as_str()?.to_owned(),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();

            NotificationItem {
                id: row.id.to_string(),
                title,
                body,
                status,
                read_at: row.read_at.map(format_melbourne),
                created_at: format_melbourne(row.created_at),
                actions,
            }
        })
        .collect();

    Ok(Json(serde_json::json!({
        "notifications": items,
        "unreadCount": unread_count,
    }))
    .into_response())
}

pub async fn mark_read(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<Uuid>,
    request: Request,
) -> laravel::Result<Response> {
    let mut notification = Notification::query()
        .filter(
            Notification::id.eq(id)
                & Notification::notifiable_type.eq(USER_SUBSCRIBABLE_TYPE)
                & Notification::notifiable_id.eq(user.id),
        )
        .first()
        .await?
        .or_abort(404)?;

    notification.mark_read().await?;

    if request.wants_json() && request.header("x-inertia").is_none() {
        let unread_count = Notification::unread_count_for_user(&user).await?;
        return Ok(Json(serde_json::json!({ "unreadCount": unread_count })).into_response());
    }

    Ok(Redirect::back().into_response())
}

pub async fn mark_all_read(Authenticated(user): Authenticated<User>, request: Request) -> laravel::Result<Response> {
    Notification::mark_all_read_for_user(&user).await?;

    if request.wants_json() && request.header("x-inertia").is_none() {
        return Ok(Json(serde_json::json!({ "unreadCount": 0 })).into_response());
    }

    Ok(Redirect::back().into_response())
}

fn format_melbourne(ts: laravel::time::Timestamp) -> String {
    ts.in_tz(shop::TIMEZONE)
        .map(|z| z.format("%a %-d %b, %-I:%M%P"))
        .unwrap_or_else(|_| ts.format("%a %-d %b, %-I:%M%P"))
}
