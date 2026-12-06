use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize, specta::Type)]
pub struct ModerationUser {
    pub user_id: String,
    pub login: String,
    pub display_name: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, specta::Type)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ModerationAction {
    MessageDeleted {
        target: ModerationUser,
        message_id: String,
    },
    // The reader stream does not identify whether this was a ban or a timeout.
    UserMessagesCleared {
        target: ModerationUser,
    },
    ChatCleared,
}

#[derive(Clone, Debug, Deserialize, Serialize, specta::Type)]
pub struct ModerationEvent {
    pub notification_id: String,
    pub ts: String,
    pub broadcaster_user_id: String,
    pub broadcaster_user_login: String,
    pub broadcaster_user_name: String,
    pub action: ModerationAction,
}
