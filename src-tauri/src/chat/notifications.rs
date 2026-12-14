use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use linkify::LinkFinder;

#[cfg(any(test, not(any(target_os = "android", target_os = "ios"))))]
use super::ChatEngine;
use super::ProviderId;
use crate::desktop_notifications::DesktopNotification;
use crate::types::{ChannelMessage, ChannelStatus, NotificationSettings};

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

/// A snapshot of a channel going live during the current session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WentLiveNotification {
    pub timestamp: String,
    pub channel_id: String,
    pub channel_login: String,
    pub channel_display_name: String,
    pub stream_id: String,
    pub title: String,
    pub game_name: String,
    pub started_at: String,
}

#[derive(Default)]
pub(super) struct SessionNotifications {
    seen_mentions: HashSet<(ProviderId, String, String)>,
    mentions: HashMap<ProviderId, Vec<Arc<MentionNotification>>>,
    went_live_baselined: HashMap<ProviderId, bool>,
    went_live_last_stream: HashMap<ProviderId, HashMap<String, Option<String>>>,
    seen_went_live: HashSet<(ProviderId, String, String)>,
    went_live: HashMap<ProviderId, Vec<Arc<WentLiveNotification>>>,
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

    pub(super) fn seed_channel_live(
        &mut self,
        provider: ProviderId,
        login: &str,
        stream_id: Option<&str>,
    ) {
        let login = login.trim().to_lowercase();
        if login.is_empty() {
            return;
        }
        let stream_id = stream_id.filter(|id| !id.is_empty()).map(str::to_owned);
        if let Some(id) = &stream_id {
            self.seen_went_live
                .insert((provider, login.clone(), id.clone()));
        }
        self.went_live_last_stream
            .entry(provider)
            .or_default()
            .insert(login, stream_id);
    }

    pub(super) fn observe_directory_poll(
        &mut self,
        provider: ProviderId,
        channels: &HashMap<String, ChannelStatus>,
        settings: &NotificationSettings,
        timestamp: &str,
    ) -> Vec<DesktopWentLive> {
        let baselined = self.went_live_baselined.entry(provider).or_insert(false);
        let last_stream = self.went_live_last_stream.entry(provider).or_default();

        if !*baselined {
            last_stream.clear();
            for (login, status) in channels {
                let normalized = login.trim().to_lowercase();
                let stream_id = status
                    .is_live
                    .then(|| status.stream.as_ref().map(|stream| stream.id.clone()))
                    .flatten()
                    .filter(|id| !id.is_empty());
                if let Some(id) = &stream_id {
                    self.seen_went_live
                        .insert((provider, normalized.clone(), id.clone()));
                }
                last_stream.insert(normalized, stream_id);
            }
            *baselined = true;
            return Vec::new();
        }

        let mut logins: Vec<&String> = channels.keys().collect();
        logins.sort();
        let mut present = HashSet::with_capacity(channels.len());
        let mut alerts = Vec::new();

        for login in logins {
            let status = &channels[login];
            let normalized = login.trim().to_lowercase();
            present.insert(normalized.clone());
            let stream = status.is_live.then_some(status.stream.as_ref()).flatten();
            let now_stream_id = stream
                .map(|stream| stream.id.clone())
                .filter(|id| !id.is_empty());
            let previous = last_stream.get(&normalized).cloned();
            last_stream.insert(normalized.clone(), now_stream_id.clone());

            match (previous, stream, now_stream_id) {
                (None, _, Some(stream_id)) => {
                    self.seen_went_live
                        .insert((provider, normalized, stream_id));
                }
                (Some(Some(_)), _, Some(stream_id)) => {
                    self.seen_went_live
                        .insert((provider, normalized, stream_id));
                }
                (Some(None), Some(stream), Some(stream_id)) => {
                    if !settings.went_live_enabled
                        || !settings.watches_channel(provider.as_str(), &normalized)
                    {
                        continue;
                    }
                    if !self.seen_went_live.insert((
                        provider,
                        normalized.clone(),
                        stream_id.clone(),
                    )) {
                        continue;
                    }
                    let display_name = if !status.display_name.trim().is_empty() {
                        status.display_name.clone()
                    } else if !stream.user_name.trim().is_empty() {
                        stream.user_name.clone()
                    } else {
                        normalized.clone()
                    };
                    let channel_id = if !status.broadcaster_id.is_empty() {
                        status.broadcaster_id.clone()
                    } else {
                        stream.user_id.clone()
                    };
                    let event = Arc::new(WentLiveNotification {
                        timestamp: timestamp.to_owned(),
                        channel_id,
                        channel_login: normalized,
                        channel_display_name: display_name,
                        stream_id,
                        title: stream.title.clone(),
                        game_name: stream.game_name.clone(),
                        started_at: stream.started_at.clone(),
                    });
                    self.went_live
                        .entry(provider)
                        .or_default()
                        .push(Arc::clone(&event));
                    if settings.desktop_enabled {
                        alerts.push(DesktopWentLive { event });
                    }
                }
                _ => {}
            }
        }

        last_stream.retain(|login, _| present.contains(login));
        alerts
    }

