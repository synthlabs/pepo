pub mod admission;
pub(crate) mod ingress;
pub mod membership;
pub mod moderation;
pub mod notices;
pub mod notifications;
pub(crate) mod provider;
pub mod runtime;
pub mod store;
pub mod timeline;
mod timestamps;
pub mod translation;
pub mod users;

use crate::chat_history_db::{
    ChannelLookup, ChatHistoryWriter, HistoryEntryKind as DbHistoryEntryKind, HistoryWriteOp,
    PersistedTimelineEntry, RoomHistoryBefore, UserHistoryBefore, UserHistorySnapshotPage,
};
use crate::types::{
    ChannelMessage, ChannelMessageTranslationUpdate, ChannelStatus, ChatRoomInfo, ChatSettings,
    NotificationSettings, TimestampStyle,
};
use admission::{retry_delay, RoomFailure};
pub use ingress::ProviderId;
use ingress::{IngestOutcome, RoomRoute};
use membership::Membership;
use notifications::{
    DesktopGoLive, DesktopMention, GoLiveNotification, MentionAlert, MentionNotification,
    SessionNotifications, SessionNotificationsState,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};
use store::{
    MemoryRepository, MessageAuthor, MessageRepository, StoreMetrics, UserHistoryScope,
    UserHistoryTarget,
};
use timeline::{ChatTimelineEntry, SystemMessage, SystemMessageInput};
use timestamps::{ChatTimestampBatch, ChatTimestampFormat, TimestampFormatter, TimestampLabels};
use tokio::sync::watch;

pub const FEED_CAPACITY: usize = 1024;
pub const DELIVERY_WINDOW: usize = 128;
pub const DEFAULT_HISTORY_PAGE_LIMIT: usize = 100;
pub const DEFAULT_USER_HISTORY_INITIAL_LIMIT: usize = DEFAULT_HISTORY_PAGE_LIMIT;
pub const MAX_HISTORY_PAGE_LIMIT: usize = 500;
static NEXT_EPOCH: AtomicU64 = AtomicU64::new(1);

#[cfg(feature = "memory-diagnostics")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UserDirectorySyncDiagnostics {
    pub flushes: u64,
    pub changes_upserted: u64,
    pub changes_removed: u64,
    pub changes_aliases: u64,
    pub sent_frames: u64,
    pub sent_upserts: u64,
    pub sent_removed: u64,
    pub sent_aliases: u64,
}

#[cfg(feature = "memory-diagnostics")]
#[derive(Default)]
struct UserDirectorySyncCounters {
    flushes: AtomicU64,
    changes_upserted: AtomicU64,
    changes_removed: AtomicU64,
    changes_aliases: AtomicU64,
    sent_frames: AtomicU64,
    sent_upserts: AtomicU64,
    sent_removed: AtomicU64,
    sent_aliases: AtomicU64,
}

#[cfg(feature = "memory-diagnostics")]
impl UserDirectorySyncCounters {
    fn record_flush(
        &self,
        changes: &tauri_svelte_synced_store::MapChangeSet,
        stats: tauri_svelte_synced_store::MapNotifyStats,
    ) {
        self.flushes.fetch_add(1, Ordering::Relaxed);
        self.changes_upserted
            .fetch_add(changes.upserted.len() as u64, Ordering::Relaxed);
        self.changes_removed
            .fetch_add(changes.removed.len() as u64, Ordering::Relaxed);
        self.changes_aliases
            .fetch_add(changes.aliases.len() as u64, Ordering::Relaxed);
        self.sent_frames
            .fetch_add(stats.frames_sent as u64, Ordering::Relaxed);
        self.sent_upserts
            .fetch_add(stats.upserts_sent as u64, Ordering::Relaxed);
        self.sent_removed
            .fetch_add(stats.removed_sent as u64, Ordering::Relaxed);
        self.sent_aliases
            .fetch_add(stats.aliases_sent as u64, Ordering::Relaxed);
    }

    fn snapshot(&self) -> UserDirectorySyncDiagnostics {
        UserDirectorySyncDiagnostics {
            flushes: self.flushes.load(Ordering::Relaxed),
            changes_upserted: self.changes_upserted.load(Ordering::Relaxed),
            changes_removed: self.changes_removed.load(Ordering::Relaxed),
            changes_aliases: self.changes_aliases.load(Ordering::Relaxed),
            sent_frames: self.sent_frames.load(Ordering::Relaxed),
            sent_upserts: self.sent_upserts.load(Ordering::Relaxed),
            sent_removed: self.sent_removed.load(Ordering::Relaxed),
            sent_aliases: self.sent_aliases.load(Ordering::Relaxed),
        }
    }
}

#[cfg(feature = "memory-diagnostics")]
#[derive(Clone, Debug, Default)]
pub struct ChatEngineDiagnostics {
    pub joined_channels: usize,
    pub store: StoreMetrics,
    pub history: store::HistoryDiagnostics,
    pub users: users::UserDirectoryDiagnostics,
    pub user_sync: UserDirectorySyncDiagnostics,
}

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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum HistoryEntryKind {
    Chat,
    System,
}

