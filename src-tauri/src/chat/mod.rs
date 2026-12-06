pub mod admission;
pub(crate) mod ingress;
pub mod membership;
pub mod moderation;
pub mod notices;
pub mod notifications;
pub mod runtime;
pub mod store;
pub mod timeline;
mod timestamps;
pub mod translation;
pub mod users;

use crate::types::{
    ChannelMessage, ChannelMessageTranslationUpdate, ChatRoomInfo, ChatSettings, TimestampStyle,
};
use admission::{retry_delay, RoomFailure};
pub use ingress::ProviderId;
use ingress::{IngestOutcome, RoomRoute};
use membership::Membership;
use notifications::{DesktopMention, MentionNotification, SessionNotifications};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Instant;
use store::{
    MemoryRepository, MessageAuthor, MessageRepository, StoreMetrics, UserHistoryScope,
    UserHistoryTarget,
};
use timeline::{ChatTimelineEntry, SystemMessage, SystemMessageInput};
use timestamps::{ChatTimestampBatch, ChatTimestampFormat, TimestampFormatter, TimestampLabels};
use tokio::sync::watch;

pub const FEED_CAPACITY: usize = 1024;
pub const DELIVERY_WINDOW: usize = 128;
static NEXT_EPOCH: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, Serialize, specta::Type)]
pub struct ChatFeedContext {
    pub epoch: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, specta::Type)]
pub struct ChatFeedRequest {
    pub epoch: String,
    pub revision: u64,
}

struct FeedOwner {
    epoch: String,
    revision: u64,
    pending: bool,
}

#[derive(Clone, Debug, Serialize, specta::Type)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FeedEvent {
    Users,
    Moderation {
        event: moderation::ModerationEvent,
    },
    Snapshot {
        messages: Vec<ChatTimelineEntry>,
    },
    Message {
        message: ChatTimelineEntry,
    },
    Translation {
        update: ChannelMessageTranslationUpdate,
    },
    Reset {
        messages: Vec<ChatTimelineEntry>,
    },
    Gap {
        after: u64,
        through: u64,
    },
    Unavailable {
        error: String,
    },
}

#[derive(Clone, Debug, Serialize, specta::Type)]
pub struct FeedFrame {
    pub cursor: u64,
    pub event: FeedEvent,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub users: Option<users::UserDirectoryUpdate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timestamp_format: Option<ChatTimestampFormat>,
}

#[derive(Clone, Debug, Default, Serialize, specta::Type, PartialEq, Eq)]
pub struct EngineStatus {
    pub connected: bool,
    pub joined: usize,
    pub eligible: usize,
    pub lingering: usize,
    pub pending: usize,
    pub limited: usize,
    pub failures: Vec<String>,
}

#[derive(Clone)]
pub enum FeedScope {
    Channel(String),
    User {
        scope: UserHistoryScope,
        target: UserHistoryTarget,
    },
    All,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LeaseKind {
    Room(String),
    User,
}

struct Subscriber {
    provider: ProviderId,
    scope: FeedScope,
    queue: VecDeque<Arc<FeedFrame>>,
    in_flight: VecDeque<u64>,
    acknowledged: u64,
    lagged: bool,
}

pub struct RoomLease {
    pub request: ChatFeedRequest,
    pub kind: LeaseKind,
    pub feed_id: u64,
    provider: ProviderId,
}

pub struct EngineState {
    pub active: bool,
    repository: Box<dyn MessageRepository>,
    pub membership: Membership,
    pub directory: HashMap<String, ChatRoomInfo>,
    subscribers: HashMap<u64, Subscriber>,
    pub leases: HashMap<String, RoomLease>,
    owners: HashMap<String, FeedOwner>,
    pub failures: HashMap<String, RoomFailure>,
    cursor: u64,
    next_feed: u64,
    pub settings: ChatSettings,
    pub status: EngineStatus,
    translations: translation::Coordinator,
    notices: HashMap<ProviderId, notices::Subscriptions>,
    notice_ids: HashMap<ProviderId, notices::RecentIds>,
    moderation_ids: HashMap<ProviderId, notices::RecentIds>,
    users: HashMap<ProviderId, users::UserDirectory>,
    notifications: SessionNotifications,
}

pub struct ChatEngine {
    pub state: Mutex<EngineState>,
    changed: watch::Sender<u64>,
    timestamps: TimestampLabels,
}

impl ChatEngine {
    pub fn changes(&self) -> watch::Receiver<u64> {
        self.changed.subscribe()
    }