    #[cfg(test)]
    pub(super) fn mentions(&self, provider: ProviderId) -> Vec<Arc<MentionNotification>> {
        self.mentions.get(&provider).cloned().unwrap_or_default()
    }

    pub(super) fn went_live(&self, provider: ProviderId) -> Vec<Arc<WentLiveNotification>> {
        self.went_live.get(&provider).cloned().unwrap_or_default()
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
                crate::desktop_notifications::send_desktop_notification(
                    app,
                    Arc::downgrade(engine),
                    notification,
                );
                Ok(())
            },
        );
    }
}

pub(crate) struct DesktopWentLive {
    pub(super) event: Arc<WentLiveNotification>,
}

impl DesktopWentLive {
    fn deliver<E>(&self, show: impl FnOnce(DesktopNotification) -> Result<(), E>) -> Result<(), E> {
        let event = &self.event;
        let display_name = if event.channel_display_name.trim().is_empty() {
            event.channel_login.as_str()
        } else {
            event.channel_display_name.as_str()
        };
        let notification =
            DesktopNotification::went_live(display_name, &event.title, &event.game_name);
        show(notification)
    }

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    pub(crate) fn show(&self, app: &tauri::AppHandle, engine: &Arc<ChatEngine>) {
        let _: Result<(), std::convert::Infallible> = self.deliver(|notification| {
            crate::desktop_notifications::send_desktop_notification(
                app,
                Arc::downgrade(engine),
                notification,
            );
            Ok(())
        });
    }
}

pub(super) fn mentions_recipient(
    message: &ChannelMessage,
    non_prose_ranges: &[Range<usize>],
    recipient: &MentionRecipient,
    settings: &NotificationSettings,
) -> bool {
    message.chatter_user_id != recipient.user_id
        && contains_mention(&message.text, &recipient.login, non_prose_ranges, settings)
}

#[cfg(test)]
pub(super) fn mention_candidate(
    message: &ChannelMessage,
    non_prose_ranges: &[Range<usize>],
    recipient: &MentionRecipient,
    settings: &NotificationSettings,
    room_is_joined: impl FnOnce() -> bool,
) -> Option<MentionNotification> {
    (mentions_recipient(message, non_prose_ranges, recipient, settings) && room_is_joined())
        .then(|| MentionNotification::from(message))
}

