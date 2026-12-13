use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use linkify::LinkFinder;

#[cfg(any(test, not(any(target_os = "android", target_os = "ios"))))]
use super::ChatEngine;
use super::ProviderId;
use crate::desktop_notifications::DesktopNotification;
use crate::types::{ChannelMessage, ChatSettings};

/// A snapshot of the message that triggered a mention in the current session.
#[derive(Debug, PartialEq, Eq)]
pub struct MentionNotification {
    pub timestamp: String,
    pub channel_id: String,
    pub channel_login: String,
    pub sender_id: String,
    pub sender_login: String,
    pub sender_name: String,
    pub message_id: String,
    pub text: String,
}

impl From<&ChannelMessage> for MentionNotification {
    fn from(message: &ChannelMessage) -> Self {
        Self {
            timestamp: message.ts.clone(),
            channel_id: message.broadcaster_user_id.clone(),
            channel_login: message.broadcaster_user_login.clone(),
            sender_id: message.chatter_user_id.clone(),
            sender_login: message.chatter_user_login.clone(),
            sender_name: message.chatter_user_name.clone(),
            message_id: message.message_id.clone(),
            text: message.text.clone(),
        }
    }
}

#[derive(Default)]
pub(super) struct SessionNotifications {
    seen_mentions: HashSet<(ProviderId, String, String)>,
    mentions: HashMap<ProviderId, Vec<Arc<MentionNotification>>>,
}

impl SessionNotifications {
    pub(super) fn record_mention(
        &mut self,
        provider: ProviderId,
        mention: MentionNotification,
    ) -> Option<Arc<MentionNotification>> {
        let key = (
            provider,
            mention.channel_id.clone(),
            mention.message_id.clone(),
        );
        if !self.seen_mentions.insert(key) {
            return None;
        }
        let mention = Arc::new(mention);
        self.mentions
            .entry(provider)
            .or_default()
            .push(Arc::clone(&mention));
        Some(mention)
    }

    #[cfg(test)]
    pub(super) fn mentions(&self, provider: ProviderId) -> Vec<Arc<MentionNotification>> {
        self.mentions.get(&provider).cloned().unwrap_or_default()
    }
}

pub(crate) struct MentionRecipient {
    pub(crate) user_id: String,
    pub(crate) login: String,
}

pub(crate) struct DesktopMention {
    pub(super) mention: Arc<MentionNotification>,
    pub(super) only_when_unfocused: bool,
}

impl DesktopMention {
    fn deliver<E>(
        &self,
        any_window_focused: impl FnOnce() -> bool,
        show: impl FnOnce(DesktopNotification) -> Result<(), E>,
    ) -> Result<(), E> {
        if self.only_when_unfocused && any_window_focused() {
            return Ok(());
        }
        let mention = &self.mention;
        let notification = DesktopNotification::mention(
            &mention.sender_name,
            &mention.channel_login,
            &mention.text,
        );
        show(notification)
    }

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    pub(crate) fn show(&self, app: &tauri::AppHandle, engine: &Arc<ChatEngine>) {
        use tauri::Manager;

        let _: Result<(), std::convert::Infallible> = self.deliver(
            || {
                app.webview_windows()
                    .values()
                    .any(|window| window.is_focused().unwrap_or(true))
            },
            |notification| {
                crate::desktop_notifications::send_mention(
                    app,
                    Arc::downgrade(engine),
                    notification,
                );
                Ok(())
            },
        );
    }
}

pub(super) fn mentions_recipient(
    message: &ChannelMessage,
    non_prose_ranges: &[Range<usize>],
    recipient: &MentionRecipient,
    settings: &ChatSettings,
) -> bool {
    message.chatter_user_id != recipient.user_id
        && contains_mention(&message.text, &recipient.login, non_prose_ranges, settings)
}

#[cfg(test)]
pub(super) fn mention_candidate(
    message: &ChannelMessage,
    non_prose_ranges: &[Range<usize>],
    recipient: &MentionRecipient,
    settings: &ChatSettings,
    room_is_joined: impl FnOnce() -> bool,
) -> Option<MentionNotification> {
    (mentions_recipient(message, non_prose_ranges, recipient, settings) && room_is_joined())
        .then(|| MentionNotification::from(message))
}

fn contains_mention(
    text: &str,
    login: &str,
    non_prose_ranges: &[Range<usize>],
    settings: &ChatSettings,
) -> bool {
    if login.is_empty() || !login.bytes().all(is_login_byte) {
        return false;
    }

    let mut candidates = text
        .as_bytes()
        .windows(login.len())
        .enumerate()
        .filter(|(_, bytes)| {
            if settings.mention_match_case {
                *bytes == login.as_bytes()
            } else {
                bytes.eq_ignore_ascii_case(login.as_bytes())
            }
        })
        .map(|(start, _)| start..start + login.len())
        .filter(|candidate| {
            matches_boundaries(text, candidate, settings)
                && !non_prose_ranges
                    .iter()
                    .any(|span| candidate.start < span.end && span.start < candidate.end)
        });

    let Some(first) = candidates.next() else {
        return false;
    };
    let mut finder = LinkFinder::new();
    finder.url_must_have_scheme(false);
    let mut links = finder.links(text).peekable();
    std::iter::once(first).chain(candidates).any(|candidate| {
        while links
            .peek()
            .is_some_and(|link| link.end() <= candidate.start)
        {
            links.next();
        }
        links
            .peek()
            .is_none_or(|link| candidate.end <= link.start())
    })
}

