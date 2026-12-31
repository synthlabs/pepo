use super::timeline::{ChatTimelineEntry, SystemMessageSegment};
use super::ProviderId;
use crate::chat_history_db::PersistedTimelineEntry;
use crate::types::{ChannelMessage, ChannelMessageTranslationUpdate};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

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

    pub fn matches_channel(&self, channel_id: &str, channel_login: &str) -> bool {
        match self {
            Self::All => true,
            Self::Channel {
                channel_id: scope_id,
                channel_login: scope_login,
            } => {
                (!scope_id.is_empty() && !channel_id.is_empty() && scope_id == channel_id)
                    || (!scope_login.is_empty()
                        && !channel_login.is_empty()
                        && scope_login.eq_ignore_ascii_case(channel_login))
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

#[derive(Debug, Default)]
pub struct HydrateRoomOutcome {
    pub hydrated_entries: Vec<ChatTimelineEntry>,
    pub existing_entries: Vec<ChatTimelineEntry>,
}

#[derive(Debug, Default)]
pub struct RoomSnapshot {
    pub messages: Vec<ChatTimelineEntry>,
    pub oldest_cursor: Option<i64>,
    pub has_more: bool,
}

#[derive(Debug)]
pub struct RoomFrontEntry {
    pub entry: ChatTimelineEntry,
    pub persisted_entry_id: Option<i64>,
    pub has_older_persisted: bool,
}

#[cfg(feature = "memory-diagnostics")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HistoryDiagnostics {
    pub unjoined_channels: usize,
    pub unjoined_messages: usize,
    pub badge_refs: usize,
    pub badge_bytes: usize,
}

pub trait MessageRepository: Send {
    fn insert(
        &mut self,
        provider: ProviderId,
        message: ChatTimelineEntry,
    ) -> Option<ChatTimelineEntry>;
    fn insert_with_persistence(
        &mut self,
        provider: ProviderId,
        message: ChatTimelineEntry,
        _persisted: bool,
    ) -> Option<ChatTimelineEntry> {
        self.insert(provider, message)
    }
    fn history(&self, provider: ProviderId, login: &str) -> Vec<ChatTimelineEntry>;
    fn room_snapshot(&self, provider: ProviderId, login: &str) -> RoomSnapshot {
        RoomSnapshot {
            messages: self.history(provider, login),
            oldest_cursor: None,
            has_more: false,
        }
    }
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
    #[allow(clippy::too_many_arguments)]
    fn translation_candidates(
        &self,
        provider: ProviderId,
        login: &str,
        after: u64,
        before: u64,
        newest: bool,
        limit: usize,
        include_deleted: bool,
    ) -> Vec<ChannelMessage>;
    fn mark_message_deleted(
        &mut self,
        provider: ProviderId,
        broadcaster_id: &str,
        login: &str,
        message_id: &str,
    ) -> bool;
    fn mark_user_messages_deleted(
        &mut self,
        provider: ProviderId,
        broadcaster_id: &str,
        login: &str,
        target_user_id: &str,
        target_login: &str,
    ) -> usize;
    fn clear_room(&mut self, provider: ProviderId, broadcaster_id: &str, login: &str) -> bool;
    fn message_deleted(&self, provider: ProviderId, login: &str, message_id: &str) -> bool;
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
    fn retained_rooms(&self) -> Vec<(ProviderId, String)> {
        Vec::new()
    }
    fn resolve_broadcaster_id(&self, _provider: ProviderId, _login: &str) -> Option<String> {
        None
    }
    fn logins_for_broadcaster(&self, _provider: ProviderId, _broadcaster_id: &str) -> Vec<String> {
        Vec::new()
    }
    fn evict_room(&mut self, _provider: ProviderId, _broadcaster_id: &str) -> bool {
        false
    }
    fn clear_provider(&mut self, _provider: ProviderId) -> bool {
        false
    }
    fn room_len(&self, _provider: ProviderId, _broadcaster_id: &str, _login: &str) -> usize {
        0
    }
    fn room_front_entry(
        &self,
        _provider: ProviderId,
        _broadcaster_id: &str,
        _login: &str,
    ) -> Option<RoomFrontEntry> {
        None
    }
    fn mark_room_pagination(
        &mut self,
        _provider: ProviderId,
        _broadcaster_id: &str,
        _front_message_id: &str,
        _front_entry_id: Option<i64>,
        _has_more: bool,
    ) {
    }
    fn hydrate_room(
        &mut self,
        _provider: ProviderId,
        _broadcaster_id: &str,
        _login: &str,
        _hydrated: Vec<PersistedTimelineEntry>,
        _page_has_more: bool,
        _cursor: &mut u64,
    ) -> HydrateRoomOutcome {
        HydrateRoomOutcome::default()
    }
    #[cfg(feature = "memory-diagnostics")]
    fn diagnostics(
        &self,
        _joined_logins: &HashMap<ProviderId, HashSet<String>>,
    ) -> HistoryDiagnostics {
        HistoryDiagnostics::default()
    }
    fn clear(&mut self);
}

struct Entry {
    message: ChatTimelineEntry,
    bytes: usize,
    persisted_entry_id: Option<i64>,
    persisted: bool,
}

#[derive(Default)]
struct RoomHistory {
    entries: VecDeque<Entry>,
    has_older_persisted: bool,
}

#[derive(Default)]
struct ProviderRooms {
    rooms: HashMap<String, RoomHistory>,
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
    fn room_history(&self, provider: ProviderId, login: &str) -> Option<&RoomHistory> {
        let provider = self.providers.get(&provider)?;
        let id = provider.logins.get(&login.to_lowercase())?;
        provider.rooms.get(id)
    }

    fn room(&self, provider: ProviderId, login: &str) -> Option<&VecDeque<Entry>> {
        self.room_history(provider, login).map(|room| &room.entries)
    }

    fn room_history_mut_by_identity(
        &mut self,
        provider: ProviderId,
        broadcaster_id: &str,
        login: &str,
    ) -> Option<&mut RoomHistory> {
        let provider = self.providers.get_mut(&provider)?;
        if !broadcaster_id.is_empty() && provider.rooms.contains_key(broadcaster_id) {
            return provider.rooms.get_mut(broadcaster_id);
        }
        let id = provider.logins.get(&login.to_lowercase())?.clone();
        provider.rooms.get_mut(&id)
    }

    fn room_mut_by_identity(
        &mut self,
        provider: ProviderId,
        broadcaster_id: &str,
        login: &str,
    ) -> Option<&mut VecDeque<Entry>> {
        self.room_history_mut_by_identity(provider, broadcaster_id, login)
            .map(|room| &mut room.entries)
    }

    fn trim(&mut self) {
        for room in self
            .providers
            .values_mut()
            .flat_map(|provider| provider.rooms.values_mut())
        {
            while room.entries.len() > self.metrics.history_limit_per_channel {
                let entry = room.entries.pop_front().unwrap();
                if entry.persisted {
                    room.has_older_persisted = true;
                }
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
        message: ChatTimelineEntry,
    ) -> Option<ChatTimelineEntry> {
        self.insert_with_persistence(provider, message, false)
    }
    fn insert_with_persistence(
        &mut self,
        provider: ProviderId,
        mut message: ChatTimelineEntry,
        persisted: bool,
    ) -> Option<ChatTimelineEntry> {
        let provider = self.providers.entry(provider).or_default();
        let room = provider
            .rooms
            .entry(message.broadcaster_id().to_owned())
            .or_default();
        if room
            .entries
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
        if room.entries.is_empty() {
            self.metrics.channels_with_history += 1;
        }
        provider.logins.insert(
            message.login().to_lowercase(),
            message.broadcaster_id().to_owned(),
        );
        let bytes = estimated_entry_bytes(&message);
        let accepted = message.clone();
        room.entries.push_back(Entry {
            message,
            bytes,
            persisted_entry_id: None,
            persisted,
        });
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
    fn room_snapshot(&self, provider: ProviderId, login: &str) -> RoomSnapshot {
        let Some(room) = self.room_history(provider, login) else {
            return RoomSnapshot::default();
        };
        RoomSnapshot {
            messages: room
                .entries
                .iter()
                .map(|entry| entry.message.clone())
                .collect(),
            oldest_cursor: room
                .entries
                .front()
                .and_then(|entry| entry.persisted_entry_id),
            has_more: room.has_older_persisted,
        }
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
                room.entries
                    .iter()
                    .filter(|entry| entry.message.matches_user(user_id, &target.login))
                    .map(|entry| entry.message.clone())
                    .collect()
            }
            UserHistoryScope::All => {
                let mut entries: Vec<_> = provider
                    .rooms
                    .values()
                    .flat_map(|room| room.entries.iter())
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
        room.entries
            .iter()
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
        include_deleted: bool,
    ) -> Vec<ChannelMessage> {
        let Some(room) = self.room(provider, login) else {
            return vec![];
        };
        let eligible = |message: &&ChannelMessage| {
            message.index > after
                && message.index < before
                && message.translation.is_none()
                && (include_deleted || !message.deleted)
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
    fn mark_message_deleted(
        &mut self,
        provider: ProviderId,
        broadcaster_id: &str,
        login: &str,
        message_id: &str,
    ) -> bool {
        let Some(room) = self.room_mut_by_identity(provider, broadcaster_id, login) else {
            return false;
        };
        let Some(entry) = room.iter_mut().find(|entry| {
            entry
                .message
                .as_chat()
                .is_some_and(|chat| chat.message_id == message_id)
        }) else {
            return false;
        };
        let ChatTimelineEntry::Chat(chat) = &mut entry.message else {
            return false;
        };
        if chat.deleted {
            return false;
        }
        chat.deleted = true;
        true
    }
    fn mark_user_messages_deleted(
        &mut self,
        provider: ProviderId,
        broadcaster_id: &str,
        login: &str,
        target_user_id: &str,
        target_login: &str,
    ) -> usize {
        let Some(room) = self.room_mut_by_identity(provider, broadcaster_id, login) else {
            return 0;
        };
        let mut marked = 0;
        for entry in room.iter_mut() {
            if let ChatTimelineEntry::Chat(chat) = &mut entry.message {
                if !chat.deleted && matches_moderation_author(chat, target_user_id, target_login) {
                    chat.deleted = true;
                    marked += 1;
                }
            }
        }
        marked
    }
    fn clear_room(&mut self, provider: ProviderId, broadcaster_id: &str, login: &str) -> bool {
        let Some(room) = self.room_history_mut_by_identity(provider, broadcaster_id, login) else {
            return false;
        };
        room.has_older_persisted = false;
        if room.entries.is_empty() {
            return false;
        }
        let removed = room.entries.len();
        let bytes: usize = room.entries.iter().map(|entry| entry.bytes).sum();
        room.entries.clear();
        self.metrics.channels_with_history = self.metrics.channels_with_history.saturating_sub(1);
        self.metrics.retained_messages = self.metrics.retained_messages.saturating_sub(removed);
        self.metrics.estimated_history_bytes =
            self.metrics.estimated_history_bytes.saturating_sub(bytes);
        true
    }
    fn message_deleted(&self, provider: ProviderId, login: &str, message_id: &str) -> bool {
        self.room(provider, login)
            .into_iter()
            .flatten()
            .filter_map(|entry| entry.message.as_chat())
            .find(|message| message.message_id == message_id)
            .is_some_and(|message| message.deleted)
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
        let Some(entry) = room.entries.iter_mut().find(|e| {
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
            .flat_map(|room| room.entries.iter())
            .filter(|entry| entry.message.timestamp_generation() != generation)
            .map(|entry| entry.message.timestamp().to_owned())
            .collect()
    }

    fn refresh_timestamp_labels(&mut self, generation: u64, labels: &HashMap<String, String>) {
        for entry in self
            .providers
            .values_mut()
            .flat_map(|provider| provider.rooms.values_mut())
            .flat_map(|room| room.entries.iter_mut())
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
    fn retained_rooms(&self) -> Vec<(ProviderId, String)> {
        let mut rooms = Vec::new();
        for (&provider, provider_rooms) in &self.providers {
            for (broadcaster_id, room) in &provider_rooms.rooms {
                if !room.entries.is_empty() {
                    rooms.push((provider, broadcaster_id.clone()));
                }
            }
        }
        rooms
    }
    fn resolve_broadcaster_id(&self, provider: ProviderId, login: &str) -> Option<String> {
        self.providers
            .get(&provider)?
            .logins
            .get(&login.to_ascii_lowercase())
            .cloned()
    }
    fn logins_for_broadcaster(&self, provider: ProviderId, broadcaster_id: &str) -> Vec<String> {
        let Some(provider_rooms) = self.providers.get(&provider) else {
            return Vec::new();
        };
        let mut logins: Vec<String> = provider_rooms
            .logins
            .iter()
            .filter(|(_, id)| id.as_str() == broadcaster_id)
            .map(|(login, _)| login.clone())
            .collect();
        if let Some(room) = provider_rooms.rooms.get(broadcaster_id) {
            if let Some(last) = room.entries.back() {
                let login = last.message.login().to_ascii_lowercase();
                if !login.is_empty() && !logins.iter().any(|existing| existing == &login) {
                    logins.push(login);
                }
            }
        }
        logins
    }
    fn evict_room(&mut self, provider: ProviderId, broadcaster_id: &str) -> bool {
        let Some(provider_rooms) = self.providers.get_mut(&provider) else {
            return false;
        };
        let Some(room) = provider_rooms.rooms.remove(broadcaster_id) else {
            return false;
        };
        provider_rooms.next_chat_sequences.remove(broadcaster_id);
        provider_rooms
            .logins
            .retain(|_, id| id.as_str() != broadcaster_id);
        if !room.entries.is_empty() {
            let bytes: usize = room.entries.iter().map(|entry| entry.bytes).sum();
            self.metrics.channels_with_history =
                self.metrics.channels_with_history.saturating_sub(1);
            self.metrics.retained_messages = self
                .metrics
                .retained_messages
                .saturating_sub(room.entries.len());
            self.metrics.estimated_history_bytes =
                self.metrics.estimated_history_bytes.saturating_sub(bytes);
        }
        true
    }
    fn clear_provider(&mut self, provider: ProviderId) -> bool {
        let Some(provider_rooms) = self.providers.remove(&provider) else {
            return false;
        };
        let mut cleared_any = false;
        for room in provider_rooms.rooms.into_values() {
            if !room.entries.is_empty() {
                cleared_any = true;
                let bytes: usize = room.entries.iter().map(|entry| entry.bytes).sum();
                self.metrics.channels_with_history =
                    self.metrics.channels_with_history.saturating_sub(1);
                self.metrics.retained_messages = self
                    .metrics
                    .retained_messages
                    .saturating_sub(room.entries.len());
                self.metrics.estimated_history_bytes =
                    self.metrics.estimated_history_bytes.saturating_sub(bytes);
            }
        }
        cleared_any
    }
    fn room_len(&self, provider: ProviderId, broadcaster_id: &str, login: &str) -> usize {
        let Some(provider_rooms) = self.providers.get(&provider) else {
            return 0;
        };
        if !broadcaster_id.is_empty() {
            if let Some(room) = provider_rooms.rooms.get(broadcaster_id) {
                return room.entries.len();
            }
        }
        provider_rooms
            .logins
            .get(&login.to_ascii_lowercase())
            .and_then(|id| provider_rooms.rooms.get(id))
            .map_or(0, |room| room.entries.len())
    }
    fn room_front_entry(
        &self,
        provider: ProviderId,
        broadcaster_id: &str,
        login: &str,
    ) -> Option<RoomFrontEntry> {
        let provider_rooms = self.providers.get(&provider)?;
        let room = (!broadcaster_id.is_empty())
            .then(|| provider_rooms.rooms.get(broadcaster_id))
            .flatten()
            .or_else(|| {
                provider_rooms
                    .logins
                    .get(&login.to_ascii_lowercase())
                    .and_then(|id| provider_rooms.rooms.get(id))
            })?;
        let front = room.entries.front()?;
        Some(RoomFrontEntry {
            entry: front.message.clone(),
            persisted_entry_id: front.persisted_entry_id,
            has_older_persisted: room.has_older_persisted,
        })
    }
    fn mark_room_pagination(
        &mut self,
        provider: ProviderId,
        broadcaster_id: &str,
        front_message_id: &str,
        front_entry_id: Option<i64>,
        has_more: bool,
    ) {
        let Some(room) = self
            .providers
            .get_mut(&provider)
            .and_then(|provider_rooms| provider_rooms.rooms.get_mut(broadcaster_id))
        else {
            return;
        };
        if has_more {
            room.has_older_persisted = true;
        }
        if let (Some(entry_id), Some(front)) = (front_entry_id, room.entries.front_mut()) {
            if front.message.message_id() == front_message_id {
                front.persisted_entry_id = Some(entry_id);
                front.persisted = true;
            }
        }
    }
    fn hydrate_room(
        &mut self,
        provider: ProviderId,
        broadcaster_id: &str,
        login: &str,
        hydrated: Vec<PersistedTimelineEntry>,
        page_has_more: bool,
        cursor: &mut u64,
    ) -> HydrateRoomOutcome {
        if hydrated.is_empty() || broadcaster_id.is_empty() {
            return HydrateRoomOutcome::default();
        }

        let limit = self.metrics.history_limit_per_channel;
        let provider_rooms = self.providers.entry(provider).or_default();
        let (existing_entries, previous_has_older) = if let Some(previous) =
            provider_rooms.rooms.remove(broadcaster_id)
        {
            if !previous.entries.is_empty() {
                let removed_bytes: usize = previous.entries.iter().map(|entry| entry.bytes).sum();
                self.metrics.channels_with_history =
                    self.metrics.channels_with_history.saturating_sub(1);
                self.metrics.retained_messages = self
                    .metrics
                    .retained_messages
                    .saturating_sub(previous.entries.len());
                self.metrics.estimated_history_bytes = self
                    .metrics
                    .estimated_history_bytes
                    .saturating_sub(removed_bytes);
            }
            (
                previous.entries.into_iter().collect::<Vec<_>>(),
                previous.has_older_persisted,
            )
        } else {
            (Vec::new(), false)
        };

        let existing_identities: HashSet<(std::mem::Discriminant<ChatTimelineEntry>, String)> =
            existing_entries
                .iter()
                .map(|entry| {
                    (
                        std::mem::discriminant(&entry.message),
                        entry.message.message_id().to_owned(),
                    )
                })
                .collect();

        let mut merged: Vec<(bool, Option<i64>, bool, ChatTimelineEntry)> =
            Vec::with_capacity(hydrated.len() + existing_entries.len());
        let mut seen_hydrated: HashSet<(std::mem::Discriminant<ChatTimelineEntry>, String)> =
            HashSet::with_capacity(hydrated.len());
        for persisted in hydrated {
            let key = (
                std::mem::discriminant(&persisted.entry),
                persisted.entry.message_id().to_owned(),
            );
            if existing_identities.contains(&key) || !seen_hydrated.insert(key) {
                continue;
            }
            merged.push((true, Some(persisted.entry_id), true, persisted.entry));
        }
        for entry in existing_entries {
            merged.push((
                false,
                entry.persisted_entry_id,
                entry.persisted,
                entry.message,
            ));
        }

        let mut has_older_persisted = page_has_more || previous_has_older;
        if merged.len() > limit {
            let drop_count = merged.len() - limit;
            if merged
                .iter()
                .take(drop_count)
                .any(|(_, _, persisted, _)| *persisted)
            {
                has_older_persisted = true;
            }
            merged.drain(..drop_count);
        }

        let mut next_sequence = 0u64;
        let mut entries = VecDeque::with_capacity(merged.len());
        let mut outcome = HydrateRoomOutcome::default();
        let mut total_bytes = 0usize;

        if !login.is_empty() {
            provider_rooms
                .logins
                .insert(login.to_ascii_lowercase(), broadcaster_id.to_owned());
        }

        for (is_hydrated, persisted_entry_id, persisted, mut entry) in merged {
            *cursor += 1;
            entry.set_index(*cursor);
            if let ChatTimelineEntry::Chat(chat) = &mut entry {
                chat.channel_sequence = next_sequence;
                next_sequence += 1;
            }
            if !entry.login().is_empty() {
                provider_rooms.logins.insert(
                    entry.login().to_ascii_lowercase(),
                    broadcaster_id.to_owned(),
                );
            }
            let bytes = estimated_entry_bytes(&entry);
            total_bytes += bytes;
            if is_hydrated {
                outcome.hydrated_entries.push(entry.clone());
            } else {
                outcome.existing_entries.push(entry.clone());
            }
            entries.push_back(Entry {
                message: entry,
                bytes,
                persisted_entry_id,
                persisted,
            });
        }

        provider_rooms
            .next_chat_sequences
            .insert(broadcaster_id.to_owned(), next_sequence);
        if !entries.is_empty() {
            self.metrics.channels_with_history += 1;
            self.metrics.retained_messages += entries.len();
            self.metrics.estimated_history_bytes += total_bytes;
            provider_rooms.rooms.insert(
                broadcaster_id.to_owned(),
                RoomHistory {
                    entries,
                    has_older_persisted,
                },
            );
        }

        outcome
    }
    #[cfg(feature = "memory-diagnostics")]
    fn diagnostics(
        &self,
        joined_logins: &HashMap<ProviderId, HashSet<String>>,
    ) -> HistoryDiagnostics {
        let mut stats = HistoryDiagnostics::default();
        for (provider_id, provider_rooms) in &self.providers {
            let joined = joined_logins.get(provider_id);
            let joined_ids: HashSet<&str> = joined
                .into_iter()
                .flat_map(|logins| logins.iter())
                .filter_map(|login| provider_rooms.logins.get(login).map(String::as_str))
                .collect();
            for (broadcaster_id, room) in &provider_rooms.rooms {
                if room.entries.is_empty() {
                    continue;
                }
                let is_joined = joined_ids.contains(broadcaster_id.as_str())
                    || joined.is_some_and(|logins| {
                        room.entries.back().is_some_and(|entry| {
                            logins.contains(&entry.message.login().to_ascii_lowercase())
                        })
                    });
                if !is_joined {
                    stats.unjoined_channels += 1;
                    stats.unjoined_messages += room.entries.len();
                }
                for entry in &room.entries {
                    if let Some(chat) = entry.message.as_chat() {
                        stats.badge_refs += chat.badges.len();
                        stats.badge_bytes += estimated_badge_vec_bytes(chat.badges.capacity());
                    }
                }
            }
        }
        stats
    }
    fn clear(&mut self) {
        self.providers.clear();
        self.metrics = StoreMetrics {
            history_limit_per_channel: self.metrics.history_limit_per_channel,
            ..Default::default()
        };
    }
}

fn matches_moderation_author(
    message: &ChannelMessage,
    target_user_id: &str,
    target_login: &str,
) -> bool {
    if !target_user_id.is_empty() && !message.chatter_user_id.is_empty() {
        return message.chatter_user_id == target_user_id;
    }
    !target_login.is_empty()
        && !message.chatter_user_login.is_empty()
        && message
            .chatter_user_login
            .eq_ignore_ascii_case(target_login)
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
pub(crate) fn estimated_badge_vec_bytes(capacity: usize) -> usize {
    capacity * std::mem::size_of::<Arc<crate::types::BadgeRef>>()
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
        + estimated_badge_vec_bytes(m.badges.capacity());
    for fragment in &m.fragments {
        bytes += match fragment {
            Fragment::Text(f) => f.text.capacity(),
            Fragment::Cheer(f) => f.text.capacity(),
            Fragment::Mention(f) => {
                strings(&[&f.text, &f.login])
                    + f.user_id.as_ref().map_or(0, String::capacity)
                    + f.display_name.as_ref().map_or(0, String::capacity)
            }
            Fragment::Emote(_) => 0,
        };
    }
    if let Some(t) = &m.translation {
        bytes += strings(&[&t.source_language, &t.target_language, &t.translated_text]);
    }
    bytes
}

#[cfg(test)]
mod eviction_tests {
    use super::*;

    fn test_entry(broadcaster_id: &str, login: &str, id: &str, user_id: &str) -> ChatTimelineEntry {
        let msg: ChannelMessage = serde_json::from_value(serde_json::json!({
            "ts": "2026-12-19T00:00:00Z",
            "broadcaster_user_id": broadcaster_id,
            "broadcaster_user_login": login,
            "broadcaster_user_name": login,
            "chatter_user_id": user_id,
            "chatter_user_login": "chatter",
            "chatter_user_name": "Chatter",
            "message_id": id,
            "text": "hello world",
            "fragments": [],
            "message_type": "text",
            "badges": [],
            "color": "#ffffff",
            "translation": null,
            "index": 0,
            "channel_sequence": 0
        }))
        .unwrap();
        ChatTimelineEntry::Chat(msg)
    }

    #[test]
    fn evict_room_removes_history_updates_metrics_and_drops_from_user_history_all() {
        let mut repo = MemoryRepository::new(10);
        repo.insert(ProviderId::TWITCH, test_entry("b1", "alpha", "m1", "u1"));
        repo.insert(ProviderId::TWITCH, test_entry("b1", "alpha", "m2", "u1"));
        repo.insert(ProviderId::TWITCH, test_entry("b2", "beta", "m3", "u1"));

        let before = repo.metrics();
        assert_eq!(before.channels_with_history, 2);
        assert_eq!(before.retained_messages, 3);
        assert!(before.estimated_history_bytes > 0);
        assert_eq!(
            repo.resolve_broadcaster_id(ProviderId::TWITCH, "ALPHA"),
            Some("b1".into())
        );

        assert!(repo.evict_room(ProviderId::TWITCH, "b1"));
        assert!(!repo.evict_room(ProviderId::TWITCH, "b1"));

        let after = repo.metrics();
        assert_eq!(after.channels_with_history, 1);
        assert_eq!(after.retained_messages, 1);
        assert!(after.estimated_history_bytes < before.estimated_history_bytes);
        assert!(after.estimated_history_bytes > 0);
        assert!(repo.history(ProviderId::TWITCH, "alpha").is_empty());
        assert_eq!(
            repo.resolve_broadcaster_id(ProviderId::TWITCH, "alpha"),
            None
        );
        assert_eq!(
            repo.retained_rooms(),
            vec![(ProviderId::TWITCH, "b2".into())]
        );

        let target = UserHistoryTarget {
            user_id: Some("u1".into()),
            login: "chatter".into(),
        };
        let remaining_ids: Vec<_> = repo
            .user_history(ProviderId::TWITCH, &UserHistoryScope::All, &target)
            .into_iter()
            .map(|entry| entry.message_id().to_owned())
            .collect();
        assert_eq!(remaining_ids, vec!["m3"]);

        // Re-inserting into an evicted room resets sequence cleanly and updates metrics.
        let reinserted = repo
            .insert(ProviderId::TWITCH, test_entry("b1", "alpha", "m4", "u1"))
            .unwrap();
        assert_eq!(reinserted.as_chat().unwrap().channel_sequence, 0);
        assert_eq!(repo.metrics().channels_with_history, 2);
        assert_eq!(repo.metrics().retained_messages, 2);
    }
}

#[cfg(all(test, feature = "memory-diagnostics"))]
mod diagnostics_tests {
    use super::*;
    use crate::badgemanager::Badge;
    use crate::types::BadgeRef;

    fn chat_entry(
        broadcaster_id: &str,
        login: &str,
        id: &str,
        badges: Vec<Arc<BadgeRef>>,
    ) -> ChatTimelineEntry {
        let mut msg: ChannelMessage = serde_json::from_value(serde_json::json!({
            "ts": "2026-12-19T00:00:00Z",
            "broadcaster_user_id": broadcaster_id,
            "broadcaster_user_login": login,
            "broadcaster_user_name": login,
            "chatter_user_id": "chatter-1",
            "chatter_user_login": "chatter",
            "chatter_user_name": "Chatter",
            "message_id": id,
            "text": "hi",
            "fragments": [],
            "message_type": "text",
            "badges": [],
            "color": "#ffffff",
            "translation": null,
            "index": 0,
            "channel_sequence": 0
        }))
        .unwrap();
        msg.badges = badges;
        ChatTimelineEntry::Chat(msg)
    }

    #[test]
    fn memory_repository_diagnostics_reports_unjoined_history_and_badges() {
        let mut repo = MemoryRepository::new(10);
        let badge = Arc::new(BadgeRef {
            set_id: "subscriber".into(),
            id: "12".into(),
            info: "12".into(),
            badge: Arc::new(Badge {
                set_id: "subscriber".into(),
                id: "12".into(),
                image_url_1x: "https://static-cdn.jtvnw.net/badges/v1/sub/1".into(),
                image_url_2x: "https://static-cdn.jtvnw.net/badges/v1/sub/2".into(),
                image_url_4x: "https://static-cdn.jtvnw.net/badges/v1/sub/3".into(),
                title: "1-Year Subscriber".into(),
                description: "Subscribed for 12 months".into(),
            }),
        });
        repo.insert(
            ProviderId::TWITCH,
            chat_entry("b1", "joined_room", "m1", vec![badge.clone()]),
        );
        repo.insert(
            ProviderId::TWITCH,
            chat_entry("b2", "left_room", "m2", vec![badge.clone(), badge]),
        );
        repo.insert(
            ProviderId::TWITCH,
            chat_entry("b2", "left_room", "m3", Vec::new()),
        );

        let joined = HashMap::from([(ProviderId::TWITCH, HashSet::from(["joined_room".into()]))]);
        let stats = repo.diagnostics(&joined);
        assert_eq!(stats.unjoined_channels, 1);
        assert_eq!(stats.unjoined_messages, 2);
        assert_eq!(stats.badge_refs, 3);
        assert_eq!(stats.badge_bytes, 3 * std::mem::size_of::<Arc<BadgeRef>>());
    }
}