    pub fn cached_user(
        &self,
        id: Option<&str>,
        login: &str,
        channel: &str,
    ) -> Option<users::CachedUser> {
        self.state
            .lock()
            .unwrap()
            .users
            .get(&ProviderId::TWITCH)?
            .get(id, login, channel)
    }

    pub fn user_cache_clock(&self) -> u64 {
        self.state
            .lock()
            .unwrap()
            .users
            .get(&ProviderId::TWITCH)
            .map_or(0, users::UserDirectory::clock)
    }

    pub fn observe_user_profile(&self, profile: users::UserProfile, started: u64) {
        let mut state = self.state.lock().unwrap();
        if !state.active {
            return;
        }
        let update = state
            .users
            .entry(ProviderId::TWITCH)
            .or_default()
            .observe_profile(profile, started);
        state.cursor += 1;
        state.publish_event(ProviderId::TWITCH, "", FeedEvent::Users, Some(update), None);
        drop(state);
        self.wake();
    }

    pub fn new(settings: ChatSettings) -> Arc<Self> {
        let (changed, _) = watch::channel(0);
        Arc::new(Self {
            timestamps: TimestampLabels::new(&settings),
            state: Mutex::new(EngineState {
                active: true,
                repository: Box::new(MemoryRepository::new(settings.message_limit)),
                membership: Membership::default(),
                directory: HashMap::new(),
                subscribers: HashMap::new(),
                leases: HashMap::new(),
                owners: HashMap::new(),
                failures: HashMap::new(),
                cursor: 0,
                next_feed: 0,
                settings,
                status: EngineStatus::default(),
                translations: translation::Coordinator::default(),
                notices: HashMap::from([(ProviderId::TWITCH, notices::Subscriptions::default())]),
                notice_ids: HashMap::new(),
                moderation_ids: HashMap::new(),
                users: HashMap::new(),
                notifications: SessionNotifications::default(),
            }),
            changed,
        })
    }
    pub fn wake(&self) {
        self.changed
            .send_modify(|value| *value = value.wrapping_add(1));
    }
    pub fn active(&self) -> bool {
        self.state.lock().unwrap().active
    }
    pub fn insert(&self, message: ChannelMessage) -> bool {
        self.insert_entry(ChatTimelineEntry::Chat(message))
    }

    pub fn mention_notifications(&self) -> Vec<Arc<MentionNotification>> {
        self.state
            .lock()
            .unwrap()
            .notifications
            .mentions(ProviderId::TWITCH)
    }

    fn insert_live_message(
        &self,
        provider: ProviderId,
        message: ChannelMessage,
        mention: Option<MentionNotification>,
    ) -> IngestOutcome {
        let mut entry = ChatTimelineEntry::Chat(message);
        self.timestamps.current().label_entry(&mut entry);
        let mut state = self.state.lock().unwrap();
        if !state.insert_entry(provider, entry) {
            return IngestOutcome::Rejected;
        }
        let desktop_mention = mention.and_then(|mention| state.record_mention(provider, mention));
        drop(state);
        self.wake();
        IngestOutcome::Accepted(desktop_mention)
    }

    pub fn notice_roster(&self) -> watch::Receiver<notices::Roster> {
        self.state.lock().unwrap().notices[&ProviderId::TWITCH]
            .roster
            .subscribe()
    }

    pub fn insert_notice(&self, event: notices::NoticeEvent) -> bool {
        self.insert_notice_from(ProviderId::TWITCH, event)
    }

    fn insert_notice_from(&self, provider: ProviderId, event: notices::NoticeEvent) -> bool {
        let formatter = self.timestamps.current();
        let label = formatter.label(&event.timestamp);
        let mut s = self.state.lock().unwrap();
        if !s.active {
            return false;
        }
        let room =
            match event.subscription_generation {
                Some(generation) => {
                    let Some(room) = s.notices.get(&provider).and_then(|notices| {
                        notices.accepts(&event.room.broadcaster_id, generation)
                    }) else {
                        return false;
                    };
                    room
                }
                None => event.room.clone(),
            };
        let id = event.id.clone();
        let Ok(mut message) = SystemMessage::new(room, notices::format_notice(event)) else {
            return false;
        };
        if !s.notice_ids.entry(provider).or_default().admit(&id) {
            return false;
        }
        message.formatted_time = label;
        message.timestamp_generation = formatter.generation;
        let inserted = s.insert_entry(provider, ChatTimelineEntry::System(message));
        drop(s);
        if inserted {
            self.wake();
        }
        inserted
    }

