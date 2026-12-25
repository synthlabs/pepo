use crate::badgemanager::BadgeSet;
use crate::chat::moderation::{ChannelModerationCapabilities, ChannelModerationRole};
use crate::emote::Emote;
use crate::message::MessagePart;
use crate::types::{ChannelMessageType, ChannelStatus, ChatRoomInfo, Stream};
use time::{format_description::well_known::Rfc3339, Duration, OffsetDateTime};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DevChannelRole {
    Viewer,
    Moderator,
    Broadcaster,
}

impl From<DevChannelRole> for ChannelModerationRole {
    fn from(role: DevChannelRole) -> Self {
        match role {
            DevChannelRole::Viewer => Self::Viewer,
            DevChannelRole::Moderator => Self::Moderator,
            DevChannelRole::Broadcaster => Self::Broadcaster,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DevBadgeSpec {
    pub set_id: String,
    pub id: String,
    pub info: String,
}

impl DevBadgeSpec {
    pub fn new(set_id: impl Into<String>, id: impl Into<String>) -> Self {
        Self {
            set_id: set_id.into(),
            id: id.into(),
            info: String::new(),
        }
    }
}

#[allow(
    dead_code,
    reason = "capability metadata for follow-up dev channel drivers"
)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DevChannelCapabilities {
    pub role: DevChannelRole,
    pub can_send_messages: bool,
    pub can_moderate: bool,
    pub viewer_badges: Vec<DevBadgeSpec>,
}

impl DevChannelCapabilities {
    pub fn viewer() -> Self {
        Self {
            role: DevChannelRole::Viewer,
            can_send_messages: true,
            can_moderate: false,
            viewer_badges: Vec::new(),
        }
    }

    pub fn moderator() -> Self {
        Self {
            role: DevChannelRole::Moderator,
            can_send_messages: true,
            can_moderate: true,
            viewer_badges: vec![DevBadgeSpec::new("moderator", "1")],
        }
    }

    pub fn broadcaster() -> Self {
        Self {
            role: DevChannelRole::Broadcaster,
            can_send_messages: true,
            can_moderate: true,
            viewer_badges: vec![DevBadgeSpec::new("broadcaster", "1")],
        }
    }

    pub fn to_moderation_capabilities(&self) -> ChannelModerationCapabilities {
        ChannelModerationCapabilities::static_privileged(self.role.into(), self.can_moderate)
    }
}

#[derive(Clone, Debug)]
pub struct DevStreamSpec {
    pub title: String,
    pub game_id: String,
    pub game_name: String,
    pub language: String,
    pub tags: Vec<String>,
    pub viewer_count: usize,
    pub is_mature: bool,
    pub uptime_secs: u64,
}

#[derive(Clone, Debug)]
pub struct DevChannelDescriptor {
    pub broadcaster_id: String,
    pub login: String,
    pub display_name: String,
    pub profile_image_url: String,
    pub is_partner: bool,
    pub stream: Option<DevStreamSpec>,
    pub capabilities: DevChannelCapabilities,
    pub custom_badges: Vec<BadgeSet>,
    pub custom_emotes: Vec<Emote>,
}

impl DevChannelDescriptor {
    pub fn is_live(&self) -> bool {
        self.stream.is_some()
    }

    pub fn chat_room_info(&self) -> ChatRoomInfo {
        ChatRoomInfo {
            broadcaster_id: self.broadcaster_id.clone(),
            broadcaster_login: self.login.clone(),
            broadcaster_name: self.display_name.clone(),
        }
    }

    pub fn channel_status(
        &self,
        is_joined: bool,
        session_started_at: OffsetDateTime,
    ) -> ChannelStatus {
        let stream = self.stream.as_ref().map(|spec| {
            let started = session_started_at - Duration::seconds(spec.uptime_secs as i64);
            Stream {
                game_id: spec.game_id.clone(),
                game_name: spec.game_name.clone(),
                id: format!("stream-{}", self.broadcaster_id),
                language: spec.language.clone(),
                is_mature: spec.is_mature,
                started_at: format_utc_rfc3339(started),
                tags: spec.tags.clone(),
                thumbnail_url: String::new(),
                title: spec.title.clone(),
                user_id: self.broadcaster_id.clone(),
                user_name: self.display_name.clone(),
                user_login: self.login.clone(),
                viewer_count: spec.viewer_count,
            }
        });

        ChannelStatus {
            broadcaster_id: self.broadcaster_id.clone(),
            login: self.login.clone(),
            display_name: self.display_name.clone(),
            profile_image_url: self.profile_image_url.clone(),
            is_live: stream.is_some(),
            is_partner: self.is_partner,
            is_followed: true,
            is_joined,
            is_watched: false,
            stream,
        }
    }
}

#[derive(Clone, Debug)]
pub struct DevViewerIdentity {
    pub user_id: String,
    pub login: String,
    pub display_name: String,
    pub profile_image_url: String,
}

#[derive(Debug)]
pub struct DevMessageInput {
    pub message_id: Option<String>,
    pub ts: Option<String>,
    pub chatter_user_id: String,
    pub chatter_user_login: String,
    pub chatter_user_name: String,
    pub text: String,
    pub parts: Vec<MessagePart>,
    pub message_type: ChannelMessageType,
    pub badges: Vec<DevBadgeSpec>,
    pub color: String,
}

pub(crate) fn format_utc_rfc3339(timestamp: OffsetDateTime) -> String {
    timestamp
        .format(&Rfc3339)
        .unwrap_or_else(|_| "1970-01-01T00:00:00Z".to_owned())
}
