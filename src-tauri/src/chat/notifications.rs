use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use linkify::LinkFinder;

use serde::{Deserialize, Serialize};

use super::{ChatEngine, ProviderId};
use crate::desktop_notifications::DesktopNotification;
use crate::message::Fragment;
use crate::types::{BadgeRef, ChannelMessage, ChannelStatus, NotificationSettings};

pub const SESSION_NOTIFICATIONS_KEY: &str = "session_notifications";

/// A snapshot of the message that triggered a mention in the current session.
#[derive(Clone, Debug, PartialEq)]
pub struct MentionNotification {
    pub timestamp: String,
    pub formatted_time: String,
    pub channel_id: String,
    pub channel_login: String,
    pub channel_display_name: String,
    pub sender_id: String,
    pub sender_login: String,
    pub sender_name: String,
    pub sender_color: String,
    pub badges: Vec<Arc<BadgeRef>>,
    pub message_id: String,
    pub text: String,
    pub fragments: Vec<Fragment>,
}

impl From<&ChannelMessage> for MentionNotification {
    fn from(message: &ChannelMessage) -> Self {
        let channel_display_name = if message.broadcaster_user_name.trim().is_empty() {
            message.broadcaster_user_login.clone()
        } else {
            message.broadcaster_user_name.clone()
        };
        Self {
            timestamp: message.ts.clone(),
            formatted_time: message.formatted_time.clone(),
            channel_id: message.broadcaster_user_id.clone(),
            channel_login: message.broadcaster_user_login.clone(),
            channel_display_name,
            sender_id: message.chatter_user_id.clone(),
            sender_login: message.chatter_user_login.clone(),
            sender_name: message.chatter_user_name.clone(),
            sender_color: message.color.clone(),
            badges: message.badges.clone(),
            message_id: message.message_id.clone(),
            text: message.text.clone(),
            fragments: message.fragments.clone(),
        }
    }
}

