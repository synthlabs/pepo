use super::moderation::ModerationEvent;
use super::notices::NoticeEvent;
use super::notifications::{self, MentionAlert, MentionRecipient};
use super::ChatEngine;
use crate::badgemanager::Badge;
use crate::emote::cache::EmoteCacheTrait;
use crate::message::{MessagePart, Parser};
use crate::types::{
    BadgeRef, ChannelMessage, ChannelMessageType, ChatRoomInfo, EmoteSettings, NotificationSettings,
};
use std::sync::{Arc, Weak};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ProviderId(&'static str);

impl ProviderId {
    pub const TWITCH: Self = Self::new("twitch");

    pub const fn as_str(self) -> &'static str {
        self.0
    }

    pub const fn new(name: &'static str) -> Self {
        Self(name)
    }
}

impl std::borrow::Borrow<str> for ProviderId {
    fn borrow(&self) -> &str {
        self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct RoomRoute {
    pub provider: ProviderId,
    pub login: String,
}

impl RoomRoute {
    pub fn new(provider: ProviderId, login: &str) -> Self {
        Self {
            provider,
            login: login.to_lowercase(),
        }
    }
}

#[derive(Debug)]
pub(crate) struct IncomingBadge {
    pub set_id: String,
    pub id: String,
    pub info: String,
}

#[derive(Debug)]
pub(crate) struct IncomingMessage {
    pub room: ChatRoomInfo,
    pub id: String,
    pub timestamp: String,
    pub author_id: String,
    pub author_login: String,
    pub author_name: String,
    pub text: String,
    pub parts: Vec<MessagePart>,
    pub message_type: ChannelMessageType,
    pub badges: Vec<IncomingBadge>,
    pub color: String,
}

#[derive(Debug)]
pub(crate) enum IncomingChatEvent {
    Message(IncomingMessage),
    Moderation(ModerationEvent),
    Notice(NoticeEvent),
}

pub(crate) trait IngressContext: Send + Sync {
    fn settings(&self) -> (NotificationSettings, EmoteSettings);
    fn emote_cache(
        &self,
        room: &ChatRoomInfo,
        parts: &[MessagePart],
        settings: &EmoteSettings,
    ) -> Box<dyn EmoteCacheTrait>;
    fn resolve_badge(&self, room: &ChatRoomInfo, badge: &IncomingBadge) -> Option<Arc<Badge>>;
    fn mention_recipient(&self) -> Option<&MentionRecipient>;
    fn room_is_joined(&self, room: &ChatRoomInfo) -> bool;
}

#[must_use]
pub(crate) enum IngestOutcome {
    Rejected,
    Accepted(Option<MentionAlert>),
}

#[derive(Clone)]
pub(crate) struct ChatIngress {
    engine: Weak<ChatEngine>,
    provider: ProviderId,
    context: Arc<dyn IngressContext>,
}

impl ChatIngress {
    pub fn new(
        engine: &Arc<ChatEngine>,
        provider: ProviderId,
        context: impl IngressContext + 'static,
    ) -> Self {
        Self {
            engine: Arc::downgrade(engine),
            provider,
            context: Arc::new(context),
        }
    }

    pub fn submit(&self, event: IncomingChatEvent) -> IngestOutcome {
        let Some(engine) = self.engine.upgrade().filter(|engine| engine.active()) else {
            return IngestOutcome::Rejected;
        };
        let accepted = match event {
            IncomingChatEvent::Message(message) => return self.submit_message(&engine, message),
            IncomingChatEvent::Moderation(event) => engine.moderate_from(self.provider, event),
            IncomingChatEvent::Notice(event) => engine.insert_notice_from(self.provider, event),
        };
        if accepted {
            IngestOutcome::Accepted(None)
        } else {
            IngestOutcome::Rejected
        }
    }

    fn submit_message(&self, engine: &ChatEngine, message: IncomingMessage) -> IngestOutcome {
        let (settings, emotes) = self.context.settings();
        let cache = self
            .context
            .emote_cache(&message.room, &message.parts, &emotes);
        let parsed = Parser::parse_message(&message.text, &message.parts, cache.as_ref());
        let badges = message
            .badges
            .into_iter()
            .map(|badge| {
                let resolved = self.context.resolve_badge(&message.room, &badge);
                badge.into_ref(resolved)
            })
            .collect();
        let mut rendered = ChannelMessage {
            ts: message.timestamp,
            formatted_time: String::new(),
            timestamp_generation: 0,
            broadcaster_user_id: message.room.broadcaster_id.clone(),
            broadcaster_user_login: message.room.broadcaster_login.clone(),
            broadcaster_user_name: message.room.broadcaster_name.clone(),
            chatter_user_id: message.author_id,
            chatter_user_login: message.author_login,
            chatter_user_name: message.author_name,
            message_id: message.id,
            text: message.text,
            fragments: parsed.fragments,
            message_type: message.message_type,
            badges,
            color: message.color,
            translation: None,
            index: 0,
            channel_sequence: 0,
            mentions_current_user: false,
            deleted: false,
        };
        let mentions_current_user = self.context.mention_recipient().is_some_and(|recipient| {
            notifications::mentions_recipient(
                &rendered,
                &parsed.non_prose_ranges,
                recipient,
                &settings,
            )
        });
        rendered.mentions_current_user = mentions_current_user;
        let mention = (mentions_current_user && self.context.room_is_joined(&message.room))
            .then(|| notifications::MentionNotification::from(&rendered));
        engine.insert_live_message(self.provider, rendered, mention)
    }
}

impl IncomingBadge {
    fn into_ref(self, badge: Option<Arc<Badge>>) -> Arc<BadgeRef> {
        crate::intern::intern_badge_ref(BadgeRef {
            set_id: self.set_id,
            id: self.id,
            info: self.info,
            badge: badge.unwrap_or_else(|| crate::intern::intern_badge(Badge::default())),
        })
    }
}

#[cfg(test)]
pub(crate) mod tests;
