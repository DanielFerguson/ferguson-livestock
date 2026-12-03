use laravel::event::Event;

#[derive(Clone, Debug, Event)]
pub struct PushNotificationFailed {
    pub user_id: i64,
    pub endpoint: String,
    pub status: Option<u16>,
    pub expired: bool,
    pub reason: String,
}