/// A snapshot of a channel going live during the current session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoLiveNotification {
    pub timestamp: String,
    pub formatted_time: String,
    pub channel_id: String,
    pub channel_login: String,
    pub channel_display_name: String,
    pub profile_image_url: String,
    pub stream_id: String,
    pub title: String,
    pub game_name: String,
    pub started_at: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct SessionMentionNotification {
    pub sequence: u64,
    pub provider: String,
    pub timestamp: String,
    pub formatted_time: String,
    pub channel_id: String,
    pub channel_login: String,
    pub channel_display_name: String,
    pub sender_id: String,
    pub sender_login: String,
    pub sender_name: String,
    pub sender_color: String,
    pub badges: Vec<Arc<BadgeRef>>,
    pub message_id: String,
    pub text: String,
    pub fragments: Vec<Fragment>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct SessionGoLiveNotification {
    pub sequence: u64,
    pub provider: String,
    pub timestamp: String,
    pub formatted_time: String,
    pub channel_id: String,
    pub channel_login: String,
    pub channel_display_name: String,
    pub profile_image_url: String,
    pub stream_id: String,
    pub title: String,
    pub game_name: String,
    pub started_at: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SessionNotification {
    Mention(SessionMentionNotification),
    GoLive(SessionGoLiveNotification),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct SessionNotificationsState {
    pub latest_sequence: u64,
    pub last_read_sequence: u64,
    pub seen_sequences: Vec<u64>,
    pub items: Vec<SessionNotification>,
}

#[derive(Default)]
pub(super) struct SessionNotifications {
    next_sequence: u64,
    last_read_sequence: u64,
    seen_sequences: BTreeSet<u64>,
    items: Vec<SessionNotification>,
    seen_mentions: HashSet<(ProviderId, String, String)>,
    mentions: HashMap<ProviderId, Vec<Arc<MentionNotification>>>,
    go_live_baselined: HashMap<ProviderId, bool>,
    go_live_last_stream: HashMap<ProviderId, HashMap<String, Option<String>>>,
    seen_go_live: HashSet<(ProviderId, String, String)>,
    go_live: HashMap<ProviderId, Vec<Arc<GoLiveNotification>>>,
}

impl SessionNotifications {
    fn next_sequence(&mut self) -> u64 {
        self.next_sequence += 1;
        self.next_sequence
    }

    pub(super) fn record_mention(
        &mut self,
        provider: ProviderId,
        mention: MentionNotification,
        seen_at_arrival: bool,
    ) -> Option<(u64, Arc<MentionNotification>)> {
        let key = (
            provider,
            mention.channel_id.clone(),
            mention.message_id.clone(),
        );
        if !self.seen_mentions.insert(key) {
            return None;
        }
        let sequence = self.next_sequence();
        if seen_at_arrival {
            self.seen_sequences.insert(sequence);
        }
        self.items
            .push(SessionNotification::Mention(SessionMentionNotification {
                sequence,
                provider: provider.as_str().to_owned(),
                timestamp: mention.timestamp.clone(),
                formatted_time: mention.formatted_time.clone(),
                channel_id: mention.channel_id.clone(),
                channel_login: mention.channel_login.clone(),
                channel_display_name: mention.channel_display_name.clone(),
                sender_id: mention.sender_id.clone(),
                sender_login: mention.sender_login.clone(),
                sender_name: mention.sender_name.clone(),
                sender_color: mention.sender_color.clone(),
                badges: mention.badges.clone(),
                message_id: mention.message_id.clone(),
                text: mention.text.clone(),
                fragments: mention.fragments.clone(),
            }));
        let mention = Arc::new(mention);
        self.mentions
            .entry(provider)
            .or_default()
            .push(Arc::clone(&mention));
        Some((sequence, mention))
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
            self.seen_go_live
                .insert((provider, login.clone(), id.clone()));
        }
        self.go_live_last_stream
            .entry(provider)
            .or_default()
            .insert(login, stream_id);
    }

    pub(super) fn observe_directory_poll(
        &mut self,
        provider: ProviderId,
        session_id: u64,
        channels: &HashMap<String, ChannelStatus>,
        settings: &NotificationSettings,
        timestamp: &str,
        formatted_time: &str,
    ) -> (bool, Vec<DesktopGoLive>) {
        let baselined = self.go_live_baselined.entry(provider).or_insert(false);
        let last_stream = self.go_live_last_stream.entry(provider).or_default();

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
                    self.seen_go_live
                        .insert((provider, normalized.clone(), id.clone()));
                }
                last_stream.insert(normalized, stream_id);
            }
            *baselined = true;
            return (false, Vec::new());
        }

        let mut logins: Vec<&String> = channels.keys().collect();
        logins.sort();
        let mut present = HashSet::with_capacity(channels.len());
        let mut recorded = false;
        let mut alerts = Vec::new();
        let mut new_events = Vec::new();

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
                    self.seen_go_live.insert((provider, normalized, stream_id));
                }
                (Some(Some(_)), _, Some(stream_id)) => {
                    self.seen_go_live.insert((provider, normalized, stream_id));
                }
                (Some(None), Some(stream), Some(stream_id)) => {
                    if !settings.go_live_enabled
                        || !settings.watches_channel(provider.as_str(), &normalized)
                    {
                        continue;
                    }
                    if !self
                        .seen_go_live
                        .insert((provider, normalized.clone(), stream_id.clone()))
                    {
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
                    let event = Arc::new(GoLiveNotification {
                        timestamp: timestamp.to_owned(),
                        formatted_time: formatted_time.to_owned(),
                        channel_id,
                        channel_login: normalized,
                        channel_display_name: display_name,
                        profile_image_url: status.profile_image_url.clone(),
                        stream_id,
                        title: stream.title.clone(),
                        game_name: stream.game_name.clone(),
                        started_at: stream.started_at.clone(),
                    });
                    new_events.push(event);
                }
                _ => {}
            }
        }

        last_stream.retain(|login, _| present.contains(login));

        for event in new_events {
            recorded = true;
            let sequence = self.next_sequence();
            self.items
                .push(SessionNotification::GoLive(SessionGoLiveNotification {
                    sequence,
                    provider: provider.as_str().to_owned(),
                    timestamp: event.timestamp.clone(),
                    formatted_time: event.formatted_time.clone(),
                    channel_id: event.channel_id.clone(),
                    channel_login: event.channel_login.clone(),
                    channel_display_name: event.channel_display_name.clone(),
                    profile_image_url: event.profile_image_url.clone(),
                    stream_id: event.stream_id.clone(),
                    title: event.title.clone(),
                    game_name: event.game_name.clone(),
                    started_at: event.started_at.clone(),
                }));
            self.go_live
                .entry(provider)
                .or_default()
                .push(Arc::clone(&event));
            if settings.desktop_enabled {
                alerts.push(DesktopGoLive {
                    provider,
                    session_id,
                    sequence,
                    event,
                });
            }
        }

        (recorded, alerts)
    }

    pub(super) fn mark_item_seen(&mut self, sequence: u64) -> bool {
        if sequence <= self.last_read_sequence || sequence > self.next_sequence {
            return false;
        }
        let exists = self.items.iter().any(|item| match item {
            SessionNotification::Mention(mention) => mention.sequence == sequence,
            SessionNotification::GoLive(go_live) => go_live.sequence == sequence,
        });
        if !exists {
            return false;
        }
        self.seen_sequences.insert(sequence)
    }

    pub(super) fn mark_read(&mut self, up_to_sequence: u64) -> bool {
        let clamped = up_to_sequence.min(self.next_sequence);
        if clamped <= self.last_read_sequence {
            return false;
        }
        self.last_read_sequence = clamped;
        self.seen_sequences.retain(|&sequence| sequence > clamped);
        true
    }

    pub(super) fn clear(&mut self) -> bool {
        let had_items = !self.items.is_empty();
        let unread_changed =
            self.last_read_sequence < self.next_sequence || !self.seen_sequences.is_empty();
        if !had_items && !unread_changed {
            return false;
        }
        self.items.clear();
        self.mentions.clear();
        self.go_live.clear();
        self.seen_sequences.clear();
        self.last_read_sequence = self.next_sequence;
        true
    }

    pub(super) fn relabel_timestamps(&mut self, label: impl Fn(&str) -> String) -> bool {
        if self.items.is_empty() {
            return false;
        }
        for item in &mut self.items {
            match item {
                SessionNotification::Mention(mention) => {
                    mention.formatted_time = label(&mention.timestamp);
                }
                SessionNotification::GoLive(go_live) => {
                    go_live.formatted_time = label(&go_live.timestamp);
                }
            }
        }
        true
    }

    pub(super) fn snapshot(&self) -> SessionNotificationsState {
        SessionNotificationsState {
            latest_sequence: self.next_sequence,
            last_read_sequence: self.last_read_sequence,
            seen_sequences: self.seen_sequences.iter().copied().collect(),
            items: self.items.clone(),
        }
    }

    #[cfg(test)]
    pub(super) fn mentions(&self, provider: ProviderId) -> Vec<Arc<MentionNotification>> {
        self.mentions.get(&provider).cloned().unwrap_or_default()
    }

    pub(super) fn go_live(&self, provider: ProviderId) -> Vec<Arc<GoLiveNotification>> {
        self.go_live.get(&provider).cloned().unwrap_or_default()
    }
}

#[derive(Clone, Debug)]
pub(crate) struct MentionRecipient {
    pub(crate) user_id: String,
    pub(crate) login: String,
}