fn contains_mention(
    text: &str,
    login: &str,
    non_prose_ranges: &[Range<usize>],
    settings: &NotificationSettings,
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

fn matches_boundaries(
    text: &str,
    candidate: &Range<usize>,
    settings: &NotificationSettings,
) -> bool {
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
    use crate::types::{ChatSettings, MentionAlertMode, Stream, WentLiveChannel};
    use serde_json::json;

    #[test]
    fn defaults_match_whole_logins_in_prose() {
        let settings: NotificationSettings = serde_json::from_value(json!({})).unwrap();
        assert!(!settings.desktop_enabled);
        assert!(settings.mentions_enabled);
        assert!(!settings.went_live_enabled);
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
        let mut settings: NotificationSettings = serde_json::from_value(json!({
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
        let settings = engine.state.lock().unwrap().notification_settings.clone();
        let mention = mention_candidate(&message, &[], &recipient, &settings, || joined);
        match engine.insert_live_message(ProviderId::TWITCH, message, mention) {
            super::super::ingress::IngestOutcome::Accepted(alert) => alert,
            super::super::ingress::IngestOutcome::Rejected => None,
        }
    }

    #[test]
    fn records_survive_failures_and_chat_eviction_for_one_signed_in_session() {
        let settings = ChatSettings {
            message_limit: 1,
            ..Default::default()
        };
        let engine = ChatEngine::new(settings);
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

        engine.configure_notifications(NotificationSettings {
            desktop_enabled: true,
            ..Default::default()
        });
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
        let engine = ChatEngine::new(ChatSettings::default());
        let mut notifications = NotificationSettings {
            desktop_enabled: true,
            mention_alert_mode: MentionAlertMode::OpenChatsOnly,
            ..Default::default()
        };
        engine.configure_notifications(notifications.clone());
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

        notifications.mention_alert_mode = MentionAlertMode::OnlyWhenUnfocused;
        engine.configure_notifications(notifications.clone());
        let alert = ingest(&engine, message("other", "4", "sender", "@maya"), true).unwrap();
        assert_eq!(alert.deliver(|| true, |_| Err("called")), Ok(()));
        assert_eq!(alert.deliver(|| false, |_| Err("called")), Err("called"));

        notifications.mentions_enabled = false;
        engine.configure_notifications(notifications);
        assert!(ingest(&engine, message("other", "5", "sender", "@maya"), true).is_none());
        assert_eq!(
            engine
                .mention_notifications_for(crate::chat::ProviderId::TWITCH)
                .len(),
            5
        );
    }

    fn channel_status(
        id: &str,
        login: &str,
        display_name: &str,
        stream: Option<(&str, &str, &str)>,
    ) -> ChannelStatus {
        let stream = stream.map(|(stream_id, title, game_name)| Stream {
            game_id: "g".into(),
            game_name: game_name.into(),
            id: stream_id.into(),
            language: "en".into(),
            is_mature: false,
            started_at: "2026-12-13T12:00:00Z".into(),
            tags: Vec::new(),
            thumbnail_url: String::new(),
            title: title.into(),
            user_id: id.into(),
            user_name: display_name.into(),
            user_login: login.into(),
            viewer_count: 100,
        });
        ChannelStatus {
            broadcaster_id: id.into(),
            login: login.into(),
            display_name: display_name.into(),
            profile_image_url: String::new(),
            is_live: stream.is_some(),
            is_partner: false,
            is_followed: true,
            is_joined: false,
            is_watched: true,
            stream,
        }
    }

    #[test]
    fn went_live_skips_startup_baseline_dedupes_stream_id_and_respects_toggles() {
        let engine = ChatEngine::new(ChatSettings::default());
        let mut settings = NotificationSettings {
            desktop_enabled: true,
            went_live_enabled: true,
            went_live_channels: vec![
                WentLiveChannel {
                    provider: "twitch".into(),
                    login: "maya".into(),
                },
                WentLiveChannel {
                    provider: "twitch".into(),
                    login: "luna".into(),
                },
            ],
            ..Default::default()
        };
        engine.configure_notifications(settings.clone());

        // First poll establishes in-session baseline: maya is already live, luna is offline,
        // and unconfigured "other" is offline.
        let baseline = HashMap::from([
            (
                "maya".into(),
                channel_status(
                    "1",
                    "maya",
                    "Maya",
                    Some(("s-maya-1", "Already live", "Chat")),
                ),
            ),
            ("luna".into(), channel_status("2", "luna", "Luna", None)),
            ("other".into(), channel_status("3", "other", "Other", None)),
        ]);
        assert!(engine
            .observe_went_live_poll_at(ProviderId::TWITCH, &baseline, "2026-12-13T12:00:00Z")
            .is_empty());
        assert!(engine
            .went_live_notifications_for(ProviderId::TWITCH)
            .is_empty());

        // luna and unconfigured other go live; only luna fires.
        let poll_two = HashMap::from([
            (
                "maya".into(),
                channel_status(
                    "1",
                    "maya",
                    "Maya",
                    Some(("s-maya-1", "Already live", "Chat")),
                ),
            ),
            (
                "luna".into(),
                channel_status(
                    "2",
                    "luna",
                    "Luna",
                    Some(("s-luna-1", "Evening stream", "Hollow Knight")),
                ),
            ),
            (
                "other".into(),
                channel_status(
                    "3",
                    "other",
                    "Other",
                    Some(("s-other-1", "Unwatched", "Art")),
                ),
            ),
        ]);
        let alerts =
            engine.observe_went_live_poll_at(ProviderId::TWITCH, &poll_two, "2026-12-13T12:01:00Z");
        assert_eq!(alerts.len(), 1);
        let mut delivered = None;
        alerts[0]
            .deliver(|notification| {
                delivered = Some(notification);
                Ok::<_, ()>(())
            })
            .unwrap();
        assert_eq!(
            delivered.unwrap(),
            DesktopNotification {
                title: "Luna went live".into(),
                body: "Evening stream".into(),
            }
        );
        let records = engine.went_live_notifications_for(ProviderId::TWITCH);
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].channel_login, "luna");
        assert_eq!(records[0].stream_id, "s-luna-1");

        // luna briefly drops offline and returns with the SAME stream id -> deduplicated.
        let poll_drop = HashMap::from([
            ("maya".into(), channel_status("1", "maya", "Maya", None)),
            ("luna".into(), channel_status("2", "luna", "Luna", None)),
        ]);
        assert!(engine
            .observe_went_live_poll_at(ProviderId::TWITCH, &poll_drop, "2026-12-13T12:02:00Z")
            .is_empty());
        let poll_flap = HashMap::from([
            ("maya".into(), channel_status("1", "maya", "Maya", None)),
            (
                "luna".into(),
                channel_status(
                    "2",
                    "luna",
                    "Luna",
                    Some(("s-luna-1", "Reconnected", "Hollow Knight")),
                ),
            ),
        ]);
        assert!(engine
            .observe_went_live_poll_at(ProviderId::TWITCH, &poll_flap, "2026-12-13T12:03:00Z")
            .is_empty());
        assert_eq!(
            engine.went_live_notifications_for(ProviderId::TWITCH).len(),
            1
        );

        // Desktop notifications off, went_live_enabled still on: maya starts a NEW stream
        // -> recorded in session list, no desktop alert emitted.
        settings.desktop_enabled = false;
        engine.configure_notifications(settings.clone());
        let poll_session_only = HashMap::from([
            (
                "maya".into(),
                channel_status("1", "maya", "Maya", Some(("s-maya-2", "", "Art"))),
            ),
            (
                "luna".into(),
                channel_status(
                    "2",
                    "luna",
                    "Luna",
                    Some(("s-luna-1", "Reconnected", "Hollow Knight")),
                ),
            ),
        ]);
        assert!(engine
            .observe_went_live_poll_at(
                ProviderId::TWITCH,
                &poll_session_only,
                "2026-12-13T12:04:00Z"
            )
            .is_empty());
        let records = engine.went_live_notifications_for(ProviderId::TWITCH);
        assert_eq!(records.len(), 2);
        assert_eq!(records[1].channel_login, "maya");
        assert_eq!(records[1].stream_id, "s-maya-2");

        // Adding a newly watched channel: already-live "guest_live" skips, offline "guest_off" fires when live.
        settings.desktop_enabled = true;
        settings.went_live_channels.push(WentLiveChannel {
            provider: "twitch".into(),
            login: "guest_live".into(),
        });
        settings.went_live_channels.push(WentLiveChannel {
            provider: "twitch".into(),
            login: "guest_off".into(),
        });
        engine.configure_notifications(settings);
        engine.seed_went_live_channel(ProviderId::TWITCH, "guest_live", Some("s-guest-1"));
        engine.seed_went_live_channel(ProviderId::TWITCH, "guest_off", None);

        let poll_guests = HashMap::from([
            (
                "guest_live".into(),
                channel_status(
                    "4",
                    "guest_live",
                    "GuestLive",
                    Some(("s-guest-1", "Hi", "")),
                ),
            ),
            (
                "guest_off".into(),
                channel_status("5", "guest_off", "GuestOff", Some(("s-guest-2", "", ""))),
            ),
        ]);
        let alerts = engine.observe_went_live_poll_at(
            ProviderId::TWITCH,
            &poll_guests,
            "2026-12-13T12:05:00Z",
        );
        assert_eq!(alerts.len(), 1);
        let mut delivered = None;
        alerts[0]
            .deliver(|notification| {
                delivered = Some(notification);
                Ok::<_, ()>(())
            })
            .unwrap();
        assert_eq!(
            delivered.unwrap(),
            DesktopNotification {
                title: "GuestOff went live".into(),
                body: "Now live on Twitch".into(),
            }
        );

        engine.shutdown();
        assert!(engine
            .went_live_notifications_for(ProviderId::TWITCH)
            .is_empty());
    }
}
