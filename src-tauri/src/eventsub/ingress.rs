use super::{EventNotification, EventSubManager};
use crate::badgemanager::{Badge, BadgeManager};
use crate::chat::ingress::{IncomingBadge, IncomingChatEvent, IncomingMessage, IngressContext};
use crate::chat::moderation::{ModerationAction, ModerationEvent, ModerationUser};
use crate::chat::notifications::MentionRecipient;
use crate::emote::{cache::EmoteCacheTrait, Emote};
use crate::emotemanager::EmoteManager;
use crate::message::{EmoteReference, MentionFragment, MessagePart};
use crate::types::{
    ChannelMessageType, ChatRoomInfo, EmoteProviderId, EmoteSettings, NotificationSettings,
};
use crate::{app_settings, StateSyncer};
use twitch_api::eventsub::channel::chat::{message::MessageType, Fragment};
use twitch_api::eventsub::{Event, Message, Payload};

pub(crate) struct TwitchIngressContext {
    pub settings: StateSyncer,
    pub manager: EventSubManager,
    pub badges: BadgeManager,
    pub emotes: EmoteManager,
    pub recipient: MentionRecipient,
}

impl IngressContext for TwitchIngressContext {
    fn settings(&self) -> (NotificationSettings, EmoteSettings) {
        let settings = app_settings(&self.settings);
        (settings.notifications, settings.emotes)
    }

    fn emote_cache(
        &self,
        room: &ChatRoomInfo,
        parts: &[MessagePart],
        settings: &EmoteSettings,
    ) -> Box<dyn EmoteCacheTrait> {
        let settings = settings.clone().normalized();
        let scope = &room.broadcaster_id;
        let cache = self.emotes.get_emote_cache(scope.clone(), &settings);
        if settings.provider_enabled(EmoteProviderId::Twitch) {
            for part in parts {
                let MessagePart::Emote { text, emote } = part else {
                    continue;
                };
                if !cache.has_emote(text.clone()) {
                    self.emotes.insert_twitch_fragment_emote(
                        scope.clone(),
                        text.clone(),
                        emote_from_reference(text, emote, |owner_id| {
                            self.emotes.resolve_user_name(owner_id)
                        }),
                        &settings,
                    );
                }
            }
        }
        Box::new(cache)
    }

    fn resolve_badge(&self, room: &ChatRoomInfo, badge: &IncomingBadge) -> Option<Badge> {
        self.badges
            .get_sync(&badge.set_id, &room.broadcaster_id)
            .and_then(|set| set.version(badge.id.clone()))
    }

    fn mention_recipient(&self) -> Option<&MentionRecipient> {
        Some(&self.recipient)
    }

    fn room_is_joined(&self, room: &ChatRoomInfo) -> bool {
        self.manager.is_joined(&room.broadcaster_login)
    }
}

pub(super) fn normalize(notification: EventNotification) -> Option<IncomingChatEvent> {
    if let Some(event) = normalize_moderation(&notification) {
        return Some(IncomingChatEvent::Moderation(event));
    }
    let Event::ChannelChatMessageV1(Payload {
        message: Message::Notification(value),
        ..
    }) = notification.event
    else {
        return None;
    };
    Some(IncomingChatEvent::Message(IncomingMessage {
        room: ChatRoomInfo {
            broadcaster_id: value.broadcaster_user_id.to_string(),
            broadcaster_login: value.broadcaster_user_login.to_string(),
            broadcaster_name: value.broadcaster_user_name.to_string(),
        },
        id: value.message_id.to_string(),
        timestamp: notification.ts.to_string(),
        author_id: value.chatter_user_id.to_string(),
        author_login: value.chatter_user_login.to_string(),
        author_name: value.chatter_user_name.to_string(),
        parts: normalize_parts(value.message.fragments),
        text: value.message.text,
        message_type: notification
            .message_type_override
            .unwrap_or_else(|| normalize_message_type(value.message_type)),
        badges: value
            .badges
            .into_iter()
            .map(|badge| IncomingBadge {
                set_id: badge.set_id.to_string(),
                id: badge.id.to_string(),
                info: badge.info,
            })
            .collect(),
        color: value.color.to_string(),
    }))
}