pub(crate) enum MentionAlert {
    Desktop(DesktopMention),
    SoundOnly,
}

impl MentionAlert {
    pub(crate) fn show(&self, app: &tauri::AppHandle, engine: &Arc<ChatEngine>) {
        match self {
            Self::Desktop(toast) => toast.show(app, engine),
            Self::SoundOnly => {
                crate::desktop_notifications::play_notification_sound(app, Arc::downgrade(engine));
            }
        }
    }

    #[cfg(test)]
    fn into_desktop(self) -> Option<DesktopMention> {
        match self {
            Self::Desktop(toast) => Some(toast),
            Self::SoundOnly => None,
        }
    }
}

pub(crate) struct DesktopMention {
    pub(super) provider: ProviderId,
    pub(super) session_id: u64,
    pub(super) sequence: u64,
    pub(super) mention: Arc<MentionNotification>,
    pub(super) only_when_unfocused: bool,
    pub(super) play_sound: bool,
}

impl DesktopMention {
    fn deliver<E>(
        &self,
        any_window_focused: impl FnOnce() -> bool,
        show: impl FnOnce(DesktopNotification, bool) -> Result<(), E>,
    ) -> Result<(), E> {
        if self.only_when_unfocused && any_window_focused() {
            return Ok(());
        }
        let mention = &self.mention;
        let notification = DesktopNotification::mention(
            self.provider.as_str(),
            &mention.sender_name,
            &mention.channel_login,
            &mention.text,
            self.session_id,
            self.sequence,
        );
        show(notification, self.play_sound)
    }

    pub(crate) fn show(&self, app: &tauri::AppHandle, engine: &Arc<ChatEngine>) {
        use tauri::Manager;

        let _: Result<(), std::convert::Infallible> = self.deliver(
            || {
                app.webview_windows()
                    .values()
                    .any(|window| window.is_focused().unwrap_or(true))
            },
            |notification, play_sound| {
                crate::desktop_notifications::send_desktop_notification(
                    app,
                    Arc::downgrade(engine),
                    notification,
                    play_sound,
                );
                Ok(())
            },
        );
    }
}

pub(crate) struct DesktopGoLive {
    pub(super) provider: ProviderId,
    pub(super) session_id: u64,
    pub(super) sequence: u64,
    pub(super) event: Arc<GoLiveNotification>,
}

impl DesktopGoLive {
    fn deliver<E>(&self, show: impl FnOnce(DesktopNotification) -> Result<(), E>) -> Result<(), E> {
        let event = &self.event;
        let display_name = if event.channel_display_name.trim().is_empty() {
            event.channel_login.as_str()
        } else {
            event.channel_display_name.as_str()
        };
        let notification = DesktopNotification::go_live(
            self.provider.as_str(),
            &event.channel_login,
            display_name,
            &event.title,
            &event.game_name,
            self.session_id,
            self.sequence,
        );
        show(notification)
    }