impl From<HistoryEntryKind> for DbHistoryEntryKind {
    fn from(value: HistoryEntryKind) -> Self {
        match value {
            HistoryEntryKind::Chat => Self::Chat,
            HistoryEntryKind::System => Self::System,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, specta::Type)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HistoryCursor {
    EntryId {
        entry_id: i64,
    },
    Message {
        kind: HistoryEntryKind,
        message_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ts: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        broadcaster_id: Option<String>,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, specta::Type)]
pub struct FeedPagination {
    pub oldest_cursor: Option<i64>,
    pub has_more: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_count: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deleted_count: Option<u64>,
}

#[derive(Clone, Debug, Serialize, specta::Type)]
pub struct ChatHistoryPage {
    pub entries: Vec<ChatTimelineEntry>,
    pub next_cursor: Option<i64>,
    pub has_more: bool,
    pub timestamp_format: ChatTimestampFormat,
}

#[derive(Clone, Debug, Serialize, specta::Type)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FeedEvent {
    Moderation {
        event: moderation::ModerationEvent,
    },
    Snapshot {
        messages: Vec<ChatTimelineEntry>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pagination: Option<FeedPagination>,
    },
    Message {
        message: ChatTimelineEntry,
    },
    Translation {
        update: ChannelMessageTranslationUpdate,
    },
    Reset {
        messages: Vec<ChatTimelineEntry>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pagination: Option<FeedPagination>,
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

const MAX_RECENT_SENDS_PER_SENDER: usize = 32;
const RECENT_SEND_RETENTION: Duration = Duration::from_secs(35);
const MAX_NEGATIVE_CLOCK_SKEW_SECS: i64 = -2;
pub const UNJOINED_ROOM_TTL: Duration = Duration::from_secs(15 * 60);
pub const MAX_UNJOINED_ROOMS: usize = 10;

pub(crate) struct UnjoinedEvictionTracker {
    unjoined_since: HashMap<(ProviderId, String), Instant>,
    ttl: Duration,
    max_unjoined: usize,
}

impl Default for UnjoinedEvictionTracker {
    fn default() -> Self {
        Self::new(UNJOINED_ROOM_TTL, MAX_UNJOINED_ROOMS)
    }
}

impl UnjoinedEvictionTracker {
    pub(crate) fn new(ttl: Duration, max_unjoined: usize) -> Self {
        Self {
            unjoined_since: HashMap::new(),
            ttl,
            max_unjoined,
        }
    }

    pub(crate) fn sweep(
        &mut self,
        now: Instant,
        retained: &std::collections::HashSet<(ProviderId, String)>,
        active: &std::collections::HashSet<(ProviderId, String)>,
    ) -> Vec<(ProviderId, String)> {
        self.unjoined_since
            .retain(|room, _| retained.contains(room) && !active.contains(room));

        for room in retained {
            if !active.contains(room) {
                self.unjoined_since.entry(room.clone()).or_insert(now);
            }
        }

        let mut evicted: Vec<(ProviderId, String)> = self
            .unjoined_since
            .iter()
            .filter(|(_, &since)| now.saturating_duration_since(since) >= self.ttl)
            .map(|(room, _)| room.clone())
            .collect();
        evicted.sort_by(|a, b| (a.0.as_str(), a.1.as_str()).cmp(&(b.0.as_str(), b.1.as_str())));
        for room in &evicted {
            self.unjoined_since.remove(room);
        }

        if self.unjoined_since.len() > self.max_unjoined {
            let excess = self.unjoined_since.len() - self.max_unjoined;
            let mut candidates: Vec<((ProviderId, String), Instant)> = self
                .unjoined_since
                .iter()
                .map(|(room, &since)| (room.clone(), since))
                .collect();
            candidates.sort_by(|(a_room, a_since), (b_room, b_since)| {
                (*a_since, a_room.0.as_str(), a_room.1.as_str()).cmp(&(
                    *b_since,
                    b_room.0.as_str(),
                    b_room.1.as_str(),
                ))
            });
            for (room, _) in candidates.into_iter().take(excess) {
                self.unjoined_since.remove(&room);
                evicted.push(room);
            }
        }

        evicted
    }
}

struct RecentSentMessage {
    normalized_text: String,
    sent_at: Instant,
}

#[derive(Default)]
struct RecentSends {
    by_sender: HashMap<(String, String), VecDeque<RecentSentMessage>>,
}

impl RecentSends {
    fn record(&mut self, broadcaster_id: &str, sender_id: &str, message: &str, now: Instant) {
        let normalized = crate::chat_send::normalize_duplicate_key(message);
        if normalized.is_empty() {
            return;
        }
        let queue = self
            .by_sender
            .entry((broadcaster_id.to_owned(), sender_id.to_owned()))
            .or_default();
        while queue.front().is_some_and(|entry| {
            now.saturating_duration_since(entry.sent_at) >= RECENT_SEND_RETENTION
        }) {
            queue.pop_front();
        }
        queue.push_back(RecentSentMessage {
            normalized_text: normalized.to_owned(),
            sent_at: now,
        });
        while queue.len() > MAX_RECENT_SENDS_PER_SENDER {
            queue.pop_front();
        }
    }

    fn duplicate_retry_after_ms(
        &self,
        broadcaster_id: &str,
        sender_id: &str,
        normalized_text: &str,
        now: Instant,
    ) -> Option<u32> {
        let queue = self
            .by_sender
            .get(&(broadcaster_id.to_owned(), sender_id.to_owned()))?;
        let entry = queue
            .iter()
            .rev()
            .find(|entry| entry.normalized_text == normalized_text)?;
        let elapsed = now.saturating_duration_since(entry.sent_at);
        if elapsed >= crate::chat_send::DUPLICATE_WINDOW {
            return None;
        }
        let remaining = crate::chat_send::DUPLICATE_WINDOW - elapsed;
        let ms = remaining.as_millis().min(u32::MAX as u128) as u32;
        (ms > 0).then_some(ms)
    }
}

pub(crate) fn duplicate_retry_after_ms_from_timestamp(
    ts: &str,
    now: jiff::Timestamp,
) -> Option<u32> {
    let sent_ts: jiff::Timestamp = ts.parse().ok()?;
    let signed = now.duration_since(sent_ts);
    if signed < jiff::SignedDuration::from_secs(MAX_NEGATIVE_CLOCK_SKEW_SECS) {
        return None;
    }
    let elapsed = if signed.is_negative() {
        Duration::ZERO
    } else {
        signed.unsigned_abs()
    };
    if elapsed >= crate::chat_send::DUPLICATE_WINDOW {
        return None;
    }
    let remaining = crate::chat_send::DUPLICATE_WINDOW - elapsed;
    let ms = remaining.as_millis().min(u32::MAX as u128) as u32;
    (ms > 0).then_some(ms)
}

#[derive(Default)]
pub(crate) struct ProviderRooms {
    pub membership: Membership,
    pub directory: HashMap<String, ChatRoomInfo>,
    pub failures: HashMap<String, RoomFailure>,
    pub status: EngineStatus,
    pub persist_history: bool,
    pub mention_recipient: Option<notifications::MentionRecipient>,
    recent_limit: Option<usize>,
    recent_sends: RecentSends,
}

pub struct EngineState {
    pub active: bool,
    repository: Box<dyn MessageRepository>,
    pub(crate) providers: HashMap<ProviderId, ProviderRooms>,
    subscribers: HashMap<u64, Subscriber>,
    pub leases: HashMap<String, RoomLease>,
    owners: HashMap<String, FeedOwner>,
    cursor: u64,
    next_feed: u64,
    pub settings: ChatSettings,
    pub notification_settings: NotificationSettings,
    translations: translation::Coordinator,
    notices: HashMap<ProviderId, notices::Subscriptions>,
    notice_ids: HashMap<ProviderId, notices::RecentIds>,
    moderation_ids: HashMap<ProviderId, notices::RecentIds>,
    users: HashMap<ProviderId, users::UserDirectory>,
    notifications: SessionNotifications,
    moderation_capabilities: moderation::ModerationCapabilityStore,
    visible_live_chat: Option<RoomRoute>,
    unjoined_eviction: UnjoinedEvictionTracker,
    hydrated_rooms: std::collections::HashSet<(ProviderId, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UserDirectoryPublishEvent {
    Delta(tauri_svelte_synced_store::MapChangeSet),
    Reset,
}

pub type UserDirectoryPublisher = Arc<
    dyn Fn(UserDirectoryPublishEvent) -> tauri_svelte_synced_store::MapNotifyStats + Send + Sync,
>;
pub type SessionNotificationsPublisher = Arc<dyn Fn(SessionNotificationsState) + Send + Sync>;
pub type ModerationCapabilitiesPublisher =
    Arc<dyn Fn(moderation::ModerationCapabilitiesState) + Send + Sync>;
pub type MainWindowVisibilityProbe = Arc<dyn Fn() -> bool + Send + Sync>;
type RoomKey = (ProviderId, String);
type RoomHydrationLock = Arc<tokio::sync::Mutex<()>>;

static NEXT_SESSION_ID: AtomicU64 = AtomicU64::new(1);

pub struct ChatEngine {
    session_id: u64,
    pub state: Mutex<EngineState>,
    changed: watch::Sender<u64>,
    timestamps: TimestampLabels,
    user_publisher: Option<UserDirectoryPublisher>,
    users_sync_dirty: AtomicBool,
    users_changed: watch::Sender<u64>,
    users_sync_changed: watch::Sender<u64>,
    user_publish_lock: Mutex<()>,
    #[cfg(feature = "memory-diagnostics")]
    user_sync_counters: UserDirectorySyncCounters,
    notification_publisher: Option<SessionNotificationsPublisher>,
    notification_publish_lock: Mutex<()>,
    moderation_publisher: Option<ModerationCapabilitiesPublisher>,
    moderation_publish_lock: Mutex<()>,
    moderation_changes: watch::Sender<u64>,
    moderation_refresh_wake: Arc<tokio::sync::Notify>,
    main_window_visibility: Option<MainWindowVisibilityProbe>,
    eviction_generation: AtomicU64,
    history_writer: Option<ChatHistoryWriter>,
    hydration_locks: tokio::sync::Mutex<HashMap<RoomKey, RoomHydrationLock>>,
}

impl ChatEngine {
    pub fn session_id(&self) -> u64 {
        self.session_id
    }

    pub fn changes(&self) -> watch::Receiver<u64> {
        self.changed.subscribe()
    }

    pub fn user_changes(&self) -> watch::Receiver<u64> {
        self.users_changed.subscribe()
    }

    pub fn user_sync_changes(&self) -> watch::Receiver<u64> {
        self.users_sync_changed.subscribe()
    }

    pub fn register_provider_profile_url(
        &self,
        provider: ProviderId,
        resolver: users::ProfileUrlResolver,
    ) {
        self.state
            .lock()
            .unwrap()
            .users
            .entry(provider)
            .or_default()
            .set_profile_url_resolver(resolver);
    }

    fn mark_users_changed(&self, change: users::ObserveChange) {
        if change.any {
            self.users_changed
                .send_modify(|value| *value = value.wrapping_add(1));
        }
        if change.synced {
            self.users_sync_dirty.store(true, Ordering::Release);
            self.users_sync_changed
                .send_modify(|value| *value = value.wrapping_add(1));
        }
    }

    pub fn flush_users(&self) {
        let Some(publisher) = &self.user_publisher else {
            return;
        };
        let _publish = self.user_publish_lock.lock().unwrap();
        if !self.users_sync_dirty.swap(false, Ordering::AcqRel) {
            return;
        }
        let changes = {
            let mut state = self.state.lock().unwrap();
            if !state.active {
                return;
            }
            state.drain_user_directory_changes()
        };
        if changes.is_empty() {
            return;
        }
        #[cfg(feature = "memory-diagnostics")]
        let stats = {
            let stats = publisher(UserDirectoryPublishEvent::Delta(changes.clone()));
            self.user_sync_counters.record_flush(&changes, stats);
            stats
        };
        #[cfg(not(feature = "memory-diagnostics"))]
        let _stats = publisher(UserDirectoryPublishEvent::Delta(changes));
        #[cfg(feature = "memory-diagnostics")]
        let _ = stats;
    }

    pub fn synced_users_many(&self, keys: &[&str]) -> HashMap<String, users::SyncedUserState> {
        let state = self.state.lock().unwrap();
        if !state.active {
            return HashMap::new();
        }
        let mut out = HashMap::with_capacity(keys.len());
        for &key in keys {
            let Some((provider_name, user_id)) = users::parse_scoped_key(key) else {
                continue;
            };
            let Some(directory) = state
                .users
                .iter()
                .find(|(provider, _)| provider.as_str() == provider_name)
                .map(|(_, directory)| directory)
            else {
                continue;
            };
            if let Some(user) = directory.get_synced(user_id) {
                out.insert(key.to_owned(), user);
            }
        }
        out
    }

    pub fn resolve_user_aliases(&self, aliases: &[&str]) -> HashMap<String, String> {
        let state = self.state.lock().unwrap();
        if !state.active {
            return HashMap::new();
        }
        let mut out = HashMap::with_capacity(aliases.len());
        for &alias in aliases {
            let Some((provider_name, login)) = users::parse_scoped_key(alias) else {
                continue;
            };
            let Some(directory) = state
                .users
                .iter()
                .find(|(provider, _)| provider.as_str() == provider_name)
                .map(|(_, directory)| directory)
            else {
                continue;
            };
            let login_lower = login.to_ascii_lowercase();
            if let Some(user_id) = directory.resolve_login(&login_lower) {
                out.insert(
                    alias.to_owned(),
                    users::format_map_key(provider_name, user_id),
                );
            }
        }
        out
    }

    pub fn cached_user_for(
        &self,
        provider: ProviderId,
        id: Option<&str>,
        login: &str,
    ) -> Option<users::UserState> {
        self.state
            .lock()
            .unwrap()
            .users
            .get(&provider)?
            .get(id, login)
    }

    pub fn user_cache_clock_for(&self, provider: ProviderId) -> u64 {
        self.state
            .lock()
            .unwrap()
            .users
            .get(&provider)
            .map_or(0, users::UserDirectory::clock)
    }

    pub fn observe_user_profile_for(
        &self,
        provider: ProviderId,
        profile: users::UserProfile,
        started: u64,
    ) {
        let change = {
            let mut state = self.state.lock().unwrap();
            if !state.active {
                return;
            }
            state
                .users
                .entry(provider)
                .or_default()
                .observe_profile(profile, started)
        };
        if change.any {
            self.users_changed
                .send_modify(|value| *value = value.wrapping_add(1));
        }
        if change.synced {
            self.users_sync_dirty.store(true, Ordering::Release);
            self.flush_users();
        }
    }

    pub fn observe_room_broadcaster_for(&self, provider: ProviderId, info: &ChatRoomInfo) {
        let change = {
            let mut state = self.state.lock().unwrap();
            if !state.active {
                return;
            }
            state
                .users
                .entry(provider)
                .or_default()
                .observe_room_broadcaster(info)
        };
        if change.any {
            self.users_changed
                .send_modify(|value| *value = value.wrapping_add(1));
        }
        if change.synced {
            self.users_sync_dirty.store(true, Ordering::Release);
            self.flush_users();
        }
    }

    pub fn search_mention_users_for(
        &self,
        provider: ProviderId,
        channel_id: &str,
        query: &str,
        exclude_user_id: Option<&str>,
        exclude_login: Option<&str>,
        limit: usize,
    ) -> Vec<users::MentionSuggestion> {
        let state = self.state.lock().unwrap();
        if !state.active {
            return Vec::new();
        }
        state
            .users
            .get(&provider)
            .map(|directory| {
                directory.search_mentions(channel_id, query, exclude_user_id, exclude_login, limit)
            })
            .unwrap_or_default()
    }

    pub fn new(settings: ChatSettings) -> Arc<Self> {
        Self::with_user_publisher(settings, None)
    }

    pub fn with_user_publisher(
        settings: ChatSettings,
        user_publisher: Option<UserDirectoryPublisher>,
    ) -> Arc<Self> {
        Self::with_publishers(settings, user_publisher, None)
    }

    pub fn with_publishers(
        settings: ChatSettings,
        user_publisher: Option<UserDirectoryPublisher>,
        notification_publisher: Option<SessionNotificationsPublisher>,
    ) -> Arc<Self> {
        Self::with_publishers_and_visibility(settings, user_publisher, notification_publisher, None)
    }

    pub fn with_publishers_and_visibility(
        settings: ChatSettings,
        user_publisher: Option<UserDirectoryPublisher>,
        notification_publisher: Option<SessionNotificationsPublisher>,
        main_window_visibility: Option<MainWindowVisibilityProbe>,
    ) -> Arc<Self> {
        Self::with_all_publishers(
            settings,
            user_publisher,
            notification_publisher,
            None,
            main_window_visibility,
        )
    }

    pub fn with_all_publishers(
        settings: ChatSettings,
        user_publisher: Option<UserDirectoryPublisher>,
        notification_publisher: Option<SessionNotificationsPublisher>,
        moderation_publisher: Option<ModerationCapabilitiesPublisher>,
        main_window_visibility: Option<MainWindowVisibilityProbe>,
    ) -> Arc<Self> {
        Self::with_all_publishers_and_history(
            settings,
            user_publisher,
            notification_publisher,
            moderation_publisher,
            main_window_visibility,
            None,
        )
    }

    pub fn with_all_publishers_and_history(
        settings: ChatSettings,
        user_publisher: Option<UserDirectoryPublisher>,
        notification_publisher: Option<SessionNotificationsPublisher>,
        moderation_publisher: Option<ModerationCapabilitiesPublisher>,
        main_window_visibility: Option<MainWindowVisibilityProbe>,
        history_writer: Option<ChatHistoryWriter>,
    ) -> Arc<Self> {
        let (changed, _) = watch::channel(0);
        let (users_changed, _) = watch::channel(0);
        let (users_sync_changed, _) = watch::channel(0);
        let (moderation_changes, _) = watch::channel(0);
        Arc::new(Self {
            session_id: NEXT_SESSION_ID.fetch_add(1, Ordering::Relaxed),
            timestamps: TimestampLabels::new(&settings),
            state: Mutex::new(EngineState {
                active: true,
                repository: Box::new(MemoryRepository::new(settings.message_limit)),
                providers: HashMap::new(),
                subscribers: HashMap::new(),
                leases: HashMap::new(),
                owners: HashMap::new(),
                cursor: 0,
                next_feed: 0,
                settings,
                notification_settings: NotificationSettings::default(),
                translations: translation::Coordinator::default(),
                notices: HashMap::new(),
                notice_ids: HashMap::new(),
                moderation_ids: HashMap::new(),
                users: HashMap::new(),
                notifications: SessionNotifications::default(),
                moderation_capabilities: moderation::ModerationCapabilityStore::default(),
                visible_live_chat: None,
                unjoined_eviction: UnjoinedEvictionTracker::default(),
                hydrated_rooms: std::collections::HashSet::new(),
            }),
            changed,
            user_publisher,
            users_sync_dirty: AtomicBool::new(false),
            users_changed,
            users_sync_changed,
            user_publish_lock: Mutex::new(()),
            #[cfg(feature = "memory-diagnostics")]
            user_sync_counters: UserDirectorySyncCounters::default(),
            notification_publisher,
            notification_publish_lock: Mutex::new(()),
            moderation_publisher,
            moderation_publish_lock: Mutex::new(()),
            moderation_changes,
            moderation_refresh_wake: Arc::new(tokio::sync::Notify::new()),
            main_window_visibility,
            eviction_generation: AtomicU64::new(0),
            history_writer,
            hydration_locks: tokio::sync::Mutex::new(HashMap::new()),
        })
    }

    pub(crate) fn configure_provider_persistence(
        &self,
        provider: ProviderId,
        persist_history: bool,
    ) {
        self.state
            .lock()
            .unwrap()
            .rooms_for_mut(provider)
            .persist_history = persist_history;
    }

    pub(crate) fn configure_provider_account(
        &self,
        provider: ProviderId,
        recipient: notifications::MentionRecipient,
    ) {
        self.state
            .lock()
            .unwrap()
            .rooms_for_mut(provider)
            .mention_recipient = Some(recipient);
    }

    #[allow(
        dead_code,
        reason = "authorization-to-ingestion handoff for task_e6a4d8b3c27c"
    )]
    pub fn moderation_capability_changes(&self) -> watch::Receiver<u64> {
        self.moderation_changes.subscribe()
    }

    pub(crate) fn moderation_refresh_wake(&self) -> Arc<tokio::sync::Notify> {
        Arc::clone(&self.moderation_refresh_wake)
    }

    pub(crate) fn request_moderation_refresh(&self) {
        self.moderation_refresh_wake.notify_one();
    }

    fn publish_moderation_capabilities(&self) {
        self.moderation_changes
            .send_modify(|value| *value = value.wrapping_add(1));
        let Some(publisher) = &self.moderation_publisher else {
            return;
        };
        let _publish = self.moderation_publish_lock.lock().unwrap();
        let snapshot = {
            let state = self.state.lock().unwrap();
            if !state.active {
                return;
            }
            state.moderation_capabilities.snapshot()
        };
        publisher(snapshot);
    }

    pub fn channel_moderation_capabilities(
        &self,
        provider: ProviderId,
        broadcaster_id: &str,
    ) -> moderation::ChannelModerationCapabilities {
        let state = self.state.lock().unwrap();
        if !state.active {
            return moderation::ChannelModerationCapabilities::default();
        }
        state
            .moderation_capabilities
            .capabilities_for(provider, broadcaster_id)
    }

    #[allow(
        dead_code,
        reason = "authorization-to-ingestion handoff for task_e6a4d8b3c27c"
    )]
    pub fn detailed_moderation_eligibility(
        &self,
        provider: ProviderId,
        broadcaster_id: &str,
    ) -> moderation::DetailedModerationAuthState {
        let state = self.state.lock().unwrap();
        if !state.active {
            return moderation::DetailedModerationAuthState::RoleUnknown;
        }
        state
            .moderation_capabilities
            .detailed_moderation_eligibility(provider, broadcaster_id)
    }

    pub(crate) fn configure_dynamic_moderation(
        &self,
        provider: ProviderId,
        account_user_id: String,
        grants: moderation::ModerationScopeGrants,
    ) {
        let changed = {
            let mut state = self.state.lock().unwrap();
            if !state.active {
                return;
            }
            state.moderation_capabilities.configure_dynamic_provider(
                provider,
                account_user_id,
                grants,
            )
        };
        if changed {
            self.publish_moderation_capabilities();
        }
    }

    pub(crate) fn set_moderated_channels_status(
        &self,
        provider: ProviderId,
        status: moderation::ModeratedChannelsSyncStatus,
    ) {
        let changed = {
            let mut state = self.state.lock().unwrap();
            if !state.active {
                return;
            }
            state
                .moderation_capabilities
                .set_moderated_channels_status(provider, status)
        };
        if changed {
            self.publish_moderation_capabilities();
        }
    }

    pub(crate) fn mark_moderated_channels_error_if_unready(&self, provider: ProviderId) {
        let changed = {
            let mut state = self.state.lock().unwrap();
            if !state.active {
                return;
            }
            state
                .moderation_capabilities
                .mark_moderated_channels_error_if_unready(provider)
        };
        if changed {
            self.publish_moderation_capabilities();
        }
    }

    pub(crate) fn replace_moderated_channels(
        &self,
        provider: ProviderId,
        broadcaster_ids: std::collections::HashSet<String>,
    ) {
        let changed = {
            let mut state = self.state.lock().unwrap();
            if !state.active {
                return;
            }
            state
                .moderation_capabilities
                .replace_moderated_channels(provider, broadcaster_ids)
        };
        if changed {
            self.publish_moderation_capabilities();
        }
    }

    pub(crate) fn report_channel_moderation_loss(
        &self,
        provider: ProviderId,
        broadcaster_id: &str,
        reason: String,
    ) {
        let changed = {
            let mut state = self.state.lock().unwrap();
            if !state.active {
                return;
            }
            state
                .moderation_capabilities
                .report_channel_permission_loss(provider, broadcaster_id, reason)
        };
        if changed {
            self.publish_moderation_capabilities();
        }
    }

    pub(crate) fn set_static_moderation_capabilities(
        &self,
        provider: ProviderId,
        account_user_id: Option<String>,
        channels: HashMap<String, moderation::ChannelModerationCapabilities>,
    ) {
        let changed = {
            let mut state = self.state.lock().unwrap();
            if !state.active {
                return;
            }
            state.moderation_capabilities.set_static_provider_channels(
                provider,
                account_user_id,
                channels,
            )
        };
        if changed {
            self.publish_moderation_capabilities();
        }
    }

    pub fn set_visible_live_chat(&self, room: Option<(ProviderId, String)>) {
        let mut state = self.state.lock().unwrap();
        if !state.active {
            return;
        }
        state.visible_live_chat = room
            .map(|(provider, login)| RoomRoute::new(provider, &login))
            .filter(|route| !route.login.is_empty());
    }

    fn publish_notifications(&self) {
        let Some(publisher) = &self.notification_publisher else {
            return;
        };
        let _publish = self.notification_publish_lock.lock().unwrap();
        let snapshot = {
            let state = self.state.lock().unwrap();
            if !state.active {
                return;
            }
            state.notifications.snapshot()
        };
        publisher(snapshot);
    }

    pub fn session_notifications_snapshot(&self) -> SessionNotificationsState {
        self.state.lock().unwrap().notifications.snapshot()
    }

    pub fn mark_notification_seen(&self, sequence: u64) {
        let changed = {
            let mut state = self.state.lock().unwrap();
            state.active && state.notifications.mark_item_seen(sequence)
        };
        if changed {
            self.publish_notifications();
        }
    }

    pub fn mark_notifications_read(&self, up_to_sequence: u64) {
        let changed = {
            let mut state = self.state.lock().unwrap();
            state.active && state.notifications.mark_read(up_to_sequence)
        };
        if changed {
            self.publish_notifications();
        }
    }

    pub fn clear_notifications(&self) {
        let changed = {
            let mut state = self.state.lock().unwrap();
            state.active && state.notifications.clear()
        };
        if changed {
            self.publish_notifications();
        }
    }
    pub fn wake(&self) {
        self.changed
            .send_modify(|value| *value = value.wrapping_add(1));
    }
    pub fn active(&self) -> bool {
        self.state.lock().unwrap().active
    }
    #[cfg(test)]
    pub fn insert(&self, message: ChannelMessage) -> bool {
        self.insert_entry_for(ProviderId::TWITCH, ChatTimelineEntry::Chat(message))
    }

    #[cfg(test)]
    pub fn mention_notifications_for(&self, provider: ProviderId) -> Vec<Arc<MentionNotification>> {
        self.state.lock().unwrap().notifications.mentions(provider)
    }

    pub fn go_live_notifications_for(&self, provider: ProviderId) -> Vec<Arc<GoLiveNotification>> {
        self.state.lock().unwrap().notifications.go_live(provider)
    }

    pub(crate) fn seed_go_live_channel(
        &self,
        provider: ProviderId,
        login: &str,
        stream_id: Option<&str>,
    ) {
        let mut state = self.state.lock().unwrap();
        if !state.active {
            return;
        }
        state
            .notifications
            .seed_channel_live(provider, login, stream_id);
    }

    pub(crate) fn observe_go_live_poll(
        &self,
        provider: ProviderId,
        channels: &HashMap<String, ChannelStatus>,
    ) -> Vec<DesktopGoLive> {
        self.observe_go_live_poll_at(provider, channels, &jiff::Timestamp::now().to_string())
    }

    pub(crate) fn observe_go_live_poll_at(
        &self,
        provider: ProviderId,
        channels: &HashMap<String, ChannelStatus>,
        timestamp: &str,
    ) -> Vec<DesktopGoLive> {
        let formatted_time = self.timestamps.current().label(timestamp);
        let (recorded, alerts) = {
            let mut state = self.state.lock().unwrap();
            if !state.active {
                return Vec::new();
            }
            let settings = state.notification_settings.clone();
            state.notifications.observe_directory_poll(
                provider,
                self.session_id,
                channels,
                &settings,
                timestamp,
                &formatted_time,
            )
        };
        if recorded {
            self.publish_notifications();
        }
        alerts
    }

    fn insert_live_message(
        &self,
        provider: ProviderId,
        message: ChannelMessage,
        mut mention: Option<MentionNotification>,
    ) -> IngestOutcome {
        let mut entry = ChatTimelineEntry::Chat(message);
        self.timestamps.current().label_entry(&mut entry);
        if let (Some(mention), ChatTimelineEntry::Chat(chat)) = (&mut mention, &entry) {
            mention.formatted_time = chat.formatted_time.clone();
        }
        // Query OS main-window visibility before locking engine state to avoid UI-thread deadlocks.
        let main_window_active = if mention.is_some() {
            self.main_window_visibility
                .as_ref()
                .is_some_and(|probe| probe())
        } else {
            false
        };
        let mut state = self.state.lock().unwrap();
        let (inserted, users_changed) =
            state.insert_entry(provider, entry, self.history_writer.as_ref());
        if !inserted {
            return IngestOutcome::Rejected;
        }
        let (mention_recorded, desktop_mention) = match mention {
            Some(mention) => {
                state.record_mention(provider, self.session_id, mention, main_window_active)
            }
            None => (false, None),
        };
        drop(state);
        if users_changed.any || users_changed.synced {
            self.mark_users_changed(users_changed);
        }
        if mention_recorded {
            self.publish_notifications();
        }
        self.wake();
        IngestOutcome::Accepted(desktop_mention)
    }

    pub(super) fn configure_provider_rooms(
        &self,
        provider: ProviderId,
        recent_limit: Option<usize>,
    ) {
        self.state
            .lock()
            .unwrap()
            .rooms_for_mut(provider)
            .recent_limit = recent_limit;
    }

    pub(super) fn notice_roster_for(
        &self,
        provider: ProviderId,
    ) -> watch::Receiver<notices::Roster> {
        let mut state = self.state.lock().unwrap();
        state.notices.entry(provider).or_default();
        state.refresh_notice_roster_for(provider);
        state.notices[&provider].roster.subscribe()
    }

    #[cfg(test)]
    pub fn notice_roster(&self) -> watch::Receiver<notices::Roster> {
        self.notice_roster_for(ProviderId::TWITCH)
    }

    #[cfg(test)]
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
        let (inserted, users_changed) = s.insert_entry(
            provider,
            ChatTimelineEntry::System(message),
            self.history_writer.as_ref(),
        );
        drop(s);
        if users_changed.any || users_changed.synced {
            self.mark_users_changed(users_changed);
        }
        if inserted {
            self.wake();
        }
        inserted
    }