    pub fn moderate(&self, event: moderation::ModerationEvent) -> bool {
        self.moderate_from(ProviderId::TWITCH, event)
    }

    fn moderate_from(&self, provider: ProviderId, event: moderation::ModerationEvent) -> bool {
        let mut s = self.state.lock().unwrap();
        if !s.active
            || !s
                .moderation_ids
                .entry(provider)
                .or_default()
                .admit(&event.notification_id)
        {
            return false;
        }
        let login = event.broadcaster_user_login.to_lowercase();
        s.cursor += 1;
        s.publish_event(
            provider,
            &login,
            FeedEvent::Moderation { event },
            None,
            None,
        );
        drop(s);
        self.wake();
        true
    }

    pub fn insert_system(
        &self,
        room: ChatRoomInfo,
        input: SystemMessageInput,
    ) -> Result<bool, String> {
        let message = SystemMessage::new(room, input)?;
        if !self.active() {
            return Err("chat engine is not running".into());
        }
        Ok(self.insert_entry(ChatTimelineEntry::System(message)))
    }

    fn insert_entry(&self, mut message: ChatTimelineEntry) -> bool {
        self.timestamps.current().label_entry(&mut message);
        let mut s = self.state.lock().unwrap();
        let inserted = s.insert_entry(ProviderId::TWITCH, message);
        drop(s);
        if inserted {
            self.wake();
        }
        inserted
    }
    pub fn translate(&self, login: &str, update: ChannelMessageTranslationUpdate) {
        let mut s = self.state.lock().unwrap();
        if !s.active {
            return;
        }
        s.apply_translation(&RoomRoute::new(ProviderId::TWITCH, login), update);
        drop(s);
        self.wake();
    }
    pub fn subscribe(self: &Arc<Self>, scope: FeedScope) -> FeedSubscription {
        self.subscribe_provider(ProviderId::TWITCH, scope)
    }

    pub(crate) fn subscribe_provider(
        self: &Arc<Self>,
        provider: ProviderId,
        scope: FeedScope,
    ) -> FeedSubscription {
        let changed = self.changed.subscribe();
        let mut s = self.state.lock().unwrap();
        s.next_feed += 1;
        let id = s.next_feed;
        let mut queue = VecDeque::new();
        match &scope {
            FeedScope::Channel(login) => {
                queue.push_back(Arc::new(FeedFrame {
                    cursor: s.cursor,
                    timestamp_format: None,
                    users: Some(s.user_snapshot(provider)),
                    event: FeedEvent::Snapshot {
                        messages: s.repository.history(provider, login),
                    },
                }));
                if let Some(failure) = s
                    .failures
                    .get(login)
                    .filter(|_| provider == ProviderId::TWITCH)
                {
                    queue.push_back(Arc::new(FeedFrame {
                        cursor: s.cursor,
                        timestamp_format: None,
                        users: None,
                        event: FeedEvent::Unavailable {
                            error: failure.reason.clone(),
                        },
                    }));
                }
            }
            FeedScope::User { scope, target } => {
                queue.push_back(Arc::new(FeedFrame {
                    cursor: s.cursor,
                    timestamp_format: None,
                    users: Some(s.user_snapshot(provider)),
                    event: FeedEvent::Snapshot {
                        messages: s.repository.user_history(provider, scope, target),
                    },
                }));
            }
            FeedScope::All => {}
        }
        let acknowledged = s.cursor;
        if s.active {
            s.subscribers.insert(
                id,
                Subscriber {
                    provider,
                    scope,
                    queue,
                    in_flight: VecDeque::new(),
                    acknowledged,
                    lagged: false,
                },
            );
        }
        FeedSubscription {
            engine: Arc::downgrade(self),
            id,
            changed,
        }
    }
    pub fn feed_context(&self, owner: &str) -> ChatFeedContext {
        let mut s = self.state.lock().unwrap();
        let record = s
            .owners
            .entry(owner.to_owned())
            .or_insert_with(|| FeedOwner {
                epoch: NEXT_EPOCH.fetch_add(1, Ordering::Relaxed).to_string(),
                revision: 0,
                pending: false,
            });
        ChatFeedContext {
            epoch: record.epoch.clone(),
        }
    }