    pub(crate) fn show(&self, app: &tauri::AppHandle, engine: &Arc<ChatEngine>) {
        let _: Result<(), std::convert::Infallible> = self.deliver(|notification| {
            crate::desktop_notifications::send_desktop_notification(
                app,
                Arc::downgrade(engine),
                notification,
                true,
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

pub(super) fn message_mentions_recipient(
    message: &ChannelMessage,
    recipient: &MentionRecipient,
    settings: &NotificationSettings,
) -> bool {
    let non_prose_ranges = non_prose_ranges_from_fragments(message);
    mentions_recipient(message, &non_prose_ranges, recipient, settings)
}

pub(super) fn non_prose_ranges_from_fragments(message: &ChannelMessage) -> Vec<Range<usize>> {
    let text = message.text.as_str();
    let mut ranges = Vec::new();
    let mut cursor = 0usize;

    for fragment in &message.fragments {
        if cursor >= text.len() {
            break;
        }
        match fragment {
            Fragment::Text(f) => {
                cursor = advance_fragment_cursor(text, cursor, &f.text);
            }
            Fragment::Mention(f) => {
                cursor = advance_fragment_cursor(text, cursor, &f.text);
            }
            Fragment::Cheer(f) => {
                if let Some(span) = find_fragment_span(text, cursor, &f.text) {
                    cursor = span.end;
                    ranges.push(span);
                }
            }
            Fragment::Emote(f) => {
                if let Some(span) = find_fragment_span(text, cursor, &f.emote.name) {
                    cursor = span.end;
                    ranges.push(span);
                }
            }
        }
    }

    ranges
}

fn advance_fragment_cursor(text: &str, cursor: usize, needle: &str) -> usize {
    find_fragment_span(text, cursor, needle).map_or(cursor, |span| span.end)
}

fn find_fragment_span(text: &str, cursor: usize, needle: &str) -> Option<Range<usize>> {
    if needle.is_empty() || cursor >= text.len() {
        return None;
    }
    let slice = &text[cursor..];
    if slice.starts_with(needle) {
        return Some(cursor..cursor + needle.len());
    }
    if let Some(rel) = slice.find(needle) {
        let start = cursor + rel;
        return Some(start..start + needle.len());
    }
    if needle.is_ascii() {
        let needle_bytes = needle.as_bytes();
        let slice_bytes = slice.as_bytes();
        if slice_bytes.len() >= needle_bytes.len() {
            for (rel, _) in slice.char_indices() {
                let end = rel + needle_bytes.len();
                if end > slice_bytes.len() {
                    break;
                }
                if text.is_char_boundary(cursor + end)
                    && slice_bytes[rel..end].eq_ignore_ascii_case(needle_bytes)
                {
                    let start = cursor + rel;
                    return Some(start..start + needle_bytes.len());
                }
            }
        }
    }
    None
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
    use crate::types::{ChatSettings, GoLiveChannel, MentionAlertMode, Stream};
    use serde_json::json;

    #[test]
    fn defaults_match_whole_logins_in_prose() {
        let settings: NotificationSettings = serde_json::from_value(json!({})).unwrap();
        assert!(!settings.desktop_enabled);
        assert!(settings.mentions_enabled);
        assert!(settings.go_live_enabled);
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
            "see https://example.org/path?user=maya#more",
            "contact maya+chat@example.org!",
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
            super::super::ingress::IngestOutcome::Accepted(alert) => {
                alert.and_then(MentionAlert::into_desktop)
            }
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
                |notification, play_sound| {
                    assert_eq!(notification.title, "Viewer mentioned you in #other");
                    assert_eq!(notification.body, "hi maya");
                    assert!(play_sound);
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
        assert_eq!(alert.deliver(|| true, |_, _| Err("called")), Err("called"));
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
        assert_eq!(alert.deliver(|| true, |_, _| Err("called")), Ok(()));
        assert_eq!(alert.deliver(|| false, |_, _| Err("called")), Err("called"));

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
    fn go_live_skips_startup_baseline_dedupes_stream_id_and_respects_toggles() {
        let engine = ChatEngine::new(ChatSettings::default());
        let mut settings = NotificationSettings {
            desktop_enabled: true,
            go_live_enabled: true,
            go_live_channels: vec![
                GoLiveChannel {
                    provider: "twitch".into(),
                    login: "maya".into(),
                },
                GoLiveChannel {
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
            .observe_go_live_poll_at(ProviderId::TWITCH, &baseline, "2026-12-13T12:00:00Z")
            .is_empty());
        assert!(engine
            .go_live_notifications_for(ProviderId::TWITCH)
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
            engine.observe_go_live_poll_at(ProviderId::TWITCH, &poll_two, "2026-12-13T12:01:00Z");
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
                action: Some(
                    crate::desktop_notifications::DesktopNotificationAction::OpenChannel {
                        provider: "twitch".into(),
                        channel_login: "luna".into(),
                        session_id: engine.session_id(),
                        sequence: 1,
                    }
                ),
            }
        );
        let records = engine.go_live_notifications_for(ProviderId::TWITCH);
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].channel_login, "luna");
        assert_eq!(records[0].stream_id, "s-luna-1");

        // luna briefly drops offline and returns with the SAME stream id -> deduplicated.
        let poll_drop = HashMap::from([
            ("maya".into(), channel_status("1", "maya", "Maya", None)),
            ("luna".into(), channel_status("2", "luna", "Luna", None)),
        ]);
        assert!(engine
            .observe_go_live_poll_at(ProviderId::TWITCH, &poll_drop, "2026-12-13T12:02:00Z")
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
            .observe_go_live_poll_at(ProviderId::TWITCH, &poll_flap, "2026-12-13T12:03:00Z")
            .is_empty());
        assert_eq!(
            engine.go_live_notifications_for(ProviderId::TWITCH).len(),
            1
        );

        // Desktop notifications off, go_live_enabled still on: maya starts a NEW stream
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
            .observe_go_live_poll_at(
                ProviderId::TWITCH,
                &poll_session_only,
                "2026-12-13T12:04:00Z"
            )
            .is_empty());
        let records = engine.go_live_notifications_for(ProviderId::TWITCH);
        assert_eq!(records.len(), 2);
        assert_eq!(records[1].channel_login, "maya");
        assert_eq!(records[1].stream_id, "s-maya-2");

        // Adding a newly watched channel: already-live "guest_live" skips, offline "guest_off" fires when live.
        settings.desktop_enabled = true;
        settings.go_live_channels.push(GoLiveChannel {
            provider: "twitch".into(),
            login: "guest_live".into(),
        });
        settings.go_live_channels.push(GoLiveChannel {
            provider: "twitch".into(),
            login: "guest_off".into(),
        });
        engine.configure_notifications(settings);
        engine.seed_go_live_channel(ProviderId::TWITCH, "guest_live", Some("s-guest-1"));
        engine.seed_go_live_channel(ProviderId::TWITCH, "guest_off", None);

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
        let alerts = engine.observe_go_live_poll_at(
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
                action: Some(
                    crate::desktop_notifications::DesktopNotificationAction::OpenChannel {
                        provider: "twitch".into(),
                        channel_login: "guest_off".into(),
                        session_id: engine.session_id(),
                        sequence: 3,
                    }
                ),
            }
        );

        engine.shutdown();
        assert!(engine
            .go_live_notifications_for(ProviderId::TWITCH)
            .is_empty());
    }

    #[test]
    fn session_notifications_sync_order_read_watermark_clear_and_relabel() {
        use std::sync::Mutex;

        let published = Arc::new(Mutex::new(Vec::<SessionNotificationsState>::new()));
        let sink = Arc::clone(&published);
        let engine = ChatEngine::with_publishers(
            ChatSettings::default(),
            None,
            Some(Arc::new(move |snapshot| {
                sink.lock().unwrap().push(snapshot);
            })),
        );

        let mut settings = NotificationSettings {
            go_live_enabled: true,
            go_live_channels: vec![GoLiveChannel {
                provider: "twitch".into(),
                login: "luna".into(),
            }],
            ..Default::default()
        };
        engine.configure_notifications(settings.clone());

        // Seed baseline (luna offline) so the next poll records a go-live notification.
        let baseline = HashMap::from([("luna".into(), channel_status("2", "luna", "Luna", None))]);
        engine.observe_go_live_poll_at(ProviderId::TWITCH, &baseline, "2026-12-13T12:00:00Z");
        assert!(published.lock().unwrap().is_empty());

        let mut mention_msg = message("room", "m1", "sender", "hey @maya");
        mention_msg.color = "#ff55aa".into();
        mention_msg.broadcaster_user_name = "RoomDisplay".into();
        let _ = ingest(&engine, mention_msg, true);

        let mut live_status = channel_status(
            "2",
            "luna",
            "Luna",
            Some(("s-luna-1", "Evening stream", "Hollow Knight")),
        );
        live_status.profile_image_url = "https://cdn.example/luna.png".into();
        let live_poll = HashMap::from([("luna".into(), live_status)]);
        engine.observe_go_live_poll_at(ProviderId::TWITCH, &live_poll, "2026-12-13T12:01:00Z");

        let snapshot = engine.session_notifications_snapshot();
        assert_eq!(snapshot.latest_sequence, 2);
        assert_eq!(snapshot.last_read_sequence, 0);
        assert_eq!(snapshot.items.len(), 2);
        match &snapshot.items[0] {
            SessionNotification::Mention(item) => {
                assert_eq!(item.sequence, 1);
                assert_eq!(item.channel_display_name, "RoomDisplay");
                assert_eq!(item.sender_color, "#ff55aa");
                assert!(!item.formatted_time.is_empty());
                assert_eq!(item.fragments.len(), 1);
            }
            other => panic!("expected mention first, got {other:?}"),
        }
        match &snapshot.items[1] {
            SessionNotification::GoLive(item) => {
                assert_eq!(item.sequence, 2);
                assert_eq!(item.profile_image_url, "https://cdn.example/luna.png");
                assert!(!item.formatted_time.is_empty());
            }
            other => panic!("expected go-live second, got {other:?}"),
        }

        // Mark read up to sequence 1, then 99 (clamped to latest_sequence = 2).
        engine.mark_notifications_read(1);
        assert_eq!(
            engine.session_notifications_snapshot().last_read_sequence,
            1
        );
        engine.mark_notifications_read(99);
        assert_eq!(
            engine.session_notifications_snapshot().last_read_sequence,
            2
        );

        // Changing timestamp style relabels retained items.
        engine.configure(ChatSettings {
            timestamp_style: crate::types::TimestampStyle::Medium,
            ..Default::default()
        });
        let relabeled = engine.session_notifications_snapshot();
        assert_eq!(relabeled.items.len(), 2);

        // Clear empties items while preserving dedupe so re-seeing s-luna-1 does not re-fire.
        engine.clear_notifications();
        let cleared = engine.session_notifications_snapshot();
        assert!(cleared.items.is_empty());
        assert_eq!(cleared.last_read_sequence, cleared.latest_sequence);

        let drop_poll = HashMap::from([("luna".into(), channel_status("2", "luna", "Luna", None))]);
        engine.observe_go_live_poll_at(ProviderId::TWITCH, &drop_poll, "2026-12-13T12:02:00Z");
        engine.observe_go_live_poll_at(ProviderId::TWITCH, &live_poll, "2026-12-13T12:03:00Z");
        assert!(engine.session_notifications_snapshot().items.is_empty());

        settings.go_live_enabled = true;
        engine.configure_notifications(settings);
        engine.shutdown();
        let last = published.lock().unwrap().last().cloned().unwrap();
        assert_eq!(last, SessionNotificationsState::default());
    }

    #[test]
    fn visible_mentions_suppress_alerts_and_unread_while_preserving_other_unread_and_rules() {
        use std::sync::atomic::{AtomicBool, Ordering};

        fn unread_sequences(state: &SessionNotificationsState) -> Vec<u64> {
            state
                .items
                .iter()
                .map(|item| match item {
                    SessionNotification::Mention(m) => m.sequence,
                    SessionNotification::GoLive(w) => w.sequence,
                })
                .filter(|seq| {
                    *seq > state.last_read_sequence && !state.seen_sequences.contains(seq)
                })
                .collect()
        }

        fn ingest_provider(
            engine: &ChatEngine,
            provider: ProviderId,
            mut msg: ChannelMessage,
        ) -> Option<MentionAlert> {
            let recipient = MentionRecipient {
                user_id: "recipient".into(),
                login: "maya".into(),
            };
            let settings = engine.state.lock().unwrap().notification_settings.clone();
            let mentions = mentions_recipient(&msg, &[], &recipient, &settings);
            msg.mentions_current_user = mentions;
            let mention = mentions.then(|| MentionNotification::from(&msg));
            match engine.insert_live_message(provider, msg, mention) {
                super::super::ingress::IngestOutcome::Accepted(alert) => alert,
                super::super::ingress::IngestOutcome::Rejected => None,
            }
        }

        let main_active = Arc::new(AtomicBool::new(true));
        let main_active_probe = Arc::clone(&main_active);
        let engine = ChatEngine::with_publishers_and_visibility(
            ChatSettings::default(),
            None,
            None,
            Some(Arc::new(move || main_active_probe.load(Ordering::Relaxed))),
        );

        let mut settings = NotificationSettings {
            desktop_enabled: true,
            sound_enabled: true,
            mentions_enabled: true,
            mention_alert_mode: MentionAlertMode::EveryJoinedChat,
            visible_mention_alert_mode: crate::types::VisibleMentionAlertMode::Off,
            go_live_enabled: true,
            go_live_channels: vec![GoLiveChannel {
                provider: "twitch".into(),
                login: "luna".into(),
            }],
            ..Default::default()
        };
        engine.configure_notifications(settings.clone());

        // Seed two unrelated unread items: (1) unread mention in #other, (2) go-live for luna.
        let baseline = HashMap::from([("luna".into(), channel_status("2", "luna", "Luna", None))]);
        engine.observe_go_live_poll_at(ProviderId::TWITCH, &baseline, "2026-12-15T12:00:00Z");

        let other_alert = ingest_provider(
            &engine,
            ProviderId::TWITCH,
            message("other", "m-other-1", "sender", "hey @maya"),
        )
        .and_then(MentionAlert::into_desktop)
        .unwrap();
        let mut fired = None;
        other_alert
            .deliver(
                || true,
                |notif, sound| {
                    fired = Some((notif, sound));
                    Ok::<_, ()>(())
                },
            )
            .unwrap();
        assert!(fired.unwrap().1);

        let live_poll = HashMap::from([(
            "luna".into(),
            channel_status("2", "luna", "Luna", Some(("s-luna-1", "Live", "Chat"))),
        )]);
        assert_eq!(
            engine
                .observe_go_live_poll_at(ProviderId::TWITCH, &live_poll, "2026-12-15T12:01:00Z")
                .len(),
            1
        );
        let initial = engine.session_notifications_snapshot();
        assert_eq!(unread_sequences(&initial), vec![1, 2]);
        assert!(initial.seen_sequences.is_empty());

        // Attach main window to #room and mark it visible at the live edge.
        let room = "room";
        let feed = engine.subscribe(FeedScope::Channel(room.into()));
        let req = ChatFeedRequest {
            epoch: engine.feed_context(crate::MAIN_WINDOW_LABEL).epoch,
            revision: 1,
        };
        assert!(engine.begin_request(crate::MAIN_WINDOW_LABEL, &req));
        assert!(engine.attach(crate::MAIN_WINDOW_LABEL, &req, room.into(), feed.id));
        engine.set_visible_live_chat(Some((ProviderId::TWITCH, room.into())));

        // 1) Visible mention with advanced option OFF -> read row, 2 unread remain, alert+sound suppressed,
        //    and chat timeline message keeps mentions_current_user == true.
        let visible_msg = message(room, "m-vis-1", "sender", "hi @maya");
        assert!(ingest_provider(&engine, ProviderId::TWITCH, visible_msg.clone()).is_none());
        let snap = engine.session_notifications_snapshot();
        assert_eq!(snap.items.len(), 3);
        assert_eq!(snap.last_read_sequence, 0);
        assert_eq!(snap.seen_sequences, vec![3]);
        assert_eq!(unread_sequences(&snap), vec![1, 2]);
        let history = engine.history_for(ProviderId::TWITCH, room);
        assert!(history.iter().any(|e| e
            .as_chat()
            .is_some_and(|c| c.message_id == "m-vis-1" && c.mentions_current_user)));

        // Duplicate delivery of visible mention does not duplicate row or re-alert.
        assert!(ingest_provider(&engine, ProviderId::TWITCH, visible_msg).is_none());
        assert_eq!(engine.session_notifications_snapshot().items.len(), 3);

        // 2) VisibleMentionAlertMode::DesktopAlert -> still marked read (2 unread remain),
        //    obeys desktop/sound/mention/focus rules.
        settings.visible_mention_alert_mode = crate::types::VisibleMentionAlertMode::DesktopAlert;
        engine.configure_notifications(settings.clone());

        let alert = ingest_provider(
            &engine,
            ProviderId::TWITCH,
            message(room, "m-vis-2", "sender", "again @maya"),
        )
        .and_then(MentionAlert::into_desktop)
        .unwrap();
        let mut sound_flag = None;
        alert
            .deliver(
                || true,
                |_, play_sound| {
                    sound_flag = Some(play_sound);
                    Ok::<_, ()>(())
                },
            )
            .unwrap();
        assert_eq!(sound_flag, Some(true));
        let snap = engine.session_notifications_snapshot();
        assert_eq!(snap.seen_sequences, vec![3, 4]);
        assert_eq!(unread_sequences(&snap), vec![1, 2]);

        // Sound disabled -> alert fires with play_sound == false, still read.
        settings.sound_enabled = false;
        engine.configure_notifications(settings.clone());
        let alert = ingest_provider(
            &engine,
            ProviderId::TWITCH,
            message(room, "m-vis-3", "sender", "quiet @maya"),
        )
        .and_then(MentionAlert::into_desktop)
        .unwrap();
        let mut sound_flag = None;
        alert
            .deliver(
                || true,
                |_, play_sound| {
                    sound_flag = Some(play_sound);
                    Ok::<_, ()>(())
                },
            )
            .unwrap();
        assert_eq!(sound_flag, Some(false));
        assert_eq!(
            unread_sequences(&engine.session_notifications_snapshot()),
            vec![1, 2]
        );

        // OpenChatsOnly -> alert fires for visible open room, still read.
        settings.sound_enabled = true;
        settings.mention_alert_mode = MentionAlertMode::OpenChatsOnly;
        engine.configure_notifications(settings.clone());
        let alert = ingest_provider(
            &engine,
            ProviderId::TWITCH,
            message(room, "m-vis-4", "sender", "open @maya"),
        )
        .and_then(MentionAlert::into_desktop)
        .unwrap();
        assert_eq!(alert.deliver(|| true, |_, _| Err("fired")), Err("fired"));
        assert_eq!(
            unread_sequences(&engine.session_notifications_snapshot()),
            vec![1, 2]
        );

        // OnlyWhenUnfocused -> suppressed when focused, still read.
        settings.mention_alert_mode = MentionAlertMode::OnlyWhenUnfocused;
        engine.configure_notifications(settings.clone());
        let alert = ingest_provider(
            &engine,
            ProviderId::TWITCH,
            message(room, "m-vis-5", "sender", "focus @maya"),
        )
        .and_then(MentionAlert::into_desktop)
        .unwrap();
        assert_eq!(alert.deliver(|| true, |_, _| Err("fired")), Ok(()));
        assert_eq!(
            unread_sequences(&engine.session_notifications_snapshot()),
            vec![1, 2]
        );

        // Disabled global settings (desktop_enabled = false, then mentions_enabled = false) -> no alert, still read.
        settings.mention_alert_mode = MentionAlertMode::EveryJoinedChat;
        settings.desktop_enabled = false;
        engine.configure_notifications(settings.clone());
        assert!(ingest_provider(
            &engine,
            ProviderId::TWITCH,
            message(room, "m-vis-6", "sender", "no desktop @maya"),
        )
        .is_none());
        assert_eq!(
            unread_sequences(&engine.session_notifications_snapshot()),
            vec![1, 2]
        );

        settings.desktop_enabled = true;
        settings.mentions_enabled = false;
        engine.configure_notifications(settings.clone());
        assert!(ingest_provider(
            &engine,
            ProviderId::TWITCH,
            message(room, "m-vis-7", "sender", "no mentions @maya"),
        )
        .is_none());
        assert_eq!(
            unread_sequences(&engine.session_notifications_snapshot()),
            vec![1, 2]
        );

        // 2b) VisibleMentionAlertMode::SoundOnly -> fires sound-only alert (marked read),
        //     requires mentions_enabled + sound_enabled, and works even when desktop_enabled == false
        //     or mention_alert_mode == OnlyWhenUnfocused.
        settings.mentions_enabled = true;
        settings.sound_enabled = true;
        settings.desktop_enabled = false;
        settings.mention_alert_mode = MentionAlertMode::OnlyWhenUnfocused;
        settings.visible_mention_alert_mode = crate::types::VisibleMentionAlertMode::SoundOnly;
        engine.configure_notifications(settings.clone());
        assert!(matches!(
            ingest_provider(
                &engine,
                ProviderId::TWITCH,
                message(room, "m-vis-sound-1", "sender", "ding @maya"),
            ),
            Some(MentionAlert::SoundOnly)
        ));
        assert_eq!(
            unread_sequences(&engine.session_notifications_snapshot()),
            vec![1, 2]
        );

        settings.sound_enabled = false;
        engine.configure_notifications(settings.clone());
        assert!(ingest_provider(
            &engine,
            ProviderId::TWITCH,
            message(room, "m-vis-sound-2", "sender", "muted @maya"),
        )
        .is_none());

        settings.sound_enabled = true;
        settings.mentions_enabled = false;
        engine.configure_notifications(settings.clone());
        assert!(ingest_provider(
            &engine,
            ProviderId::TWITCH,
            message(room, "m-vis-sound-3", "sender", "mentions off @maya"),
        )
        .is_none());

        // 3) Non-qualifying states with VisibleMentionAlertMode::Off:
        settings.desktop_enabled = true;
        settings.mentions_enabled = true;
        settings.mention_alert_mode = MentionAlertMode::EveryJoinedChat;
        settings.visible_mention_alert_mode = crate::types::VisibleMentionAlertMode::Off;
        engine.configure_notifications(settings.clone());

        // Different provider on same login -> unread + alert fires.
        let kick = ProviderId::new("kick");
        assert!(ingest_provider(
            &engine,
            kick,
            message(room, "m-kick-1", "sender", "other provider @maya"),
        )
        .and_then(MentionAlert::into_desktop)
        .is_some());

        // Different room on same provider -> unread + alert fires.
        assert!(ingest_provider(
            &engine,
            ProviderId::TWITCH,
            message("other", "m-other-2", "sender", "other room @maya"),
        )
        .and_then(MentionAlert::into_desktop)
        .is_some());

        // Main window unfocused or minimized (or auxiliary window focused) -> unread;
        // existing alert rules preserved (fires for EveryJoinedChat, suppressed for OnlyWhenUnfocused when aux focused).
        main_active.store(false, Ordering::Relaxed);
        let unfocused_alert = ingest_provider(
            &engine,
            ProviderId::TWITCH,
            message(room, "m-unfocused-1", "sender", "unfocused @maya"),
        )
        .and_then(MentionAlert::into_desktop)
        .unwrap();
        assert_eq!(
            unfocused_alert.deliver(|| false, |_, _| Err("fired")),
            Err("fired")
        );

        settings.mention_alert_mode = MentionAlertMode::OnlyWhenUnfocused;
        engine.configure_notifications(settings.clone());
        let aux_focused_alert = ingest_provider(
            &engine,
            ProviderId::TWITCH,
            message(room, "m-aux-1", "sender", "aux focused @maya"),
        )
        .and_then(MentionAlert::into_desktop)
        .unwrap();
        // Auxiliary window focused => any_window_focused() is true => OnlyWhenUnfocused suppresses desktop alert,
        // while the mention stays unread because main window is not focused.
        assert_eq!(
            aux_focused_alert.deliver(|| true, |_, _| Err("fired")),
            Ok(())
        );
        settings.mention_alert_mode = MentionAlertMode::EveryJoinedChat;
        engine.configure_notifications(settings.clone());

        // Refocus main window, then scroll away / cover with overlay (visible_live_chat = None) -> unread + alert fires.
        main_active.store(true, Ordering::Relaxed);
        engine.set_visible_live_chat(None);
        let paused_msg = message(room, "m-paused-1", "sender", "paused @maya");
        assert!(ingest_provider(&engine, ProviderId::TWITCH, paused_msg.clone()).is_some());

        // Resume to live edge -> earlier paused mention stays unread; duplicate delivery stays unread;
        // subsequent visible mention is marked seen.
        engine.set_visible_live_chat(Some((ProviderId::TWITCH, room.into())));
        assert!(ingest_provider(&engine, ProviderId::TWITCH, paused_msg).is_none());
        assert!(ingest_provider(
            &engine,
            ProviderId::TWITCH,
            message(room, "m-resumed-1", "sender", "resumed @maya"),
        )
        .is_none());

        // Detaching main window clears visibility so a subsequent mention is unread.
        engine.detach(crate::MAIN_WINDOW_LABEL, &req);
        assert!(ingest_provider(
            &engine,
            ProviderId::TWITCH,
            message(room, "m-after-detach", "sender", "after detach @maya"),
        )
        .is_some());

        // Sequences recorded:
        // 1: m-other-1 (unread), 2: luna go-live (unread),
        // 3..=9: m-vis-1..7 (seen), 10..=12: m-vis-sound-1..3 (seen),
        // 13: m-kick-1 (unread), 14: m-other-2 (unread),
        // 15: m-unfocused-1 (unread), 16: m-aux-1 (unread), 17: m-paused-1 (unread),
        // 18: m-resumed-1 (seen), 19: m-after-detach (unread).
        let snap = engine.session_notifications_snapshot();
        assert_eq!(snap.latest_sequence, 19);
        assert_eq!(
            snap.seen_sequences,
            vec![3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 18]
        );
        assert_eq!(unread_sequences(&snap), vec![1, 2, 13, 14, 15, 16, 17, 19]);

        // Partial mark_read prunes only seen sequences <= watermark.
        engine.mark_notifications_read(14);
        let partial = engine.session_notifications_snapshot();
        assert_eq!(partial.last_read_sequence, 14);
        assert_eq!(partial.seen_sequences, vec![18]);
        assert_eq!(unread_sequences(&partial), vec![15, 16, 17, 19]);

        // Full mark_read clears remaining seen_sequences and unread count.
        engine.mark_notifications_read(19);
        let full = engine.session_notifications_snapshot();
        assert_eq!(full.last_read_sequence, 19);
        assert!(full.seen_sequences.is_empty());
        assert!(unread_sequences(&full).is_empty());

        // Clear empties items and seen_sequences cleanly.
        engine.clear_notifications();
        let cleared = engine.session_notifications_snapshot();
        assert!(cleared.items.is_empty());
        assert!(cleared.seen_sequences.is_empty());
        assert_eq!(cleared.last_read_sequence, 19);
    }

    #[test]
    fn desktop_notification_actions_and_single_item_seen_preserve_other_unread() {
        let engine = ChatEngine::new(ChatSettings::default());
        let settings = NotificationSettings {
            desktop_enabled: true,
            mentions_enabled: true,
            go_live_enabled: true,
            go_live_channels: vec![GoLiveChannel {
                provider: "twitch".into(),
                login: "luna".into(),
            }],
            ..Default::default()
        };
        engine.configure_notifications(settings);

        let baseline = HashMap::from([("luna".into(), channel_status("2", "luna", "Luna", None))]);
        engine.observe_go_live_poll_at(ProviderId::TWITCH, &baseline, "2026-12-15T12:00:00Z");

        // Seq 1: mention in #alpha, Seq 2: go-live for #luna, Seq 3: mention in #beta.
        let alpha_alert =
            ingest(&engine, message("alpha", "m1", "sender", "hi @maya"), true).unwrap();
        let mut alpha_notif = None;
        alpha_alert
            .deliver(
                || false,
                |n, _| {
                    alpha_notif = Some(n);
                    Ok::<_, ()>(())
                },
            )
            .unwrap();
        assert_eq!(
            alpha_notif.unwrap().action,
            Some(
                crate::desktop_notifications::DesktopNotificationAction::OpenChannel {
                    provider: "twitch".into(),
                    channel_login: "alpha".into(),
                    session_id: engine.session_id(),
                    sequence: 1,
                }
            )
        );

        let live_poll = HashMap::from([(
            "luna".into(),
            channel_status("2", "luna", "Luna", Some(("s-luna-1", "Live", "Chat"))),
        )]);
        let live_alerts =
            engine.observe_go_live_poll_at(ProviderId::TWITCH, &live_poll, "2026-12-15T12:01:00Z");
        assert_eq!(live_alerts.len(), 1);
        let mut luna_notif = None;
        live_alerts[0]
            .deliver(|n| {
                luna_notif = Some(n);
                Ok::<_, ()>(())
            })
            .unwrap();
        assert_eq!(
            luna_notif.unwrap().action,
            Some(
                crate::desktop_notifications::DesktopNotificationAction::OpenChannel {
                    provider: "twitch".into(),
                    channel_login: "luna".into(),
                    session_id: engine.session_id(),
                    sequence: 2,
                }
            )
        );

        let _ = ingest(&engine, message("beta", "m2", "sender", "ping @maya"), true).unwrap();

        // Clicking notification #3 marks only #3 seen; #1 and #2 stay unread.
        engine.mark_notification_seen(3);
        let snap = engine.session_notifications_snapshot();
        assert_eq!(snap.last_read_sequence, 0);
        assert_eq!(snap.seen_sequences, vec![3]);

        // Clicking an out-of-range or duplicate sequence is a no-op.
        engine.mark_notification_seen(0);
        engine.mark_notification_seen(99);
        engine.mark_notification_seen(3);
        assert_eq!(
            engine.session_notifications_snapshot().seen_sequences,
            vec![3]
        );

        // Clicking notification #2 adds #2 while keeping #1 unread.
        engine.mark_notification_seen(2);
        assert_eq!(
            engine.session_notifications_snapshot().seen_sequences,
            vec![2, 3]
        );

        // Closing panel (mark_notifications_read) prunes seen_sequences <= watermark.
        engine.mark_notifications_read(3);
        let done = engine.session_notifications_snapshot();
        assert_eq!(done.last_read_sequence, 3);
        assert!(done.seen_sequences.is_empty());
    }
}