    #[cfg(test)]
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
        let room = RoomRoute::new(provider, &event.broadcaster_user_login);
        let persist = s.should_persist(provider);
        match &event.action {
            moderation::ModerationAction::MessageDeleted { message_id, .. } => {
                s.repository.mark_message_deleted(
                    provider,
                    &event.broadcaster_user_id,
                    &room.login,
                    message_id,
                );
                if persist {
                    if let Some(writer) = &self.history_writer {
                        writer.enqueue(HistoryWriteOp::MarkMessageDeleted {
                            provider: provider.as_str().to_owned(),
                            broadcaster_id: event.broadcaster_user_id.clone(),
                            login: room.login.clone(),
                            message_id: message_id.clone(),
                        });
                    }
                }
                s.translations.cancel_for_moderation(&room, &event.action);
            }
            moderation::ModerationAction::UserMessagesCleared { target } => {
                s.repository.mark_user_messages_deleted(
                    provider,
                    &event.broadcaster_user_id,
                    &room.login,
                    &target.user_id,
                    &target.login,
                );
                if persist {
                    if let Some(writer) = &self.history_writer {
                        writer.enqueue(HistoryWriteOp::MarkUserMessagesDeleted {
                            provider: provider.as_str().to_owned(),
                            broadcaster_id: event.broadcaster_user_id.clone(),
                            login: room.login.clone(),
                            target_user_id: target.user_id.clone(),
                            target_login: target.login.clone(),
                            up_to_ts_ms: crate::chat_history_db::parse_timestamp_ms(&event.ts),
                        });
                    }
                }
                s.translations.cancel_for_moderation(&room, &event.action);
            }
            moderation::ModerationAction::ChatCleared => {
                if s.settings.clear_chat_on_chat_cleared {
                    s.repository
                        .clear_room(provider, &event.broadcaster_user_id, &room.login);
                    s.translations.cancel_for_moderation(&room, &event.action);
                }
            }
        }
        s.cursor += 1;
        s.publish_event(provider, &room.login, FeedEvent::Moderation { event }, None);
        drop(s);
        self.wake();
        true
    }

    pub fn insert_system_for(
        &self,
        provider: ProviderId,
        room: ChatRoomInfo,
        input: SystemMessageInput,
    ) -> Result<bool, String> {
        let message = SystemMessage::new(room, input)?;
        if !self.active() {
            return Err("chat engine is not running".into());
        }
        Ok(self.insert_entry_for(provider, ChatTimelineEntry::System(message)))
    }

    fn insert_entry_for(&self, provider: ProviderId, mut message: ChatTimelineEntry) -> bool {
        self.timestamps.current().label_entry(&mut message);
        let mut s = self.state.lock().unwrap();
        let (inserted, users_changed) =
            s.insert_entry(provider, message, self.history_writer.as_ref());
        drop(s);
        if users_changed.any || users_changed.synced {
            self.mark_users_changed(users_changed);
        }
        if inserted {
            self.wake();
        }
        inserted
    }
    #[cfg(test)]
    pub fn translate_for(
        &self,
        provider: ProviderId,
        login: &str,
        update: ChannelMessageTranslationUpdate,
    ) {
        let mut s = self.state.lock().unwrap();
        if !s.active {
            return;
        }
        s.apply_translation(&RoomRoute::new(provider, login), update);
        drop(s);
        self.wake();
    }
    #[cfg(test)]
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
                let snapshot = s.repository.room_snapshot(provider, login);
                let pagination = (s.should_persist(provider) && self.history_writer_available())
                    .then_some(FeedPagination {
                        oldest_cursor: snapshot.oldest_cursor,
                        has_more: snapshot.has_more,
                        total_count: None,
                        deleted_count: None,
                    });
                queue.push_back(Arc::new(FeedFrame {
                    cursor: s.cursor,
                    timestamp_format: None,
                    event: FeedEvent::Snapshot {
                        messages: snapshot.messages,
                        pagination,
                    },
                }));
                if let Some(failure) = s
                    .providers
                    .get(&provider)
                    .and_then(|rooms| rooms.failures.get(login))
                {
                    queue.push_back(Arc::new(FeedFrame {
                        cursor: s.cursor,
                        timestamp_format: None,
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
                    event: FeedEvent::Snapshot {
                        messages: s.repository.user_history(provider, scope, target),
                        pagination: None,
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
    fn history_writer_available(&self) -> bool {
        self.history_writer
            .as_ref()
            .is_some_and(ChatHistoryWriter::is_available)
    }

    pub(crate) async fn hydrate_room_if_needed(
        self: &Arc<Self>,
        provider: ProviderId,
        info: &ChatRoomInfo,
        owner: &str,
        request: &ChatFeedRequest,
    ) {
        let Some(writer) = self.history_writer.as_ref().filter(|w| w.is_available()) else {
            return;
        };
        let broadcaster_id = info.broadcaster_id.trim();
        if broadcaster_id.is_empty() {
            return;
        }
        let room_key = (provider, broadcaster_id.to_owned());
        let room_lock = {
            let mut locks = self.hydration_locks.lock().await;
            Arc::clone(
                locks
                    .entry(room_key.clone())
                    .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(()))),
            )
        };
        let _guard = room_lock.lock().await;

        enum HydrationPlan {
            Skip,
            ProbeFront {
                front: Box<store::RoomFrontEntry>,
            },
            Hydrate {
                limit: usize,
                recipient: Option<notifications::MentionRecipient>,
                notification_settings: NotificationSettings,
            },
        }

        let plan = {
            let mut state = self.state.lock().unwrap();
            if !state.request_pending(owner, request)
                || !state.should_persist(provider)
                || state.hydrated_rooms.contains(&room_key)
            {
                HydrationPlan::Skip
            } else {
                let limit = state.settings.message_limit;
                if state
                    .repository
                    .room_len(provider, broadcaster_id, &info.broadcaster_login)
                    >= limit
                {
                    if let Some(front) = state.repository.room_front_entry(
                        provider,
                        broadcaster_id,
                        &info.broadcaster_login,
                    ) {
                        if front.has_older_persisted {
                            state.hydrated_rooms.insert(room_key.clone());
                            HydrationPlan::Skip
                        } else {
                            HydrationPlan::ProbeFront {
                                front: Box::new(front),
                            }
                        }
                    } else {
                        state.hydrated_rooms.insert(room_key.clone());
                        HydrationPlan::Skip
                    }
                } else {
                    let recipient = state
                        .providers
                        .get(&provider)
                        .and_then(|rooms| rooms.mention_recipient.clone());
                    let notification_settings = state.notification_settings.clone();
                    HydrationPlan::Hydrate {
                        limit,
                        recipient,
                        notification_settings,
                    }
                }
            }
        };

        let (limit, recipient, notification_settings) = match plan {
            HydrationPlan::Skip => return,
            HydrationPlan::ProbeFront { front } => {
                writer.flush().await;
                let db = writer.db().clone();
                let provider_name = provider.as_str().to_owned();
                let lookup_id = broadcaster_id.to_owned();
                let lookup_login = info.broadcaster_login.clone();
                let front_message_id = front.entry.message_id().to_owned();
                let front_kind = match &front.entry {
                    ChatTimelineEntry::Chat(_) => DbHistoryEntryKind::Chat,
                    ChatTimelineEntry::System(_) => DbHistoryEntryKind::System,
                };
                let front_ts = front.entry.timestamp().to_owned();
                let front_entry_id = front.persisted_entry_id;
                let probe_result = tokio::task::spawn_blocking(move || {
                    let before = match front_entry_id {
                        Some(entry_id) => RoomHistoryBefore::EntryId(entry_id),
                        None => RoomHistoryBefore::Message {
                            kind: front_kind,
                            message_id: &front_message_id,
                            ts: Some(&front_ts),
                        },
                    };
                    db.probe_room_history_before(
                        &provider_name,
                        ChannelLookup::new(&lookup_id, &lookup_login),
                        before,
                    )
                })
                .await;
                let (resolved_entry_id, has_more) = match probe_result {
                    Ok(Ok(outcome)) => outcome,
                    Ok(Err(error)) => {
                        tracing::warn!(
                            provider = provider.as_str(),
                            broadcaster_id,
                            %error,
                            "failed to probe room scrollback boundary from sqlite"
                        );
                        return;
                    }
                    Err(error) => {
                        tracing::warn!(
                            provider = provider.as_str(),
                            broadcaster_id,
                            %error,
                            "room scrollback probe task failed"
                        );
                        return;
                    }
                };
                let mut state = self.state.lock().unwrap();
                if !state.request_pending(owner, request)
                    || !state.should_persist(provider)
                    || state.hydrated_rooms.contains(&room_key)
                {
                    return;
                }
                state.repository.mark_room_pagination(
                    provider,
                    broadcaster_id,
                    front.entry.message_id(),
                    resolved_entry_id,
                    has_more,
                );
                state.hydrated_rooms.insert(room_key);
                return;
            }
            HydrationPlan::Hydrate {
                limit,
                recipient,
                notification_settings,
            } => (limit, recipient, notification_settings),
        };

        writer.flush().await;

        let db = writer.db().clone();
        let provider_name = provider.as_str().to_owned();
        let lookup_id = broadcaster_id.to_owned();
        let lookup_login = info.broadcaster_login.clone();
        let page = match tokio::task::spawn_blocking(move || {
            db.read_room_history(
                &provider_name,
                ChannelLookup::new(&lookup_id, &lookup_login),
                None,
                limit,
            )
        })
        .await
        {
            Ok(Ok(page)) => page,
            Ok(Err(error)) => {
                tracing::warn!(
                    provider = provider.as_str(),
                    broadcaster_id,
                    %error,
                    "failed to hydrate room history from sqlite; continuing with in-memory history"
                );
                return;
            }
            Err(error) => {
                tracing::warn!(
                    provider = provider.as_str(),
                    broadcaster_id,
                    %error,
                    "room history hydration task failed; continuing with in-memory history"
                );
                return;
            }
        };

        let page_has_more = page.has_more;
        let formatter = self.timestamps.current();
        let mut hydrated_entries: Vec<PersistedTimelineEntry> = page
            .entries
            .into_iter()
            .map(|mut persisted| {
                formatter.label_entry(&mut persisted.entry);
                if let ChatTimelineEntry::Chat(chat) = &mut persisted.entry {
                    chat.mentions_current_user = recipient.as_ref().is_some_and(|recipient| {
                        notifications::message_mentions_recipient(
                            chat,
                            recipient,
                            &notification_settings,
                        )
                    });
                }
                persisted
            })
            .collect();

        let users_changed = {
            let mut state = self.state.lock().unwrap();
            if !state.request_pending(owner, request)
                || !state.should_persist(provider)
                || state.hydrated_rooms.contains(&room_key)
            {
                return;
            }
            let mention_settings_changed = state.notification_settings.mention_match_case
                != notification_settings.mention_match_case
                || state.notification_settings.mention_match_whole_username
                    != notification_settings.mention_match_whole_username
                || state.notification_settings.mention_match_bare_username
                    != notification_settings.mention_match_bare_username;
            if mention_settings_changed {
                let current_recipient = state
                    .providers
                    .get(&provider)
                    .and_then(|rooms| rooms.mention_recipient.clone());
                let current_settings = state.notification_settings.clone();
                for persisted in &mut hydrated_entries {
                    if let ChatTimelineEntry::Chat(chat) = &mut persisted.entry {
                        chat.mentions_current_user =
                            current_recipient.as_ref().is_some_and(|recipient| {
                                notifications::message_mentions_recipient(
                                    chat,
                                    recipient,
                                    &current_settings,
                                )
                            });
                    }
                }
            }

            state.hydrated_rooms.insert(room_key);
            if hydrated_entries.is_empty() {
                users::ObserveChange::default()
            } else {
                {
                    let directory = state.users.entry(provider).or_default();
                    for persisted in &mut hydrated_entries {
                        directory.enrich(&mut persisted.entry);
                    }
                }
                let EngineState {
                    repository,
                    cursor,
                    users,
                    ..
                } = &mut *state;
                let outcome = repository.hydrate_room(
                    provider,
                    broadcaster_id,
                    &info.broadcaster_login,
                    hydrated_entries,
                    page_has_more,
                    cursor,
                );
                let directory = users.entry(provider).or_default();
                let mut changed = users::ObserveChange::default();
                for entry in &outcome.hydrated_entries {
                    changed.merge(directory.observe(entry));
                }
                // Re-observe pre-existing live entries last so newer session metadata/badges win.
                for entry in &outcome.existing_entries {
                    changed.merge(directory.observe(entry));
                }
                changed
            }
        };

        if users_changed.any || users_changed.synced {
            self.mark_users_changed(users_changed);
        }
    }

    pub async fn load_older_channel_history(
        self: &Arc<Self>,
        provider: ProviderId,
        broadcaster_id: &str,
        channel_login: &str,
        before_cursor: HistoryCursor,
        limit: Option<usize>,
    ) -> Result<ChatHistoryPage, String> {
        let broadcaster_id = broadcaster_id.trim();
        let channel_login = crate::normalize_channel_login(channel_login);
        if broadcaster_id.is_empty() && channel_login.is_empty() {
            return Err("This channel reference is incomplete.".into());
        }

        let (recipient, notification_settings) = {
            let state = self.state.lock().unwrap();
            if !state.active {
                return Err("chat engine is not running".into());
            }
            if !state.should_persist(provider) || !self.history_writer_available() {
                return Ok(ChatHistoryPage {
                    entries: Vec::new(),
                    next_cursor: None,
                    has_more: false,
                    timestamp_format: self.timestamps.current().format.clone(),
                });
            }
            let recipient = state
                .providers
                .get(&provider)
                .and_then(|rooms| rooms.mention_recipient.clone());
            let notification_settings = state.notification_settings.clone();
            (recipient, notification_settings)
        };

        let Some(writer) = self.history_writer.as_ref().filter(|w| w.is_available()) else {
            return Ok(ChatHistoryPage {
                entries: Vec::new(),
                next_cursor: None,
                has_more: false,
                timestamp_format: self.timestamps.current().format.clone(),
            });
        };

        let limit = limit
            .unwrap_or(DEFAULT_HISTORY_PAGE_LIMIT)
            .clamp(1, MAX_HISTORY_PAGE_LIMIT);

        writer.flush().await;

        let db = writer.db().clone();
        let provider_name = provider.as_str().to_owned();
        let lookup_id = broadcaster_id.to_owned();
        let lookup_login = channel_login;
        let page = tokio::task::spawn_blocking(move || {
            let before = match &before_cursor {
                HistoryCursor::EntryId { entry_id } => RoomHistoryBefore::EntryId(*entry_id),
                HistoryCursor::Message {
                    kind,
                    message_id,
                    ts,
                    ..
                } => RoomHistoryBefore::Message {
                    kind: (*kind).into(),
                    message_id,
                    ts: ts.as_deref(),
                },
            };
            db.read_room_history_before(
                &provider_name,
                ChannelLookup::new(&lookup_id, &lookup_login),
                before,
                limit,
            )
        })
        .await
        .map_err(|error| format!("history pagination task failed: {error}"))?
        .map_err(|error| error.to_string())?;

        let formatter = self.timestamps.current();
        let mut entries: Vec<ChatTimelineEntry> = page
            .entries
            .into_iter()
            .map(|persisted| {
                let mut entry = persisted.entry;
                formatter.label_entry(&mut entry);
                if let ChatTimelineEntry::Chat(chat) = &mut entry {
                    chat.mentions_current_user = recipient.as_ref().is_some_and(|recipient| {
                        notifications::message_mentions_recipient(
                            chat,
                            recipient,
                            &notification_settings,
                        )
                    });
                }
                entry
            })
            .collect();

        {
            let state = self.state.lock().unwrap();
            if !state.active {
                return Err("chat engine is not running".into());
            }
            if !state.should_persist(provider) {
                return Ok(ChatHistoryPage {
                    entries: Vec::new(),
                    next_cursor: None,
                    has_more: false,
                    timestamp_format: formatter.format.clone(),
                });
            }
            let mention_settings_changed = state.notification_settings.mention_match_case
                != notification_settings.mention_match_case
                || state.notification_settings.mention_match_whole_username
                    != notification_settings.mention_match_whole_username
                || state.notification_settings.mention_match_bare_username
                    != notification_settings.mention_match_bare_username;
            if mention_settings_changed {
                let current_recipient = state
                    .providers
                    .get(&provider)
                    .and_then(|rooms| rooms.mention_recipient.clone());
                let current_settings = state.notification_settings.clone();
                for entry in &mut entries {
                    if let ChatTimelineEntry::Chat(chat) = entry {
                        chat.mentions_current_user =
                            current_recipient.as_ref().is_some_and(|recipient| {
                                notifications::message_mentions_recipient(
                                    chat,
                                    recipient,
                                    &current_settings,
                                )
                            });
                    }
                }
            }
            if let Some(directory) = state.users.get(&provider) {
                for entry in &mut entries {
                    directory.enrich(entry);
                }
            }
        }

        Ok(ChatHistoryPage {
            entries,
            next_cursor: page.oldest_cursor,
            has_more: page.has_more,
            timestamp_format: formatter.format.clone(),
        })
    }

    pub(crate) async fn prepare_user_history_feed(
        self: &Arc<Self>,
        provider: ProviderId,
        owner: &str,
        request: &ChatFeedRequest,
        scope: UserHistoryScope,
        target: UserHistoryTarget,
    ) -> Result<FeedSubscription, String> {
        struct UserHydrationPlan {
            initial_limit: usize,
            flush_cursor: u64,
            recipient: Option<notifications::MentionRecipient>,
            notification_settings: NotificationSettings,
        }

        let plan = {
            let mut state = self.state.lock().unwrap();
            if !state.request_pending(owner, request) {
                return Err("subscription canceled".into());
            }
            if !state.should_persist(provider) || !self.history_writer_available() {
                let messages = state.repository.user_history(provider, &scope, &target);
                let sub = self.register_user_subscription_locked(
                    &mut state, provider, owner, request, scope, target, messages, None,
                );
                drop(state);
                self.wake();
                return Ok(sub);
            }
            let initial_limit =
                DEFAULT_USER_HISTORY_INITIAL_LIMIT.min(state.settings.message_limit.max(1));
            let recipient = state
                .providers
                .get(&provider)
                .and_then(|rooms| rooms.mention_recipient.clone());
            let notification_settings = state.notification_settings.clone();
            UserHydrationPlan {
                initial_limit,
                flush_cursor: state.cursor,
                recipient,
                notification_settings,
            }
        };

        let UserHydrationPlan {
            initial_limit,
            flush_cursor,
            recipient,
            notification_settings,
        } = plan;

        let sqlite_result = if let Some(writer) =
            self.history_writer.as_ref().filter(|w| w.is_available())
        {
            writer.flush().await;
            let db = writer.db().clone();
            let provider_name = provider.as_str().to_owned();
            let query_scope = scope.clone();
            let query_target = target.clone();
            match tokio::task::spawn_blocking(move || {
                db.read_user_history_snapshot(
                    &provider_name,
                    &query_scope,
                    &query_target,
                    initial_limit,
                )
            })
            .await
            {
                Ok(Ok(snapshot)) => Some(snapshot),
                Ok(Err(error)) => {
                    tracing::warn!(
                        provider = provider.as_str(),
                        %error,
                        "failed to hydrate user history from sqlite; continuing with in-memory history"
                    );
                    None
                }
                Err(error) => {
                    tracing::warn!(
                        provider = provider.as_str(),
                        %error,
                        "user history hydration task failed; continuing with in-memory history"
                    );
                    None
                }
            }
        } else {
            None
        };

        let prepared_sqlite = sqlite_result.map(|mut snapshot| {
            let formatter = self.timestamps.current();
            for persisted in &mut snapshot.page.entries {
                formatter.label_entry(&mut persisted.entry);
                if let ChatTimelineEntry::Chat(chat) = &mut persisted.entry {
                    chat.mentions_current_user = recipient.as_ref().is_some_and(|recipient| {
                        notifications::message_mentions_recipient(
                            chat,
                            recipient,
                            &notification_settings,
                        )
                    });
                }
            }
            snapshot
        });

        let sub = {
            let mut state = self.state.lock().unwrap();
            if !state.request_pending(owner, request) {
                return Err("subscription canceled".into());
            }

            let Some(snapshot) = prepared_sqlite.filter(|_| state.should_persist(provider)) else {
                let messages = state.repository.user_history(provider, &scope, &target);
                let sub = self.register_user_subscription_locked(
                    &mut state, provider, owner, request, scope, target, messages, None,
                );
                drop(state);
                self.wake();
                return Ok(sub);
            };

            let (messages, pagination) = merge_user_history_snapshot_locked(
                &mut state,
                provider,
                &scope,
                &target,
                snapshot,
                flush_cursor,
                &notification_settings,
            );

            self.register_user_subscription_locked(
                &mut state,
                provider,
                owner,
                request,
                scope,
                target,
                messages,
                Some(pagination),
            )
        };

        self.wake();
        Ok(sub)
    }

    pub async fn clear_channel_history(
        self: &Arc<Self>,
        provider: ProviderId,
        broadcaster_id: &str,
        login_hint: Option<&str>,
    ) {
        let broadcaster_id = broadcaster_id.trim();
        if broadcaster_id.is_empty() {
            return;
        }
        let room_key = (provider, broadcaster_id.to_owned());
        let room_lock = {
            let mut locks = self.hydration_locks.lock().await;
            Arc::clone(
                locks
                    .entry(room_key.clone())
                    .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(()))),
            )
        };
        let _guard = room_lock.lock().await;

        struct PendingAllUserReset {
            sub_id: u64,
            target: UserHistoryTarget,
        }

        let all_user_plan = {
            let mut state = self.state.lock().unwrap();
            if !state.active {
                return;
            }
            let mut affected_logins = std::collections::HashSet::new();
            if let Some(hint) = login_hint {
                let normalized = crate::normalize_channel_login(hint);
                if !normalized.is_empty() {
                    affected_logins.insert(normalized);
                }
            }
            for login in state
                .repository
                .logins_for_broadcaster(provider, broadcaster_id)
            {
                if !login.is_empty() {
                    affected_logins.insert(login);
                }
            }
            if let Some(rooms) = state.providers.get(&provider) {
                for (login, info) in &rooms.directory {
                    if info.broadcaster_id == broadcaster_id {
                        affected_logins.insert(login.to_ascii_lowercase());
                    }
                }
            }

            state.repository.evict_room(provider, broadcaster_id);
            state.hydrated_rooms.remove(&room_key);
            for login in &affected_logins {
                state
                    .translations
                    .clear_room(&RoomRoute::new(provider, login));
            }

            let persist = state.should_persist(provider) && self.history_writer_available();
            state.cursor += 1;
            let cursor = state.cursor;
            let initial_limit =
                DEFAULT_USER_HISTORY_INITIAL_LIMIT.min(state.settings.message_limit.max(1));
            let recipient = state
                .providers
                .get(&provider)
                .and_then(|rooms| rooms.mention_recipient.clone());
            let notification_settings = state.notification_settings.clone();

            let mut pending_all_users = Vec::new();
            let EngineState {
                repository,
                subscribers,
                ..
            } = &mut *state;

            for (&sub_id, sub) in subscribers.iter_mut() {
                if sub.provider != provider {
                    continue;
                }
                match &sub.scope {
                    FeedScope::Channel(sub_login) => {
                        if affected_logins.contains(&sub_login.to_ascii_lowercase()) {
                            sub.queue.clear();
                            sub.lagged = false;
                            sub.queue.push_back(Arc::new(FeedFrame {
                                cursor,
                                timestamp_format: None,
                                event: FeedEvent::Reset {
                                    messages: Vec::new(),
                                    pagination: persist.then_some(FeedPagination {
                                        oldest_cursor: None,
                                        has_more: false,
                                        total_count: None,
                                        deleted_count: None,
                                    }),
                                },
                            }));
                        }
                    }
                    FeedScope::User {
                        scope:
                            UserHistoryScope::Channel {
                                channel_id,
                                channel_login,
                            },
                        ..
                    } => {
                        let matches_channel = channel_id == broadcaster_id
                            || affected_logins.contains(&channel_login.to_ascii_lowercase());
                        if matches_channel {
                            sub.queue.clear();
                            sub.lagged = false;
                            sub.queue.push_back(Arc::new(FeedFrame {
                                cursor,
                                timestamp_format: None,
                                event: FeedEvent::Reset {
                                    messages: Vec::new(),
                                    pagination: persist.then_some(FeedPagination {
                                        oldest_cursor: None,
                                        has_more: false,
                                        total_count: Some(0),
                                        deleted_count: Some(0),
                                    }),
                                },
                            }));
                        }
                    }
                    FeedScope::User {
                        scope: UserHistoryScope::All,
                        target,
                    } => {
                        if persist {
                            pending_all_users.push(PendingAllUserReset {
                                sub_id,
                                target: target.clone(),
                            });
                        } else {
                            let messages =
                                repository.user_history(provider, &UserHistoryScope::All, target);
                            sub.queue.clear();
                            sub.lagged = false;
                            sub.queue.push_back(Arc::new(FeedFrame {
                                cursor,
                                timestamp_format: None,
                                event: FeedEvent::Reset {
                                    messages,
                                    pagination: None,
                                },
                            }));
                        }
                    }
                    FeedScope::All => {}
                }
            }

            (!pending_all_users.is_empty()).then_some((
                pending_all_users,
                initial_limit,
                cursor,
                recipient,
                notification_settings,
            ))
        };

        self.wake();

        let Some((
            pending_all_users,
            initial_limit,
            flush_cursor,
            recipient,
            notification_settings,
        )) = all_user_plan
        else {
            return;
        };
        let Some(writer) = self.history_writer.as_ref().filter(|w| w.is_available()) else {
            return;
        };

        for item in pending_all_users {
            let db = writer.db().clone();
            let provider_name = provider.as_str().to_owned();
            let query_target = item.target.clone();
            let sqlite_result = match tokio::task::spawn_blocking(move || {
                db.read_user_history_snapshot(
                    &provider_name,
                    &UserHistoryScope::All,
                    &query_target,
                    initial_limit,
                )
            })
            .await
            {
                Ok(Ok(snapshot)) => Some(snapshot),
                Ok(Err(error)) => {
                    tracing::warn!(
                        provider = provider.as_str(),
                        %error,
                        "failed to refresh cross-channel user history after channel clear"
                    );
                    None
                }
                Err(error) => {
                    tracing::warn!(
                        provider = provider.as_str(),
                        %error,
                        "cross-channel user history refresh task failed after channel clear"
                    );
                    None
                }
            };

            let prepared_sqlite = sqlite_result.map(|mut snapshot| {
                let formatter = self.timestamps.current();
                for persisted in &mut snapshot.page.entries {
                    formatter.label_entry(&mut persisted.entry);
                    if let ChatTimelineEntry::Chat(chat) = &mut persisted.entry {
                        chat.mentions_current_user = recipient.as_ref().is_some_and(|recipient| {
                            notifications::message_mentions_recipient(
                                chat,
                                recipient,
                                &notification_settings,
                            )
                        });
                    }
                }
                snapshot
            });

            let mut state = self.state.lock().unwrap();
            if !state.active || !state.subscribers.contains_key(&item.sub_id) {
                continue;
            }
            let (messages, pagination) = if let Some(snapshot) =
                prepared_sqlite.filter(|_| state.should_persist(provider))
            {
                let (messages, pagination) = merge_user_history_snapshot_locked(
                    &mut state,
                    provider,
                    &UserHistoryScope::All,
                    &item.target,
                    snapshot,
                    flush_cursor,
                    &notification_settings,
                );
                (messages, Some(pagination))
            } else {
                let messages =
                    state
                        .repository
                        .user_history(provider, &UserHistoryScope::All, &item.target);
                (messages, None)
            };
            state.cursor += 1;
            let cursor = state.cursor;
            if let Some(sub) = state.subscribers.get_mut(&item.sub_id) {
                sub.queue.clear();
                sub.lagged = false;
                sub.queue.push_back(Arc::new(FeedFrame {
                    cursor,
                    timestamp_format: None,
                    event: FeedEvent::Reset {
                        messages,
                        pagination,
                    },
                }));
            }
            drop(state);
            self.wake();
        }
    }

    pub async fn clear_all_history(self: &Arc<Self>) {
        let mut room_locks: Vec<(RoomKey, RoomHydrationLock)> = {
            let locks = self.hydration_locks.lock().await;
            locks
                .iter()
                .map(|(k, v)| (k.clone(), Arc::clone(v)))
                .collect()
        };
        room_locks.sort_by(|(a, _), (b, _)| (a.0.as_str(), &a.1).cmp(&(b.0.as_str(), &b.1)));
        let mut _guards = Vec::with_capacity(room_locks.len());
        for (_, lock) in &room_locks {
            _guards.push(lock.lock().await);
        }

        {
            let mut state = self.state.lock().unwrap();
            if !state.active {
                return;
            }
            let persisted_providers: std::collections::HashSet<ProviderId> = state
                .providers
                .iter()
                .filter(|(_, rooms)| rooms.persist_history)
                .map(|(&provider, _)| provider)
                .collect();
            if persisted_providers.is_empty() {
                return;
            }

            for &provider in &persisted_providers {
                state.repository.clear_provider(provider);
                state.hydrated_rooms.retain(|(p, _)| *p != provider);
                state.translations.clear_provider(provider);
            }

            state.cursor += 1;
            let cursor = state.cursor;
            let persist =
                state.settings.history_persistence_enabled && self.history_writer_available();
            for sub in state.subscribers.values_mut() {
                if !persisted_providers.contains(&sub.provider) {
                    continue;
                }
                match &sub.scope {
                    FeedScope::Channel(_) => {
                        sub.queue.clear();
                        sub.lagged = false;
                        sub.queue.push_back(Arc::new(FeedFrame {
                            cursor,
                            timestamp_format: None,
                            event: FeedEvent::Reset {
                                messages: Vec::new(),
                                pagination: persist.then_some(FeedPagination {
                                    oldest_cursor: None,
                                    has_more: false,
                                    total_count: None,
                                    deleted_count: None,
                                }),
                            },
                        }));
                    }
                    FeedScope::User { .. } => {
                        sub.queue.clear();
                        sub.lagged = false;
                        sub.queue.push_back(Arc::new(FeedFrame {
                            cursor,
                            timestamp_format: None,
                            event: FeedEvent::Reset {
                                messages: Vec::new(),
                                pagination: persist.then_some(FeedPagination {
                                    oldest_cursor: None,
                                    has_more: false,
                                    total_count: Some(0),
                                    deleted_count: Some(0),
                                }),
                            },
                        }));
                    }
                    FeedScope::All => {}
                }
            }
        }
        self.wake();
    }

    #[allow(clippy::too_many_arguments)]
    fn register_user_subscription_locked(
        self: &Arc<Self>,
        state: &mut EngineState,
        provider: ProviderId,
        owner: &str,
        request: &ChatFeedRequest,
        scope: UserHistoryScope,
        target: UserHistoryTarget,
        messages: Vec<ChatTimelineEntry>,
        pagination: Option<FeedPagination>,
    ) -> FeedSubscription {
        let changed = self.changed.subscribe();
        state.next_feed += 1;
        let id = state.next_feed;
        let mut queue = VecDeque::new();
        queue.push_back(Arc::new(FeedFrame {
            cursor: state.cursor,
            timestamp_format: None,
            event: FeedEvent::Snapshot {
                messages,
                pagination,
            },
        }));
        let acknowledged = state.cursor;
        state.subscribers.insert(
            id,
            Subscriber {
                provider,
                scope: FeedScope::User { scope, target },
                queue,
                in_flight: VecDeque::new(),
                acknowledged,
                lagged: false,
            },
        );
        if let Some(record) = state.owners.get_mut(owner) {
            record.pending = false;
        }
        state.leases.insert(
            owner.to_owned(),
            RoomLease {
                request: request.clone(),
                kind: LeaseKind::User,
                feed_id: id,
                provider,
            },
        );
        FeedSubscription {
            engine: Arc::downgrade(self),
            id,
            changed,
        }
    }

    pub async fn load_older_user_history(
        self: &Arc<Self>,
        provider: ProviderId,
        scope: &UserHistoryScope,
        target: &UserHistoryTarget,
        before_cursor: HistoryCursor,
        limit: Option<usize>,
    ) -> Result<ChatHistoryPage, String> {
        let mut target = target.clone();
        target.login = target.login.trim().to_ascii_lowercase();
        target.user_id = target.user_id.filter(|id| !id.trim().is_empty());
        if target.user_id.is_none() && target.login.is_empty() {
            return Err("This user reference is incomplete.".into());
        }
        let scope = match scope {
            UserHistoryScope::All => UserHistoryScope::All,
            UserHistoryScope::Channel {
                channel_id,
                channel_login,
            } => {
                let channel_id = channel_id.trim().to_owned();
                let channel_login = crate::normalize_channel_login(channel_login);
                if channel_id.is_empty() && channel_login.is_empty() {
                    return Err("This channel reference is incomplete.".into());
                }
                UserHistoryScope::Channel {
                    channel_id,
                    channel_login,
                }
            }
        };

        let (recipient, notification_settings) = {
            let state = self.state.lock().unwrap();
            if !state.active {
                return Err("chat engine is not running".into());
            }
            if !state.should_persist(provider) || !self.history_writer_available() {
                return Ok(ChatHistoryPage {
                    entries: Vec::new(),
                    next_cursor: None,
                    has_more: false,
                    timestamp_format: self.timestamps.current().format.clone(),
                });
            }
            let recipient = state
                .providers
                .get(&provider)
                .and_then(|rooms| rooms.mention_recipient.clone());
            let notification_settings = state.notification_settings.clone();
            (recipient, notification_settings)
        };

        let Some(writer) = self.history_writer.as_ref().filter(|w| w.is_available()) else {
            return Ok(ChatHistoryPage {
                entries: Vec::new(),
                next_cursor: None,
                has_more: false,
                timestamp_format: self.timestamps.current().format.clone(),
            });
        };

        let limit = limit
            .unwrap_or(DEFAULT_HISTORY_PAGE_LIMIT)
            .clamp(1, MAX_HISTORY_PAGE_LIMIT);

        writer.flush().await;

        let db = writer.db().clone();
        let provider_name = provider.as_str().to_owned();
        let page = tokio::task::spawn_blocking(move || {
            let before = match &before_cursor {
                HistoryCursor::EntryId { entry_id } => UserHistoryBefore::EntryId(*entry_id),
                HistoryCursor::Message {
                    kind,
                    message_id,
                    ts,
                    broadcaster_id,
                } => UserHistoryBefore::Message {
                    kind: (*kind).into(),
                    message_id,
                    ts: ts.as_deref(),
                    broadcaster_id: broadcaster_id.as_deref(),
                },
            };
            db.read_user_history_before(&provider_name, &scope, &target, before, limit)
        })
        .await
        .map_err(|error| format!("user history pagination task failed: {error}"))?
        .map_err(|error| error.to_string())?;

        let formatter = self.timestamps.current();
        let mut entries: Vec<ChatTimelineEntry> = page
            .entries
            .into_iter()
            .map(|persisted| {
                let mut entry = persisted.entry;
                formatter.label_entry(&mut entry);
                if let ChatTimelineEntry::Chat(chat) = &mut entry {
                    chat.mentions_current_user = recipient.as_ref().is_some_and(|recipient| {
                        notifications::message_mentions_recipient(
                            chat,
                            recipient,
                            &notification_settings,
                        )
                    });
                }
                entry
            })
            .collect();

        {
            let state = self.state.lock().unwrap();
            if !state.active {
                return Err("chat engine is not running".into());
            }
            if !state.should_persist(provider) {
                return Ok(ChatHistoryPage {
                    entries: Vec::new(),
                    next_cursor: None,
                    has_more: false,
                    timestamp_format: formatter.format.clone(),
                });
            }
            let mention_settings_changed = state.notification_settings.mention_match_case
                != notification_settings.mention_match_case
                || state.notification_settings.mention_match_whole_username
                    != notification_settings.mention_match_whole_username
                || state.notification_settings.mention_match_bare_username
                    != notification_settings.mention_match_bare_username;
            if mention_settings_changed {
                let current_recipient = state
                    .providers
                    .get(&provider)
                    .and_then(|rooms| rooms.mention_recipient.clone());
                let current_settings = state.notification_settings.clone();
                for entry in &mut entries {
                    if let ChatTimelineEntry::Chat(chat) = entry {
                        chat.mentions_current_user =
                            current_recipient.as_ref().is_some_and(|recipient| {
                                notifications::message_mentions_recipient(
                                    chat,
                                    recipient,
                                    &current_settings,
                                )
                            });
                    }
                }
            }
            if let Some(directory) = state.users.get(&provider) {
                for entry in &mut entries {
                    directory.enrich(entry);
                }
            }
        }

        Ok(ChatHistoryPage {
            entries,
            next_cursor: page.oldest_cursor,
            has_more: page.has_more,
            timestamp_format: formatter.format.clone(),
        })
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

    #[cfg(test)]
    pub fn attach(
        &self,
        owner: &str,
        request: &ChatFeedRequest,
        login: String,
        feed_id: u64,
    ) -> bool {
        self.configure_provider_rooms(ProviderId::TWITCH, Some(membership::STEADY_ROOMS));
        self.attach_room(ProviderId::TWITCH, owner, request, login, feed_id)
    }

    pub(super) fn attach_room(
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
        let rooms = s.rooms_for_mut(provider);
        rooms.membership.open(&login);
        if let Some(failure) = rooms.failures.get_mut(&login) {
            failure.retry_at = Instant::now();
        }
        if owner == crate::MAIN_WINDOW_LABEL
            && !s.visible_live_chat.as_ref().is_some_and(|visible| {
                visible.provider == provider && visible.login.eq_ignore_ascii_case(&login)
            })
        {
            s.visible_live_chat = None;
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
        s.refresh_notice_roster_for(provider);
        drop(s);
        self.wake();
        true
    }
    pub fn attach_user_feed_for(
        &self,
        provider: ProviderId,
        owner: &str,
        request: &ChatFeedRequest,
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
        s.leases.insert(
            owner.to_owned(),
            RoomLease {
                request: request.clone(),
                kind: LeaseKind::User,
                feed_id,
                provider,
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
        let settings = settings.normalized();
        let persistence_enabled = settings.history_persistence_enabled;
        let formatter = self.timestamps.configure(&settings);
        let mut s = self.state.lock().unwrap();
        s.repository.set_limit(settings.message_limit);
        let keep_recent = settings.collection_policy().recent;
        s.settings = settings;
        if !keep_recent {
            for rooms in s.providers.values_mut() {
                rooms.membership.clear_recent();
            }
        }
        s.refresh_notice_rosters();
        drop(s);
        if let Some(writer) = &self.history_writer {
            writer.set_enabled(persistence_enabled);
        }
        if let Some(formatter) = formatter {
            let relabeled = {
                let mut state = self.state.lock().unwrap();
                state.active
                    && state
                        .notifications
                        .relabel_timestamps(|ts| formatter.label(ts))
            };
            if relabeled {
                self.publish_notifications();
            }
            self.refresh_timestamp_labels(formatter);
        }
        self.wake();
    }

    pub fn configure_notifications(&self, settings: NotificationSettings) {
        let mut s = self.state.lock().unwrap();
        s.notification_settings = settings.normalized();
    }

    pub fn prepare_frame(&self, mut frame: FeedFrame) -> FeedFrame {
        let messages = match &mut frame.event {
            FeedEvent::Message { message } => std::slice::from_mut(message),
            FeedEvent::Snapshot { messages, .. } | FeedEvent::Reset { messages, .. } => {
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
    #[cfg(debug_assertions)]
    pub(crate) fn has_history_for(&self, provider: ProviderId, login: &str) -> bool {
        !self
            .state
            .lock()
            .unwrap()
            .repository
            .history(provider, login)
            .is_empty()
    }
    #[cfg(test)]
    pub fn history_for(&self, provider: ProviderId, login: &str) -> Vec<ChatTimelineEntry> {
        self.state
            .lock()
            .unwrap()
            .repository
            .history(provider, login)
    }
    #[cfg(test)]
    pub fn user_history_for(
        &self,
        provider: ProviderId,
        scope: &UserHistoryScope,
        target: &UserHistoryTarget,
    ) -> Vec<ChatTimelineEntry> {
        self.state
            .lock()
            .unwrap()
            .repository
            .user_history(provider, scope, target)
    }
    pub fn metrics(&self) -> StoreMetrics {
        self.state.lock().unwrap().repository.metrics()
    }

    pub fn evict_unjoined_rooms(
        &self,
        twitch_cached_scopes: &std::collections::HashSet<String>,
        pinned_user_cards: &HashMap<
            ProviderId,
            (
                std::collections::HashSet<String>,
                std::collections::HashSet<String>,
            ),
        >,
    ) -> Vec<String> {
        self.evict_unjoined_rooms_at(Instant::now(), twitch_cached_scopes, pinned_user_cards)
    }

    pub fn evict_unjoined_rooms_at(
        &self,
        now: Instant,
        twitch_cached_scopes: &std::collections::HashSet<String>,
        pinned_user_cards: &HashMap<
            ProviderId,
            (
                std::collections::HashSet<String>,
                std::collections::HashSet<String>,
            ),
        >,
    ) -> Vec<String> {
        let mut state = self.state.lock().unwrap();
        let mut retained: std::collections::HashSet<(ProviderId, String)> =
            state.repository.retained_rooms().into_iter().collect();
        for scope in twitch_cached_scopes {
            retained.insert((ProviderId::TWITCH, scope.clone()));
        }

        let mut active: std::collections::HashSet<(ProviderId, String)> =
            std::collections::HashSet::new();
        let mut active_logins: HashMap<ProviderId, std::collections::HashSet<String>> =
            HashMap::new();

        for (&provider, rooms) in &state.providers {
            let logins = active_logins.entry(provider).or_default();
            for login in rooms
                .membership
                .selected
                .iter()
                .chain(rooms.membership.foreground.iter())
            {
                logins.insert(login.to_ascii_lowercase());
            }
        }

        for subscriber in state.subscribers.values() {
            match &subscriber.scope {
                FeedScope::Channel(login) => {
                    if !login.is_empty() {
                        active_logins
                            .entry(subscriber.provider)
                            .or_default()
                            .insert(login.to_ascii_lowercase());
                    }
                }
                FeedScope::User {
                    scope:
                        UserHistoryScope::Channel {
                            channel_id,
                            channel_login,
                        },
                    ..
                } => {
                    if !channel_id.is_empty() {
                        active.insert((subscriber.provider, channel_id.clone()));
                    }
                    if !channel_login.is_empty() {
                        active_logins
                            .entry(subscriber.provider)
                            .or_default()
                            .insert(channel_login.to_ascii_lowercase());
                    }
                }
                FeedScope::User {
                    scope: UserHistoryScope::All,
                    ..
                }
                | FeedScope::All => {}
            }
        }

        for (&provider, (ids, logins)) in pinned_user_cards {
            for id in ids {
                if !id.is_empty() {
                    active.insert((provider, id.clone()));
                }
            }
            if !logins.is_empty() {
                let entry = active_logins.entry(provider).or_default();
                for login in logins {
                    entry.insert(login.to_ascii_lowercase());
                }
            }
        }

        for (provider, logins) in &active_logins {
            let directory = state.providers.get(provider).map(|rooms| &rooms.directory);
            for login in logins {
                if let Some(info) = directory.and_then(|dir| dir.get(login)) {
                    active.insert((*provider, info.broadcaster_id.clone()));
                }
                if let Some(id) = state.repository.resolve_broadcaster_id(*provider, login) {
                    active.insert((*provider, id));
                }
            }
        }

        let evicted = state.unjoined_eviction.sweep(now, &retained, &active);
        let mut evicted_twitch_scopes = Vec::new();
        for (provider, broadcaster_id) in evicted {
            state.repository.evict_room(provider, &broadcaster_id);
            state
                .hydrated_rooms
                .remove(&(provider, broadcaster_id.clone()));
            if provider == ProviderId::TWITCH {
                evicted_twitch_scopes.push(broadcaster_id);
            }
        }
        if !evicted_twitch_scopes.is_empty() {
            self.eviction_generation.fetch_add(1, Ordering::Relaxed);
        }
        evicted_twitch_scopes
    }

    pub fn eviction_generation(&self) -> u64 {
        self.eviction_generation.load(Ordering::Relaxed)
    }

    #[cfg(feature = "memory-diagnostics")]
    pub fn diagnostics(&self) -> ChatEngineDiagnostics {
        let state = self.state.lock().unwrap();
        let joined_channels: usize = state
            .providers
            .values()
            .map(|rooms| rooms.status.joined)
            .sum();
        let joined_logins: HashMap<ProviderId, std::collections::HashSet<String>> = state
            .providers
            .iter()
            .map(|(provider, rooms)| (*provider, rooms.membership.selected.clone()))
            .collect();
        let store = state.repository.metrics();
        let history = state.repository.diagnostics(&joined_logins);
        let mut users = users::UserDirectoryDiagnostics::default();
        for directory in state.users.values() {
            users.add_assign(directory.diagnostics());
        }
        ChatEngineDiagnostics {
            joined_channels,
            store,
            history,
            users,
            user_sync: self.user_sync_counters.snapshot(),
        }
    }

    pub fn record_sent_message(
        &self,
        provider: ProviderId,
        broadcaster_id: &str,
        sender_id: &str,
        message: &str,
    ) {
        self.record_sent_message_at(provider, broadcaster_id, sender_id, message, Instant::now());
    }

    pub(crate) fn record_sent_message_at(
        &self,
        provider: ProviderId,
        broadcaster_id: &str,
        sender_id: &str,
        message: &str,
        now: Instant,
    ) {
        let mut s = self.state.lock().unwrap();
        if !s.active {
            return;
        }
        s.rooms_for_mut(provider)
            .recent_sends
            .record(broadcaster_id, sender_id, message, now);
    }

    pub fn duplicate_retry_after_ms(
        &self,
        provider: ProviderId,
        broadcaster_id: &str,
        sender_id: &str,
        message: &str,
    ) -> Option<u32> {
        self.duplicate_retry_after_ms_at(
            provider,
            broadcaster_id,
            sender_id,
            message,
            Instant::now(),
            jiff::Timestamp::now(),
        )
    }

    pub(crate) fn duplicate_retry_after_ms_at(
        &self,
        provider: ProviderId,
        broadcaster_id: &str,
        sender_id: &str,
        message: &str,
        now_monotonic: Instant,
        now_wall: jiff::Timestamp,
    ) -> Option<u32> {
        let normalized = crate::chat_send::normalize_duplicate_key(message);
        if normalized.is_empty() {
            return None;
        }
        let s = self.state.lock().unwrap();
        if let Some(ms) = s.providers.get(&provider).and_then(|rooms| {
            rooms.recent_sends.duplicate_retry_after_ms(
                broadcaster_id,
                sender_id,
                normalized,
                now_monotonic,
            )
        }) {
            return Some(ms);
        }
        let ts = s.repository.last_matching_user_message_ts(
            provider,
            broadcaster_id,
            sender_id,
            normalized,
        )?;
        duplicate_retry_after_ms_from_timestamp(&ts, now_wall)
    }
    pub fn shutdown(&self) {
        let _publish = self.user_publish_lock.lock().unwrap();
        let _notify_publish = self.notification_publish_lock.lock().unwrap();
        let mut s = self.state.lock().unwrap();
        s.active = false;
        s.translations.shutdown();
        s.repository.clear();
        s.hydrated_rooms.clear();
        s.users.clear();
        s.notifications = SessionNotifications::default();
        s.visible_live_chat = None;
        s.subscribers.clear();
        s.leases.clear();
        s.providers.clear();
        s.owners.clear();
        s.refresh_notice_rosters();
        drop(s);
        self.users_sync_dirty.store(false, Ordering::Release);
        if let Some(publisher) = &self.user_publisher {
            let _ = publisher(UserDirectoryPublishEvent::Reset);
        }
        if let Some(publisher) = &self.notification_publisher {
            publisher(SessionNotificationsState::default());
        }
        self.users_changed
            .send_modify(|value| *value = value.wrapping_add(1));
        self.users_sync_changed
            .send_modify(|value| *value = value.wrapping_add(1));
        self.wake();
    }
}

fn merge_user_history_snapshot_locked(
    state: &mut EngineState,
    provider: ProviderId,
    scope: &UserHistoryScope,
    target: &UserHistoryTarget,
    mut snapshot: UserHistorySnapshotPage,
    flush_cursor: u64,
    notification_settings: &NotificationSettings,
) -> (Vec<ChatTimelineEntry>, FeedPagination) {
    let mention_settings_changed = state.notification_settings.mention_match_case
        != notification_settings.mention_match_case
        || state.notification_settings.mention_match_whole_username
            != notification_settings.mention_match_whole_username
        || state.notification_settings.mention_match_bare_username
            != notification_settings.mention_match_bare_username;
    if mention_settings_changed {
        let current_recipient = state
            .providers
            .get(&provider)
            .and_then(|rooms| rooms.mention_recipient.clone());
        let current_settings = state.notification_settings.clone();
        for persisted in &mut snapshot.page.entries {
            if let ChatTimelineEntry::Chat(chat) = &mut persisted.entry {
                chat.mentions_current_user = current_recipient.as_ref().is_some_and(|recipient| {
                    notifications::message_mentions_recipient(chat, recipient, &current_settings)
                });
            }
        }
    }

    if let Some(directory) = state.users.get(&provider) {
        for persisted in &mut snapshot.page.entries {
            directory.enrich(&mut persisted.entry);
        }
    }

    let ram_entries = state.repository.user_history(provider, scope, target);
    type EntryKey = (String, std::mem::Discriminant<ChatTimelineEntry>, String);
    let entry_key = |entry: &ChatTimelineEntry| -> EntryKey {
        (
            entry.broadcaster_id().to_owned(),
            std::mem::discriminant(entry),
            entry.message_id().to_owned(),
        )
    };

    let mut ram_by_key: HashMap<EntryKey, ChatTimelineEntry> =
        HashMap::with_capacity(ram_entries.len());
    for entry in ram_entries {
        ram_by_key.insert(entry_key(&entry), entry);
    }

    let mut total_count = snapshot.total_count;
    let mut deleted_count = snapshot.deleted_count;
    let mut has_more = snapshot.page.has_more;

    let mut merged: Vec<(Option<i64>, ChatTimelineEntry)> =
        Vec::with_capacity(snapshot.page.entries.len() + 8);
    for persisted in snapshot.page.entries {
        let key = entry_key(&persisted.entry);
        if let Some(ram_entry) = ram_by_key.remove(&key) {
            let sqlite_deleted = persisted.entry.as_chat().is_some_and(|c| c.deleted);
            let ram_deleted = ram_entry.as_chat().is_some_and(|c| c.deleted);
            if !sqlite_deleted && ram_deleted {
                deleted_count = deleted_count.saturating_add(1);
            }
            merged.push((Some(persisted.entry_id), ram_entry));
        } else {
            merged.push((Some(persisted.entry_id), persisted.entry));
        }
    }

    // Only RAM entries created after flush started can be newer than the SQLite snapshot;
    // older RAM entries not in the page are already counted in SQLite before oldest_cursor.
    let mut concurrent_live: Vec<ChatTimelineEntry> = ram_by_key
        .into_values()
        .filter(|entry| entry.index() > flush_cursor)
        .collect();
    concurrent_live.sort_by_key(ChatTimelineEntry::index);
    for live in concurrent_live {
        total_count = total_count.saturating_add(1);
        if live.as_chat().is_some_and(|c| c.deleted) {
            deleted_count = deleted_count.saturating_add(1);
        }
        merged.push((None, live));
    }

    let effective_limit =
        DEFAULT_USER_HISTORY_INITIAL_LIMIT.min(state.settings.message_limit.max(1));
    if merged.len() > effective_limit {
        let drop_count = merged.len() - effective_limit;
        merged.drain(..drop_count);
        has_more = true;
    }

    let oldest_cursor = merged.first().and_then(|(entry_id, _)| *entry_id);
    let mut messages = Vec::with_capacity(merged.len());
    for (_, mut entry) in merged {
        state.cursor += 1;
        entry.set_index(state.cursor);
        messages.push(entry);
    }

    let pagination = FeedPagination {
        oldest_cursor,
        has_more,
        total_count: Some(total_count),
        deleted_count: Some(deleted_count),
    };
    (messages, pagination)
}

impl EngineState {
    pub(super) fn rooms_for_mut(&mut self, provider: ProviderId) -> &mut ProviderRooms {
        self.providers.entry(provider).or_default()
    }

    fn refresh_notice_rosters(&mut self) {
        for provider in self.notices.keys().copied().collect::<Vec<_>>() {
            self.refresh_notice_roster_for(provider);
        }
    }

    pub(super) fn refresh_notice_roster_for(&mut self, provider: ProviderId) {
        let Some(notices) = self.notices.get_mut(&provider) else {
            return;
        };
        let mut rooms = Vec::new();
        if let Some(provider_rooms) = self
            .providers
            .get(&provider)
            .filter(|_| self.active && self.settings.moderation_notices_enabled)
        {
            rooms.extend(
                provider_rooms
                    .membership
                    .foreground
                    .iter()
                    .filter(|login| provider_rooms.membership.selected.contains(*login))
                    .filter_map(|login| provider_rooms.directory.get(login).cloned()),
            );
        }
        notices.reconcile(rooms);
    }

    fn drain_user_directory_changes(&mut self) -> tauri_svelte_synced_store::MapChangeSet {
        let mut out = tauri_svelte_synced_store::MapChangeSet::default();
        for (provider, directory) in &mut self.users {
            directory.drain_pending_changes(provider.as_str(), &mut out);
        }
        out
    }

    fn should_persist(&self, provider: ProviderId) -> bool {
        self.settings.history_persistence_enabled
            && self
                .providers
                .get(&provider)
                .is_some_and(|rooms| rooms.persist_history)
    }

    fn request_pending(&self, owner: &str, request: &ChatFeedRequest) -> bool {
        self.active
            && self.owners.get(owner).is_some_and(|record| {
                record.epoch == request.epoch
                    && record.revision == request.revision
                    && record.pending
            })
    }

    fn insert_entry(
        &mut self,
        provider: ProviderId,
        mut message: ChatTimelineEntry,
        history_writer: Option<&ChatHistoryWriter>,
    ) -> (bool, users::ObserveChange) {
        if !self.active {
            return (false, users::ObserveChange::default());
        }
        let room = RoomRoute::new(provider, message.login());
        let persist = self.should_persist(provider)
            && history_writer.is_some_and(ChatHistoryWriter::is_available);
        message.set_index(self.cursor + 1);
        let directory = self.users.entry(provider).or_default();
        directory.enrich(&mut message);
        let Some(message) = self
            .repository
            .insert_with_persistence(provider, message, persist)
        else {
            return (false, users::ObserveChange::default());
        };
        if persist {
            if let Some(writer) = history_writer {
                writer.enqueue(HistoryWriteOp::InsertEntry {
                    provider: provider.as_str().to_owned(),
                    entry: Box::new(message.clone()),
                });
            }
        }
        self.cursor += 1;
        if let Some(chat) = message.as_chat() {
            self.translations.admit(&room, chat, true);
        }
        let users_changed = directory.observe(&message);
        self.publish_event(provider, &room.login, FeedEvent::Message { message }, None);
        (true, users_changed)
    }

    fn record_mention(
        &mut self,
        provider: ProviderId,
        session_id: u64,
        mention: MentionNotification,
        main_window_active: bool,
    ) -> (bool, Option<MentionAlert>) {
        use crate::types::{MentionAlertMode, VisibleMentionAlertMode};

        let seen_at_arrival = main_window_active
            && self.visible_live_chat.as_ref().is_some_and(|visible| {
                visible.provider == provider
                    && visible.login.eq_ignore_ascii_case(&mention.channel_login)
            })
            && self.leases.get(crate::MAIN_WINDOW_LABEL).is_some_and(|lease| {
                lease.provider == provider
                    && matches!(&lease.kind, LeaseKind::Room(login) if login.eq_ignore_ascii_case(&mention.channel_login))
            });

        let Some((sequence, mention)) =
            self.notifications
                .record_mention(provider, mention, seen_at_arrival)
        else {
            return (false, None);
        };
        if seen_at_arrival {
            match self.notification_settings.visible_mention_alert_mode {
                VisibleMentionAlertMode::Off => return (true, None),
                VisibleMentionAlertMode::SoundOnly => {
                    let alert = (self.notification_settings.mentions_enabled
                        && self.notification_settings.sound_enabled)
                        .then_some(MentionAlert::SoundOnly);
                    return (true, alert);
                }
                VisibleMentionAlertMode::DesktopAlert => {}
            }
        }
        let mode = self.notification_settings.mention_alert_mode;
        if !self.notification_settings.desktop_enabled
            || !self.notification_settings.mentions_enabled
            || (mode == MentionAlertMode::OpenChatsOnly
                && !self.leases.values().any(|lease| {
                    lease.provider == provider
                        && matches!(&lease.kind, LeaseKind::Room(login) if login.eq_ignore_ascii_case(&mention.channel_login))
                }))
        {
            return (true, None);
        }
        (
            true,
            Some(MentionAlert::Desktop(DesktopMention {
                provider,
                session_id,
                sequence,
                mention,
                only_when_unfocused: mode == MentionAlertMode::OnlyWhenUnfocused,
                play_sound: self.notification_settings.sound_enabled,
            })),
        )
    }

    fn apply_translation(&mut self, room: &RoomRoute, update: ChannelMessageTranslationUpdate) {
        if !self.translations.translate_deleted_messages()
            && self
                .repository
                .message_deleted(room.provider, &room.login, &update.message_id)
        {
            return;
        }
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
            author,
        );
    }

    fn detach_owner(&mut self, owner: &str) {
        if owner == crate::MAIN_WINDOW_LABEL {
            self.visible_live_chat = None;
        }
        if let Some(lease) = self.leases.remove(owner) {
            self.subscribers.remove(&lease.feed_id);
            if let LeaseKind::Room(login) = lease.kind {
                if !self
                    .leases
                    .values()
                    .any(|other| other.provider == lease.provider && matches!(&other.kind, LeaseKind::Room(other_login) if other_login == &login))
                {
                    let record_recent = self.settings.collection_policy().recent;
                    let rooms = self.rooms_for_mut(lease.provider);
                    rooms.membership.close(&login, record_recent, rooms.recent_limit);
                    self.translations.close(&RoomRoute::new(lease.provider, &login));
                }
                self.refresh_notice_roster_for(lease.provider);
            }
        }
    }
    pub fn unavailable_for(&mut self, provider: ProviderId, login: &str, error: String) {
        self.fail_room_for(provider, login, error, Instant::now());
    }
    pub fn fail_room_for(
        &mut self,
        provider: ProviderId,
        login: &str,
        error: String,
        now: Instant,
    ) {
        let rooms = self.rooms_for_mut(provider);
        let previous = rooms.failures.get(login);
        let changed = previous.is_none_or(|failure| failure.reason != error);
        let attempts = previous.map_or(1, |failure| failure.attempts.saturating_add(1));
        rooms.failures.insert(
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
        self.publish_event(provider, login, FeedEvent::Unavailable { error }, None);
    }
    fn publish_event(
        &mut self,
        provider: ProviderId,
        login: &str,
        event: FeedEvent,
        translation_author: Option<MessageAuthor>,
    ) {
        let frame = Arc::new(FeedFrame {
            cursor: self.cursor,
            timestamp_format: None,
            event,
        });
        for subscriber in self.subscribers.values_mut() {
            if subscriber.provider != provider {
                continue;
            }
            let deliver = match &subscriber.scope {
                FeedScope::Channel(channel) => channel == login,
                FeedScope::User { scope, target } => match &frame.event {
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
                    FeedEvent::Moderation { event } => {
                        scope.matches_channel(
                            &event.broadcaster_user_id,
                            &event.broadcaster_user_login,
                        ) && match &event.action {
                            moderation::ModerationAction::MessageDeleted {
                                target: mod_target,
                                ..
                            }
                            | moderation::ModerationAction::UserMessagesCleared {
                                target: mod_target,
                            } => target.matches_author(&mod_target.user_id, &mod_target.login),
                            moderation::ModerationAction::ChatCleared => {
                                self.settings.clear_chat_on_chat_cleared
                            }
                        }
                    }
                    _ => false,
                },
                FeedScope::All => true,
            };
            if !deliver || subscriber.lagged {
                continue;
            }
            if subscriber.queue.len() >= FEED_CAPACITY {
                subscriber.queue.clear();
                subscriber.lagged = true;
            } else {
                subscriber.queue.push_back(frame.clone());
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
                    FeedScope::Channel(login) => {
                        let snapshot = s.repository.room_snapshot(sub.provider, login);
                        let pagination = (s.should_persist(sub.provider)
                            && engine.history_writer_available())
                        .then_some(FeedPagination {
                            oldest_cursor: snapshot.oldest_cursor,
                            has_more: snapshot.has_more,
                            total_count: None,
                            deleted_count: None,
                        });
                        FeedEvent::Reset {
                            messages: snapshot.messages,
                            pagination,
                        }
                    }
                    FeedScope::User { scope, target } => {
                        let mut messages = s.repository.user_history(sub.provider, scope, target);
                        let persist =
                            s.should_persist(sub.provider) && engine.history_writer_available();
                        if persist {
                            let initial_limit = DEFAULT_USER_HISTORY_INITIAL_LIMIT
                                .min(s.settings.message_limit.max(1));
                            if messages.len() > initial_limit {
                                let drop_count = messages.len() - initial_limit;
                                messages.drain(..drop_count);
                            }
                        }
                        let pagination = persist.then_some(FeedPagination {
                            oldest_cursor: None,
                            has_more: !messages.is_empty(),
                            total_count: None,
                            deleted_count: None,
                        });
                        FeedEvent::Reset {
                            messages,
                            pagination,
                        }
                    }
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