    pub fn begin_request(&self, owner: &str, request: &ChatFeedRequest) -> bool {
        let mut s = self.state.lock().unwrap();
        if !s.active || request.revision == 0 || request.revision > 9_007_199_254_740_991 {
            return false;
        }
        let Some(record) = s.owners.get(owner) else {
            return false;
        };
        if record.epoch != request.epoch || record.revision >= request.revision {
            return false;
        }
        s.detach_owner(owner);
        let record = s.owners.get_mut(owner).unwrap();
        record.revision = request.revision;
        record.pending = true;
        drop(s);
        self.wake();
        true
    }

    pub fn attach(
        &self,
        owner: &str,
        request: &ChatFeedRequest,
        login: String,
        feed_id: u64,
    ) -> bool {
        self.attach_room(ProviderId::TWITCH, owner, request, login, feed_id)
    }

    fn attach_room(
        &self,
        provider: ProviderId,
        owner: &str,
        request: &ChatFeedRequest,
        login: String,
        feed_id: u64,
    ) -> bool {
        let mut s = self.state.lock().unwrap();
        if !s.active
            || !s.owners.get(owner).is_some_and(|record| {
                record.epoch == request.epoch
                    && record.revision == request.revision
                    && record.pending
            })
        {
            return false;
        }
        s.owners.get_mut(owner).unwrap().pending = false;
        let cursor = s.cursor;
        s.translations
            .open(RoomRoute::new(provider, &login), cursor);
        if provider == ProviderId::TWITCH {
            s.membership.open(&login);
            if let Some(failure) = s.failures.get_mut(&login) {
                failure.retry_at = Instant::now();
            }
        }
        s.leases.insert(
            owner.to_owned(),
            RoomLease {
                request: request.clone(),
                kind: LeaseKind::Room(login),
                feed_id,
                provider,
            },
        );
        if provider == ProviderId::TWITCH {
            s.refresh_notice_roster();
        }
        drop(s);
        self.wake();
        true
    }
    pub fn attach_user_feed(&self, owner: &str, request: &ChatFeedRequest, feed_id: u64) -> bool {
        let mut s = self.state.lock().unwrap();
        if !s.active
            || !s.owners.get(owner).is_some_and(|record| {
                record.epoch == request.epoch
                    && record.revision == request.revision
                    && record.pending
            })
        {
            return false;
        }
        s.owners.get_mut(owner).unwrap().pending = false;
        s.leases.insert(
            owner.to_owned(),
            RoomLease {
                request: request.clone(),
                kind: LeaseKind::User,
                feed_id,
                provider: ProviderId::TWITCH,
            },
        );
        drop(s);
        self.wake();
        true
    }
    pub fn detach(&self, owner: &str, request: &ChatFeedRequest) {
        let mut s = self.state.lock().unwrap();
        if let Some(record) = s.owners.get_mut(owner) {
            if record.epoch == request.epoch
                && request.revision >= record.revision
                && request.revision <= 9_007_199_254_740_991
            {
                record.revision = request.revision;
                record.pending = false;
                s.detach_owner(owner);
            }
        }
        drop(s);
        self.wake();
    }
    pub fn close_owner(&self, owner: &str) {
        let mut s = self.state.lock().unwrap();
        s.detach_owner(owner);
        s.owners.remove(owner);
        drop(s);
        self.wake();
    }
    pub fn request_active(&self, owner: &str, request: &ChatFeedRequest) -> bool {
        let s = self.state.lock().unwrap();
        s.active
            && s.leases
                .get(owner)
                .is_some_and(|lease| &lease.request == request)
    }