pub(crate) fn normalize_parts(fragments: Vec<Fragment>) -> Vec<MessagePart> {
    fragments
        .into_iter()
        .map(|part| match part {
            Fragment::Mention { text, mention } => MessagePart::Mention(MentionFragment {
                index: 0,
                text,
                login: mention.user_login.as_str().to_ascii_lowercase(),
                user_id: Some(mention.user_id.to_string()),
                display_name: Some(mention.user_name.to_string()),
            }),
            Fragment::Emote { text, emote } => MessagePart::Emote {
                text,
                emote: EmoteReference {
                    id: emote.id.to_string(),
                    set_id: emote.emote_set_id.to_string(),
                    owner_id: emote.owner_id.to_string(),
                    formats: emote.format.iter().map(ToString::to_string).collect(),
                },
            },
            Fragment::Cheermote { text, .. } => MessagePart::Cheer(text),
            Fragment::Text { text } => MessagePart::Text(text),
            _ => MessagePart::Text(part.text().to_owned()),
        })
        .collect()
}

pub(super) fn emote_from_reference(
    name: &str,
    emote: &EmoteReference,
    resolve_owner: impl FnOnce(&str) -> Option<String>,
) -> Emote {
    let owner_id = emote.owner_id.as_str();
    let scope = if !owner_id.is_empty()
        && owner_id != "0"
        && owner_id.bytes().all(|byte| byte.is_ascii_digit())
    {
        resolve_owner(owner_id).unwrap_or_default()
    } else {
        String::new()
    };
    let format = emote.formats.last().map_or("static", String::as_str);
    Emote {
        id: emote.id.clone(),
        name: name.into(),
        emote_set_id: emote.set_id.clone(),
        format: emote.formats.clone(),
        theme_mode: vec!["light".into(), "dark".into()],
        scale: vec!["1.0".into(), "2.0".into(), "3.0".into()],
        url: format!(
            "https://static-cdn.jtvnw.net/emoticons/v2/{}/{format}/dark/3.0",
            emote.id
        ),
        provider: "Twitch".into(),
        scope,
        ..Default::default()
    }
}

fn normalize_message_type(kind: MessageType) -> ChannelMessageType {
    match kind {
        MessageType::Text => ChannelMessageType::Text,
        MessageType::ChannelPointsHighlighted => ChannelMessageType::ChannelPointsHighlighted,
        MessageType::ChannelPointsSubOnly => ChannelMessageType::ChannelPointsSubOnly,
        MessageType::UserIntro => ChannelMessageType::UserIntro,
        MessageType::PowerUpsGigantifiedEmote => ChannelMessageType::PowerUpsGigantifiedEmote,
        MessageType::PowerUpsMessageEffect => ChannelMessageType::PowerUpsMessageEffect,
        _ => ChannelMessageType::Unknown,
    }
}

fn normalize_moderation(notification: &EventNotification) -> Option<ModerationEvent> {
    let (id, login, name, action) = match &notification.event {
        Event::ChannelChatMessageDeleteV1(Payload {
            message: Message::Notification(event),
            ..
        }) => (
            &event.broadcaster_user_id,
            &event.broadcaster_user_login,
            &event.broadcaster_user_name,
            ModerationAction::MessageDeleted {
                target: ModerationUser {
                    user_id: event.target_user_id.to_string(),
                    login: event.target_user_login.to_string(),
                    display_name: event.target_user_name.to_string(),
                },
                message_id: event.message_id.to_string(),
            },
        ),
        Event::ChannelChatClearUserMessagesV1(Payload {
            message: Message::Notification(event),
            ..
        }) => (
            &event.broadcaster_user_id,
            &event.broadcaster_user_login,
            &event.broadcaster_user_name,
            ModerationAction::UserMessagesCleared {
                target: ModerationUser {
                    user_id: event.target_user_id.to_string(),
                    login: event.target_user_login.to_string(),
                    display_name: event.target_user_name.to_string(),
                },
            },
        ),
        Event::ChannelChatClearV1(Payload {
            message: Message::Notification(event),
            ..
        }) => (
            &event.broadcaster_user_id,
            &event.broadcaster_user_login,
            &event.broadcaster_user_name,
            ModerationAction::ChatCleared,
        ),
        _ => return None,
    };
    Some(ModerationEvent {
        notification_id: notification.id.clone(),
        ts: notification.ts.to_string(),
        broadcaster_user_id: id.to_string(),
        broadcaster_user_login: login.to_string(),
        broadcaster_user_name: name.to_string(),
        action,
    })
}
