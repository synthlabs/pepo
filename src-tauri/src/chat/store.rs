use super::timeline::{ChatTimelineEntry, SystemMessageSegment};
use super::ProviderId;
use crate::types::{ChannelMessage, ChannelMessageTranslationUpdate};
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize, specta::Type)]
pub struct UserHistoryTarget {
    pub user_id: Option<String>,
    pub login: String,
}

impl UserHistoryTarget {
    pub fn matches_author(&self, user_id: &str, login: &str) -> bool {
        match self.user_id.as_deref().filter(|value| !value.is_empty()) {
            Some(id) => user_id == id,
            None => {
                !self.login.is_empty()
                    && !login.is_empty()
                    && login.eq_ignore_ascii_case(&self.login)
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize, specta::Type)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum UserHistoryScope {
    Channel {
        channel_id: String,
        channel_login: String,
    },
    All,
}

impl UserHistoryScope {
    pub fn matches_channel_login(&self, login: &str) -> bool {
        match self {
            Self::All => true,
            Self::Channel { channel_login, .. } => {
                !channel_login.is_empty() && channel_login.eq_ignore_ascii_case(login)
            }
        }
    }

    pub fn matches_entry(&self, entry: &ChatTimelineEntry) -> bool {
        match self {
            Self::All => true,
            Self::Channel {
                channel_id,
                channel_login,
            } => entry.matches_channel(channel_id, channel_login),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageAuthor {
    pub broadcaster_id: String,
    pub user_id: String,
    pub login: String,
}

#[derive(Clone, Debug, Default, serde::Serialize, specta::Type)]
pub struct StoreMetrics {
    pub channels_with_history: usize,
    pub retained_messages: usize,
    pub estimated_history_bytes: usize,
    pub history_limit_per_channel: usize,
}

pub trait MessageRepository: Send {
    fn insert(
        &mut self,
        provider: ProviderId,
        message: ChatTimelineEntry,
    ) -> Option<ChatTimelineEntry>;
    fn history(&self, provider: ProviderId, login: &str) -> Vec<ChatTimelineEntry>;
    fn user_history(
        &self,
        provider: ProviderId,
        scope: &UserHistoryScope,
        target: &UserHistoryTarget,
    ) -> Vec<ChatTimelineEntry>;
    fn message_author(
        &self,
        provider: ProviderId,
        login: &str,
        message_id: &str,
    ) -> Option<MessageAuthor>;
    fn last_matching_user_message_ts(
        &self,
        provider: ProviderId,
        broadcaster_id: &str,
        user_id: &str,
        normalized_text: &str,
    ) -> Option<String>;
    fn translation_candidates(
        &self,
        provider: ProviderId,
        login: &str,
        after: u64,
        before: u64,
        newest: bool,
        limit: usize,
    ) -> Vec<ChannelMessage>;
    fn update(
        &mut self,
        provider: ProviderId,
        login: &str,
        update: &ChannelMessageTranslationUpdate,
    ) -> bool;
    fn set_limit(&mut self, limit: usize);
    fn stale_timestamps(&self, generation: u64) -> HashSet<String>;
    fn refresh_timestamp_labels(&mut self, generation: u64, labels: &HashMap<String, String>);
    fn metrics(&self) -> StoreMetrics;
    fn clear(&mut self);
}

struct Entry {
    message: ChatTimelineEntry,
    bytes: usize,
}

#[derive(Default)]
struct ProviderRooms {
    rooms: HashMap<String, VecDeque<Entry>>,
    logins: HashMap<String, String>,
    next_chat_sequences: HashMap<String, u64>,
}

pub struct MemoryRepository {
    providers: HashMap<ProviderId, ProviderRooms>,
    metrics: StoreMetrics,
}

impl MemoryRepository {
    pub fn new(limit: usize) -> Self {
        Self {
            providers: HashMap::new(),
            metrics: StoreMetrics {
                history_limit_per_channel: limit.max(1),
                ..Default::default()
            },
        }
    }
    fn room(&self, provider: ProviderId, login: &str) -> Option<&VecDeque<Entry>> {
        let provider = self.providers.get(&provider)?;
        let id = provider.logins.get(&login.to_lowercase())?;
        provider.rooms.get(id)
    }

    fn trim(&mut self) {
        for room in self
            .providers
            .values_mut()
            .flat_map(|provider| provider.rooms.values_mut())
        {
            while room.len() > self.metrics.history_limit_per_channel {
                let entry = room.pop_front().unwrap();
                self.metrics.retained_messages -= 1;
                self.metrics.estimated_history_bytes -= entry.bytes;
            }
        }
    }
}

impl MessageRepository for MemoryRepository {
    fn insert(
        &mut self,
        provider: ProviderId,
        mut message: ChatTimelineEntry,
    ) -> Option<ChatTimelineEntry> {
        let provider = self.providers.entry(provider).or_default();
        let room = provider
            .rooms
            .entry(message.broadcaster_id().to_owned())
            .or_default();
        if room
            .iter()
            .any(|entry| entry.message.same_identity(&message))
        {
            return None;
        }
        if let ChatTimelineEntry::Chat(chat) = &mut message {
            let sequence = provider
                .next_chat_sequences
                .entry(chat.broadcaster_user_id.clone())
                .or_default();
            chat.channel_sequence = *sequence;
            *sequence += 1;
        }
        if room.is_empty() {
            self.metrics.channels_with_history += 1;
        }
        provider.logins.insert(
            message.login().to_lowercase(),
            message.broadcaster_id().to_owned(),
        );
        let bytes = estimated_entry_bytes(&message);
        let accepted = message.clone();
        room.push_back(Entry { message, bytes });
        self.metrics.retained_messages += 1;
        self.metrics.estimated_history_bytes += bytes;
        self.trim();
        Some(accepted)
    }
    fn history(&self, provider: ProviderId, login: &str) -> Vec<ChatTimelineEntry> {
        self.room(provider, login)
            .into_iter()
            .flatten()
            .map(|entry| entry.message.clone())
            .collect()
    }
    fn user_history(
        &self,
        provider: ProviderId,
        scope: &UserHistoryScope,
        target: &UserHistoryTarget,
    ) -> Vec<ChatTimelineEntry> {
        let Some(provider) = self.providers.get(&provider) else {
            return Vec::new();
        };
        let user_id = target.user_id.as_deref();
        match scope {
            UserHistoryScope::Channel {
                channel_id,
                channel_login,
            } => {
                let room = (!channel_id.is_empty())
                    .then(|| provider.rooms.get(channel_id))
                    .flatten()
                    .or_else(|| {
                        provider
                            .logins
                            .get(&channel_login.to_lowercase())
                            .and_then(|id| provider.rooms.get(id))
                    });
                let Some(room) = room else {
                    return Vec::new();
                };
                room.iter()
                    .filter(|entry| entry.message.matches_user(user_id, &target.login))
                    .map(|entry| entry.message.clone())
                    .collect()
            }
            UserHistoryScope::All => {
                let mut entries: Vec<_> = provider
                    .rooms
                    .values()
                    .flat_map(|room| room.iter())
                    .filter(|entry| entry.message.matches_user(user_id, &target.login))
                    .map(|entry| entry.message.clone())
                    .collect();
                entries.sort_by_key(ChatTimelineEntry::index);
                entries
            }
        }
    }
    fn message_author(
        &self,
        provider: ProviderId,
        login: &str,
        message_id: &str,
    ) -> Option<MessageAuthor> {
        let room = self.room(provider, login)?;
        room.iter()
            .filter_map(|entry| entry.message.as_chat())
            .find(|message| message.message_id == message_id)
            .map(|message| MessageAuthor {
                broadcaster_id: message.broadcaster_user_id.clone(),
                user_id: message.chatter_user_id.clone(),
                login: message.chatter_user_login.clone(),
            })
    }
    fn last_matching_user_message_ts(
        &self,
        provider: ProviderId,
        broadcaster_id: &str,
        user_id: &str,
        normalized_text: &str,
    ) -> Option<String> {
        if normalized_text.is_empty() {
            return None;
        }
        let room = self.providers.get(&provider)?.rooms.get(broadcaster_id)?;
        room.iter()
            .rev()
            .filter_map(|entry| entry.message.as_chat())
            .find(|message| {
                message.chatter_user_id == user_id && message.text.trim() == normalized_text
            })
            .map(|message| message.ts.clone())
    }
    fn translation_candidates(
        &self,
        provider: ProviderId,
        login: &str,
        after: u64,
        before: u64,
        newest: bool,
        limit: usize,
    ) -> Vec<ChannelMessage> {
        let Some(room) = self.room(provider, login) else {
            return vec![];
        };
        let eligible = |message: &&ChannelMessage| {
            message.index > after
                && message.index < before
                && message.translation.is_none()
                && crate::types::translation_input_from_fragments(&message.fragments).is_some()
        };
        if newest {
            room.iter()
                .rev()
                .filter_map(|entry| entry.message.as_chat())
                .filter(eligible)
                .take(limit)
                .cloned()
                .collect()
        } else {
            room.iter()
                .filter_map(|entry| entry.message.as_chat())
                .filter(eligible)
                .take(limit)
                .cloned()
                .collect()
        }
    }
    fn update(
        &mut self,
        provider: ProviderId,
        login: &str,
        update: &ChannelMessageTranslationUpdate,
    ) -> bool {
        let Some(provider) = self.providers.get_mut(&provider) else {
            return false;
        };
        let Some(room) = provider
            .logins
            .get(login)
            .and_then(|id| provider.rooms.get_mut(id))
        else {
            return false;
        };
        let Some(entry) = room.iter_mut().find(|e| {
            e.message
                .as_chat()
                .is_some_and(|m| m.message_id == update.message_id)
        }) else {
            return false;
        };
        let ChatTimelineEntry::Chat(message) = &mut entry.message else {
            return false;
        };
        if message.translation.as_ref() == Some(&update.translation) {
            return false;
        }
        self.metrics.estimated_history_bytes -= entry.bytes;
        message.translation = Some(update.translation.clone());
        entry.bytes = estimated_entry_bytes(&entry.message);
        self.metrics.estimated_history_bytes += entry.bytes;
        true
    }
    fn stale_timestamps(&self, generation: u64) -> HashSet<String> {
        self.providers
            .values()
            .flat_map(|provider| provider.rooms.values())
            .flatten()
            .filter(|entry| entry.message.timestamp_generation() != generation)
            .map(|entry| entry.message.timestamp().to_owned())
            .collect()
    }

    fn refresh_timestamp_labels(&mut self, generation: u64, labels: &HashMap<String, String>) {
        for entry in self
            .providers
            .values_mut()
            .flat_map(|provider| provider.rooms.values_mut())
            .flatten()
        {
            if entry.message.timestamp_generation() == generation {
                continue;
            }
            if let Some(label) = labels.get(entry.message.timestamp()) {
                entry.message.set_timestamp_label(label.clone(), generation);
                self.metrics.estimated_history_bytes -= entry.bytes;
                entry.bytes = estimated_entry_bytes(&entry.message);
                self.metrics.estimated_history_bytes += entry.bytes;
            }
        }
    }

    fn set_limit(&mut self, limit: usize) {
        self.metrics.history_limit_per_channel = limit.max(1);
        self.trim();
    }
    fn metrics(&self) -> StoreMetrics {
        self.metrics.clone()
    }
    fn clear(&mut self) {
        self.providers.clear();
        self.metrics = StoreMetrics {
            history_limit_per_channel: self.metrics.history_limit_per_channel,
            ..Default::default()
        };
    }
}

pub fn estimated_entry_bytes(entry: &ChatTimelineEntry) -> usize {
    let ChatTimelineEntry::System(m) = entry else {
        return estimated_message_bytes(entry.as_chat().unwrap())
            + std::mem::size_of::<ChatTimelineEntry>()
            - std::mem::size_of::<ChannelMessage>();
    };
    std::mem::size_of::<ChatTimelineEntry>()
        + strings(&[
            &m.ts,
            &m.formatted_time,
            &m.message_id,
            &m.broadcaster_user_id,
            &m.broadcaster_user_login,
            &m.broadcaster_user_name,
        ])
        + m.segments.capacity() * std::mem::size_of::<SystemMessageSegment>()
        + m.segments
            .iter()
            .map(|segment| match segment {
                SystemMessageSegment::Text { text } | SystemMessageSegment::Emphasis { text } => {
                    text.capacity()
                }
                SystemMessageSegment::User {
                    user_id,
                    login,
                    display_name,
                } => strings(&[user_id, login, display_name]),
                SystemMessageSegment::Link { text, url } => strings(&[text, url]),
            })
            .sum::<usize>()
}

fn strings(values: &[&String]) -> usize {
    values.iter().map(|s| s.capacity()).sum()
}
fn string_vec(values: &Vec<String>) -> usize {
    values.capacity() * std::mem::size_of::<String>()
        + values.iter().map(String::capacity).sum::<usize>()
}
pub fn estimated_message_bytes(m: &ChannelMessage) -> usize {
    use crate::message::Fragment;
    let mut bytes = std::mem::size_of::<ChannelMessage>()
        + strings(&[
            &m.ts,
            &m.formatted_time,
            &m.broadcaster_user_id,
            &m.broadcaster_user_name,
            &m.broadcaster_user_login,
            &m.chatter_user_id,
            &m.chatter_user_name,
            &m.chatter_user_login,
            &m.message_id,
            &m.text,
            &m.color,
        ])
        + m.fragments.capacity() * std::mem::size_of::<Fragment>()
        + m.badges.capacity() * std::mem::size_of::<crate::types::BadgeRef>();
    for fragment in &m.fragments {
        bytes += match fragment {
            Fragment::Text(f) => f.text.capacity(),
            Fragment::Cheer(f) => f.text.capacity(),
            Fragment::Mention(f) => {
                strings(&[&f.text, &f.login])
                    + f.user_id.as_ref().map_or(0, String::capacity)
                    + f.display_name.as_ref().map_or(0, String::capacity)
            }
            Fragment::Emote(f) => {
                let e = &f.emote;
                strings(&[
                    &e.id,
                    &e.name,
                    &e.tier,
                    &e.emote_type,
                    &e.emote_set_id,
                    &e.url,
                    &e.provider,
                    &e.scope,
                ]) + string_vec(&e.format)
                    + string_vec(&e.scale)
                    + string_vec(&e.theme_mode)
            }
        };
    }
    for badge in &m.badges {
        bytes += strings(&[&badge.set_id, &badge.id, &badge.info]);
        // Badge metadata is owned by the history record as well.
        let b = &badge.badge;
        bytes += strings(&[
            &b.set_id,
            &b.id,
            &b.image_url_1x,
            &b.image_url_2x,
            &b.image_url_4x,
            &b.title,
            &b.description,
        ]);
    }
    if let Some(t) = &m.translation {
        bytes += strings(&[&t.source_language, &t.target_language, &t.translated_text]);
    }
    bytes
}