    pub fn acknowledge(&self, owner: &str, request: &ChatFeedRequest, cursor: u64) {
        let mut s = self.state.lock().unwrap();
        let id = s
            .leases
            .get(owner)
            .filter(|lease| &lease.request == request)
            .map(|lease| lease.feed_id);
        if let Some(id) = id {
            s.acknowledge(id, cursor);
        }
        drop(s);
        self.wake();
    }
    pub fn configure(self: &Arc<Self>, settings: ChatSettings) {
        let formatter = self.timestamps.configure(&settings);
        let mut s = self.state.lock().unwrap();
        s.repository.set_limit(settings.message_limit);
        s.settings = settings;
        s.refresh_notice_roster();
        drop(s);
        if let Some(formatter) = formatter {
            self.refresh_timestamp_labels(formatter);
        }
        self.wake();
    }

    pub fn prepare_frame(&self, mut frame: FeedFrame) -> FeedFrame {
        let messages = match &mut frame.event {
            FeedEvent::Message { message } => std::slice::from_mut(message),
            FeedEvent::Snapshot { messages } | FeedEvent::Reset { messages } => {
                messages.as_mut_slice()
            }
            _ => return frame,
        };
        let formatter = self.timestamps.current();
        for message in messages {
            formatter.label_entry(message);
        }
        frame.timestamp_format = Some(formatter.format.clone());
        frame
    }

    pub fn format_timestamp_batch(
        self: &Arc<Self>,
        locale: String,
        style: TimestampStyle,
        timestamps: Vec<String>,
    ) -> ChatTimestampBatch {
        if let Some(formatter) = self.timestamps.refresh_time_zone() {
            self.refresh_timestamp_labels(formatter);
        }
        self.timestamps
            .batch(locale.trim().to_owned(), style, timestamps)
    }

    fn refresh_timestamp_labels(self: &Arc<Self>, formatter: Arc<TimestampFormatter>) {
        let engine = Arc::downgrade(self);
        tauri::async_runtime::spawn_blocking(move || {
            let Some(engine) = engine.upgrade() else {
                return;
            };
            let generation = formatter.generation;
            if engine.timestamps.current().generation != generation {
                return;
            }
            let timestamps = engine
                .state
                .lock()
                .unwrap()
                .repository
                .stale_timestamps(generation);
            let labels = timestamps
                .into_iter()
                .map(|timestamp| {
                    let label = formatter.label(&timestamp);
                    (timestamp, label)
                })
                .collect();
            let mut state = engine.state.lock().unwrap();
            if state.active && engine.timestamps.current().generation == generation {
                state
                    .repository
                    .refresh_timestamp_labels(generation, &labels);
            }
        });
    }
    pub fn history(&self, login: &str) -> Vec<ChatTimelineEntry> {
        self.state
            .lock()
            .unwrap()
            .repository
            .history(ProviderId::TWITCH, login)
    }
    pub fn user_history(
        &self,
        scope: &UserHistoryScope,
        target: &UserHistoryTarget,
    ) -> Vec<ChatTimelineEntry> {
        self.state
            .lock()
            .unwrap()
            .repository
            .user_history(ProviderId::TWITCH, scope, target)
    }
    pub fn metrics(&self) -> StoreMetrics {
        self.state.lock().unwrap().repository.metrics()
    }
    pub fn shutdown(&self) {
        let mut s = self.state.lock().unwrap();
        s.active = false;
        s.translations.shutdown();
        s.repository.clear();
        s.users.clear();
        s.notifications = SessionNotifications::default();
        s.subscribers.clear();
        s.leases.clear();
        s.directory.clear();
        s.owners.clear();
        s.failures.clear();
        s.membership = Membership::default();
        s.refresh_notice_roster();
        drop(s);
        self.wake();
    }
}

impl EngineState {
    pub(super) fn refresh_notice_roster(&mut self) {
        let rooms: Vec<_> = if self.active && self.settings.moderation_notices_enabled {
            self.membership
                .foreground
                .iter()
                .filter(|login| self.membership.selected.contains(*login))
                .filter_map(|login| self.directory.get(login).cloned())
                .collect()
        } else {
            Vec::new()
        };
        self.notices
            .entry(ProviderId::TWITCH)
            .or_default()
            .reconcile(rooms);
    }

    fn user_snapshot(&self, provider: ProviderId) -> users::UserDirectoryUpdate {
        self.users.get(&provider).map_or_else(
            || users::UserDirectoryUpdate::Snapshot { users: Vec::new() },
            users::UserDirectory::snapshot,
        )
    }