fn matches_boundaries(text: &str, candidate: &Range<usize>, settings: &ChatSettings) -> bool {
    let before = &text[..candidate.start];
    let after = &text[candidate.end..];
    if settings.mention_match_whole_username
        && (before.chars().next_back().is_some_and(is_word_char)
            || after.chars().next().is_some_and(is_word_char))
    {
        return false;
    }
    if settings.mention_match_bare_username {
        return true;
    }

    let before_token = before.trim_end_matches(|ch: char| ch.is_ascii() && is_login_byte(ch as u8));
    let Some(before_at) = before_token.strip_suffix('@') else {
        return false;
    };
    before_at
        .chars()
        .next_back()
        .is_none_or(|ch| !is_word_char(ch))
}

fn is_login_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::store::{UserHistoryScope, UserHistoryTarget};
    use crate::chat::{ChatFeedRequest, FeedScope};
    use crate::types::MentionAlertMode;
    use serde_json::json;

    #[test]
    fn defaults_match_whole_logins_in_prose() {
        let settings: ChatSettings = serde_json::from_value(json!({})).unwrap();
        assert!(!settings.desktop_mention_notifications);
        assert_eq!(
            settings.mention_alert_mode,
            MentionAlertMode::EveryJoinedChat
        );

        for text in ["@MAYA", "hi, Maya!", "🙂@maya", "(maya)", "MAYA. Welcome"] {
            assert!(contains_mention(text, "maya", &[], &settings), "{text}");
        }
        for text in [
            "mayabot",
            "@mayabot",
            "maya_2",
            "2maya",
            "_maya",
            "émaya",
            "maya字",
            "https://twitch.tv/maya",
            "www.twitch.tv/maya",
            "twitch.tv/maya",
            "hi@maya.com",
            "maya@example.com",
        ] {
            assert!(!contains_mention(text, "maya", &[], &settings), "{text}");
        }
        assert!(contains_mention(
            "maya@example.com, hey MAYA!",
            "maya",
            &[],
            &settings
        ));
        assert!(!contains_mention("hello", "", &[], &settings));
    }

    #[test]
    fn matching_overrides_apply_independently() {
        let mut settings: ChatSettings = serde_json::from_value(json!({
            "mention_match_case": true,
            "mention_match_whole_username": false,
            "mention_match_bare_username": false,
        }))
        .unwrap();

        for text in ["@maya", "@mayabot", "@hey_maya"] {
            assert!(contains_mention(text, "maya", &[], &settings), "{text}");
        }
        for text in [
            "@MAYA",
            "mayabot",
            "hey_maya",
            "hi@hey_maya",
            "https://twitch.tv/@maya",
        ] {
            assert!(!contains_mention(text, "maya", &[], &settings), "{text}");
        }
        settings.mention_match_case = false;
        assert!(contains_mention("@hey_MAYA", "maya", &[], &settings));
        settings.mention_match_bare_username = true;
        assert!(contains_mention("hey_MAYA", "maya", &[], &settings));
        settings.mention_match_whole_username = true;
        assert!(!contains_mention("@hey_MAYA", "maya", &[], &settings));

        let emote = 0..4;
        let cheer = 5..12;
        settings.mention_match_whole_username = false;
        assert!(!contains_mention(
            "maya maya100",
            "maya",
            &[emote, cheer],
            &settings
        ));
        assert!(contains_mention(
            "maya, hi maya",
            "maya",
            &[0..4, 4..5],
            &settings
        ));
    }

    fn message(room: &str, id: &str, author: &str, text: &str) -> ChannelMessage {
        serde_json::from_value(json!({
            "ts": "2026-12-03T00:00:00Z",
            "broadcaster_user_id": room,
            "broadcaster_user_name": room,
            "broadcaster_user_login": room,
            "chatter_user_id": author,
            "chatter_user_login": "viewer",
            "chatter_user_name": "Viewer",
            "message_id": id,
            "text": text,
            "fragments": [{"Text": {"index": 0, "text": text}}],
            "message_type": "text",
            "badges": [],
            "color": "",
            "translation": null,
            "index": 0,
            "channel_sequence": 0
        }))
        .unwrap()
    }

    fn ingest(
        engine: &ChatEngine,
        message: ChannelMessage,
        joined: bool,
    ) -> Option<DesktopMention> {
        let recipient = MentionRecipient {
            user_id: "recipient".into(),
            login: "maya".into(),
        };
        let settings = engine.state.lock().unwrap().settings.clone();
        let mention = mention_candidate(&message, &[], &recipient, &settings, || joined);
        match engine.insert_live_message(ProviderId::TWITCH, message, mention) {
            super::super::ingress::IngestOutcome::Accepted(alert) => alert,
            super::super::ingress::IngestOutcome::Rejected => None,
        }
    }

    #[test]
    fn records_survive_failures_and_chat_eviction_for_one_signed_in_session() {
        let mut settings = ChatSettings {
            message_limit: 1,
            ..Default::default()
        };
        let engine = ChatEngine::new(settings.clone());
        let first = message("room", "1", "sender", "@MAYA, hi Maya!");
        assert!(ingest(&engine, first.clone(), true).is_none());
        assert!(ingest(&engine, first.clone(), true).is_none());
        assert_eq!(
            engine
                .mention_notifications_for(crate::chat::ProviderId::TWITCH)
                .len(),
            1
        );

        assert!(ingest(&engine, message("room", "2", "recipient", "@maya"), true).is_none());
        assert!(ingest(&engine, message("closed", "3", "sender", "@maya"), false).is_none());
        assert_eq!(
            engine.history_for(crate::chat::ProviderId::TWITCH, "room")[0].message_id(),
            "2"
        );

        settings.desktop_mention_notifications = true;
        engine.configure(settings);
        assert!(ingest(&engine, first, true).is_none());
        let alert = ingest(&engine, message("other", "1", "sender", "hi maya"), true).unwrap();
        assert_eq!(
            alert.deliver(
                || true,
                |notification| {
                    assert_eq!(notification.title, "Viewer mentioned you in #other");
                    assert_eq!(notification.body, "hi maya");
                    Err("native service unavailable")
                }
            ),
            Err("native service unavailable")
        );
        let records = engine.mention_notifications_for(crate::chat::ProviderId::TWITCH);
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].text, "@MAYA, hi Maya!");
        assert_eq!(records[1].channel_id, "other");
        assert_eq!(records[1].sender_id, "sender");
        assert_eq!(records[1].timestamp, "2026-12-03T00:00:00Z");

        engine.moderate(crate::chat::moderation::ModerationEvent {
            notification_id: "clear".into(),
            ts: records[1].timestamp.clone(),
            broadcaster_user_id: "other".into(),
            broadcaster_user_login: "other".into(),
            broadcaster_user_name: "Other".into(),
            action: crate::chat::moderation::ModerationAction::ChatCleared,
        });
        assert_eq!(
            engine.mention_notifications_for(crate::chat::ProviderId::TWITCH),
            records
        );
        engine.shutdown();
        assert!(ingest(&engine, message("room", "4", "sender", "@maya"), true).is_none());
        assert!(engine
            .mention_notifications_for(crate::chat::ProviderId::TWITCH)
            .is_empty());
    }

    #[test]
    fn desktop_modes_gate_alerts_but_keep_session_records() {
        let mut settings = ChatSettings {
            desktop_mention_notifications: true,
            mention_alert_mode: MentionAlertMode::OpenChatsOnly,
            ..Default::default()
        };
        let engine = ChatEngine::new(settings.clone());
        let room = "room";
        let feed = engine.subscribe(FeedScope::Channel(room.into()));
        let request = ChatFeedRequest {
            epoch: engine.feed_context("window").epoch,
            revision: 1,
        };
        assert!(engine.begin_request("window", &request));
        assert!(engine.attach("window", &request, room.into(), feed.id));
        let alert = ingest(&engine, message(room, "1", "sender", "@maya"), true).unwrap();
        assert_eq!(alert.deliver(|| true, |_| Err("called")), Err("called"));
        assert!(ingest(&engine, message("other", "2", "sender", "@maya"), true).is_none());

        let user_feed = engine.subscribe(FeedScope::User {
            scope: UserHistoryScope::Channel {
                channel_id: room.into(),
                channel_login: room.into(),
            },
            target: UserHistoryTarget {
                user_id: Some("sender".into()),
                login: "viewer".into(),
            },
        });
        let user_request = ChatFeedRequest {
            epoch: engine.feed_context("user-card").epoch,
            revision: 1,
        };
        assert!(engine.begin_request("user-card", &user_request));
        assert!(engine.attach_user_feed_for(
            crate::chat::ProviderId::TWITCH,
            "user-card",
            &user_request,
            user_feed.id
        ));
        engine.detach("window", &request);
        assert!(ingest(&engine, message(room, "3", "sender", "@maya"), true).is_none());
        assert_eq!(
            engine.mention_notifications_for(crate::chat::ProviderId::TWITCH)[2].message_id,
            "3"
        );

        settings.mention_alert_mode = MentionAlertMode::OnlyWhenUnfocused;
        engine.configure(settings);
        let alert = ingest(&engine, message("other", "4", "sender", "@maya"), true).unwrap();
        assert_eq!(alert.deliver(|| true, |_| Err("called")), Ok(()));
        assert_eq!(alert.deliver(|| false, |_| Err("called")), Err("called"));
        assert_eq!(
            engine
                .mention_notifications_for(crate::chat::ProviderId::TWITCH)
                .len(),
            4
        );
    }
}