    fn insert_entry(&mut self, provider: ProviderId, mut message: ChatTimelineEntry) -> bool {
        if !self.active {
            return false;
        }
        let room = RoomRoute::new(provider, message.login());
        message.set_index(self.cursor + 1);
        let directory = self.users.entry(provider).or_default();
        directory.enrich(&mut message);
        let Some(message) = self.repository.insert(provider, message) else {
            return false;
        };
        self.cursor += 1;
        if let Some(chat) = message.as_chat() {
            self.translations.admit(&room, chat, true);
        }
        let users = directory.observe(&message);
        self.publish_event(
            provider,
            &room.login,
            FeedEvent::Message { message },
            users,
            None,
        );
        true
    }

    fn record_mention(
        &mut self,
        provider: ProviderId,
        mention: MentionNotification,
    ) -> Option<DesktopMention> {
        use crate::types::MentionAlertMode;

        let mention = self.notifications.record_mention(provider, mention)?;
        let mode = self.settings.mention_alert_mode;
        if !self.settings.desktop_mention_notifications
            || (mode == MentionAlertMode::OpenChatsOnly
                && !self.leases.values().any(|lease| {
                    lease.provider == provider
                        && matches!(&lease.kind, LeaseKind::Room(login) if login == &mention.channel_login)
                }))
        {
            return None;
        }
        Some(DesktopMention {
            mention,
            only_when_unfocused: mode == MentionAlertMode::OnlyWhenUnfocused,
        })
    }

    fn apply_translation(&mut self, room: &RoomRoute, update: ChannelMessageTranslationUpdate) {
        // A paused UI can retain messages already evicted by backend retention.
        let author = self
            .repository
            .message_author(room.provider, &room.login, &update.message_id);
        self.repository.update(room.provider, &room.login, &update);
        self.cursor += 1;
        self.publish_event(
            room.provider,
            &room.login,
            FeedEvent::Translation { update },
            None,
            author,
        );
    }

    fn detach_owner(&mut self, owner: &str) {
        if let Some(lease) = self.leases.remove(owner) {
            self.subscribers.remove(&lease.feed_id);
            if let LeaseKind::Room(login) = lease.kind {
                if !self
                    .leases
                    .values()
                    .any(|other| other.provider == lease.provider && matches!(&other.kind, LeaseKind::Room(other_login) if other_login == &login))
                {
                    if lease.provider == ProviderId::TWITCH {
                        self.membership.close(&login);
                    }
                    self.translations.close(&RoomRoute::new(lease.provider, &login));
                }
                if lease.provider == ProviderId::TWITCH {
                    self.refresh_notice_roster();
                }
            }
        }
    }
    pub fn unavailable(&mut self, login: &str, error: String) {
        self.fail_room(login, error, Instant::now());
    }
    pub fn fail_room(&mut self, login: &str, error: String, now: Instant) {
        let previous = self.failures.get(login);
        let changed = previous.is_none_or(|failure| failure.reason != error);
        let attempts = previous.map_or(1, |failure| failure.attempts.saturating_add(1));
        self.failures.insert(
            login.to_owned(),
            RoomFailure {
                reason: error.clone(),
                attempts,
                retry_at: now + retry_delay(attempts),
            },
        );
        if !changed {
            return;
        }
        self.cursor += 1;
        self.publish_event(
            ProviderId::TWITCH,
            login,
            FeedEvent::Unavailable { error },
            None,
            None,
        );
    }
    fn publish_event(
        &mut self,
        provider: ProviderId,
        login: &str,
        event: FeedEvent,
        users: Option<users::UserDirectoryUpdate>,
        translation_author: Option<MessageAuthor>,
    ) {
        let metadata = users.as_ref().map(|users| {
            Arc::new(FeedFrame {
                cursor: self.cursor,
                timestamp_format: None,
                event: FeedEvent::Users,
                users: Some(users.clone()),
            })
        });
        let frame = Arc::new(FeedFrame {
            cursor: self.cursor,
            timestamp_format: None,
            event,
            users,
        });
        for subscriber in self.subscribers.values_mut() {
            if subscriber.provider != provider {
                continue;
            }
            let delivery = match &subscriber.scope {
                FeedScope::Channel(channel) if channel != login => {
                    let Some(metadata) = &metadata else { continue };
                    metadata
                }
                FeedScope::User { scope, target } => {
                    let matches = match &frame.event {
                        FeedEvent::Message { message } => {
                            scope.matches_entry(message)
                                && message.matches_user(target.user_id.as_deref(), &target.login)
                        }
                        FeedEvent::Translation { .. } => {
                            let channel_matches = match (scope, &translation_author) {
                                (UserHistoryScope::All, _) => true,
                                (
                                    UserHistoryScope::Channel {
                                        channel_id,
                                        channel_login,
                                    },
                                    Some(author),
                                ) => {
                                    (!channel_id.is_empty() && author.broadcaster_id == *channel_id)
                                        || (!channel_login.is_empty()
                                            && channel_login.eq_ignore_ascii_case(login))
                                }
                                (scope, None) => scope.matches_channel_login(login),
                            };
                            channel_matches
                                && translation_author.as_ref().is_none_or(|author| {
                                    target.matches_author(&author.user_id, &author.login)
                                })
                        }
                        FeedEvent::Users => true,
                        _ => false,
                    };
                    if matches {
                        &frame
                    } else if let Some(metadata) = &metadata {
                        metadata
                    } else {
                        continue;
                    }
                }
                _ => &frame,
            };
            if subscriber.lagged {
                continue;
            }
            if subscriber.queue.len() >= FEED_CAPACITY {
                subscriber.queue.clear();
                subscriber.lagged = true;
            } else {
                subscriber.queue.push_back(delivery.clone());
            }
        }
    }
    fn acknowledge(&mut self, id: u64, cursor: u64) {
        if let Some(sub) = self.subscribers.get_mut(&id) {
            while sub.in_flight.front().is_some_and(|value| *value <= cursor) {
                sub.acknowledged = sub.in_flight.pop_front().unwrap();
            }
        }
    }
}

pub struct FeedSubscription {
    engine: Weak<ChatEngine>,
    pub id: u64,
    changed: watch::Receiver<u64>,
}

impl FeedSubscription {
    pub fn poll(&self) -> Vec<Arc<FeedFrame>> {
        let Some(engine) = self.engine.upgrade() else {
            return vec![];
        };
        let mut s = engine.state.lock().unwrap();
        let Some(mut sub) = s.subscribers.remove(&self.id) else {
            return vec![];
        };
        let mut frames = Vec::new();
        if sub.in_flight.len() < DELIVERY_WINDOW {
            if sub.lagged {
                let event = match &sub.scope {
                    FeedScope::Channel(login) => FeedEvent::Reset {
                        messages: s.repository.history(sub.provider, login),
                    },
                    FeedScope::User { scope, target } => FeedEvent::Reset {
                        messages: s.repository.user_history(sub.provider, scope, target),
                    },
                    FeedScope::All => FeedEvent::Gap {
                        after: sub.in_flight.back().copied().unwrap_or(sub.acknowledged),
                        through: s.cursor,
                    },
                };
                sub.queue.clear();
                sub.lagged = false;
                sub.queue.push_back(Arc::new(FeedFrame {
                    cursor: s.cursor,
                    timestamp_format: None,
                    event,
                    users: Some(s.user_snapshot(sub.provider)),
                }));
            }
            while sub.in_flight.len() < DELIVERY_WINDOW {
                let Some(frame) = sub.queue.pop_front() else {
                    break;
                };
                sub.in_flight.push_back(frame.cursor);
                frames.push(frame);
            }
        }
        s.subscribers.insert(self.id, sub);
        frames
    }
    pub fn acknowledge(&self, cursor: u64) {
        if let Some(engine) = self.engine.upgrade() {
            engine.state.lock().unwrap().acknowledge(self.id, cursor);
            engine.wake();
        }
    }
    pub async fn changed(&mut self) -> bool {
        if !self.engine.upgrade().is_some_and(|e| {
            let s = e.state.lock().unwrap();
            s.active && s.subscribers.contains_key(&self.id)
        }) {
            return false;
        }
        if self.changed.changed().await.is_err() {
            return false;
        }
        self.engine.upgrade().is_some_and(|e| {
            let s = e.state.lock().unwrap();
            s.active && s.subscribers.contains_key(&self.id)
        })
    }
}

impl Drop for FeedSubscription {
    fn drop(&mut self) {
        if let Some(engine) = self.engine.upgrade() {
            engine.state.lock().unwrap().subscribers.remove(&self.id);
        }
    }
}

#[cfg(test)]
mod tests;
