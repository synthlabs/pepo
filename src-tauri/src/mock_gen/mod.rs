use std::sync::Arc;

use rand::rngs::StdRng;
use rand::{RngExt, SeedableRng};

use crate::chat::ingress::{IncomingBadge, IncomingChatEvent, IncomingMessage};
use crate::chat::moderation::{ModerationAction, ModerationEvent, ModerationUser};
use crate::chat::notices::{NoticeAction, NoticeEvent};
use crate::types::{ChannelMessageType, ChatRoomInfo};

pub(crate) mod messages;
pub(crate) mod names;
pub(crate) mod roster;

#[cfg(test)]
mod tests;

use messages::generate_message;
use names::{default_badges, FALLBACK_EMOTES};
use roster::ChatterRoster;
pub(crate) use roster::{ChatterIdentity, ChatterPool};

const DEFAULT_SYNTHETIC_START_MS: i64 = 1_767_225_600_000; // 2026-01-01T00:00:00Z
const TIMEOUT_DURATIONS_SECS: &[u64] = &[10, 30, 60, 300, 600, 1800, 3600];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BadgeSpec {
    pub set_id: String,
    pub id: String,
    pub info: String,
}

impl BadgeSpec {
    pub fn new(set_id: impl Into<String>, id: impl Into<String>) -> Self {
        Self {
            set_id: set_id.into(),
            id: id.into(),
            info: String::new(),
        }
    }

    pub fn to_incoming(&self) -> IncomingBadge {
        IncomingBadge {
            set_id: self.set_id.clone(),
            id: self.id.clone(),
            info: self.info.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GeneratedChatter {
    pub user_id: String,
    pub login: String,
    pub display_name: String,
    pub color: String,
    pub badges: Vec<BadgeSpec>,
}

#[derive(Clone, Debug)]
pub(crate) enum TimestampMode {
    Synthetic {
        start: jiff::Timestamp,
        min_step_ms: u64,
        max_step_ms: u64,
    },
    WallClock,
}

impl Default for TimestampMode {
    fn default() -> Self {
        Self::Synthetic {
            start: jiff::Timestamp::from_millisecond(DEFAULT_SYNTHETIC_START_MS)
                .expect("valid default timestamp"),
            min_step_ms: 400,
            max_step_ms: 3_500,
        }
    }
}

#[allow(dead_code, reason = "full pool configuration surface for mock_gen")]
#[derive(Clone, Debug, Default)]
pub(crate) enum EmotePoolConfig {
    #[default]
    DefaultFallback,
    Custom(Vec<String>),
    CustomWithFallback(Vec<String>),
}

impl EmotePoolConfig {
    pub(crate) fn resolve(&self) -> Vec<String> {
        match self {
            Self::DefaultFallback => FALLBACK_EMOTES.iter().map(|s| (*s).to_owned()).collect(),
            Self::Custom(pool) => pool.clone(),
            Self::CustomWithFallback(pool) if !pool.is_empty() => pool.clone(),
            Self::CustomWithFallback(_) => {
                FALLBACK_EMOTES.iter().map(|s| (*s).to_owned()).collect()
            }
        }
    }
}

#[allow(dead_code, reason = "full pool configuration surface for mock_gen")]
#[derive(Clone, Debug, Default)]
pub(crate) enum BadgePoolConfig {
    #[default]
    DefaultFallback,
    Custom(Vec<BadgeSpec>),
    CustomWithFallback(Vec<BadgeSpec>),
}

impl BadgePoolConfig {
    pub(crate) fn resolve(&self) -> Vec<BadgeSpec> {
        match self {
            Self::DefaultFallback => default_badges(),
            Self::Custom(pool) => pool.clone(),
            Self::CustomWithFallback(pool) if !pool.is_empty() => pool.clone(),
            Self::CustomWithFallback(_) => default_badges(),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct RosterConfig {
    pub initial_size: usize,
    pub max_size: usize,
    pub new_chatter_chance: f64,
    pub recent_message_capacity: usize,
    pub regular_bias: f64,
    pub shared_pool_reuse_chance: f64,
}

impl Default for RosterConfig {
    fn default() -> Self {
        Self {
            initial_size: 20,
            max_size: 80,
            new_chatter_chance: 0.10,
            recent_message_capacity: 64,
            regular_bias: 0.65,
            shared_pool_reuse_chance: 0.40,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ChatterConfig {
    pub non_ascii_display_name_chance: f64,
    pub badge_chance: f64,
    pub max_badges: usize,
    pub empty_color_chance: f64,
}

impl Default for ChatterConfig {
    fn default() -> Self {
        Self {
            non_ascii_display_name_chance: 0.08,
            badge_chance: 0.45,
            max_badges: 2,
            empty_color_chance: 0.05,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ArchetypeWeights {
    pub emote_only: u32,
    pub short_reaction: u32,
    pub commentary: u32,
    pub question: u32,
    pub hype_combo: u32,
    pub mention_reply: u32,
    pub multi_clause: u32,
}

impl Default for ArchetypeWeights {
    fn default() -> Self {
        Self {
            emote_only: 14,
            short_reaction: 26,
            commentary: 22,
            question: 10,
            hype_combo: 12,
            mention_reply: 10,
            multi_clause: 6,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct MessageConfig {
    pub archetypes: ArchetypeWeights,
    pub emote_chance: f64,
    pub mention_chance: f64,
    pub viewer_mention_chance: f64,
    pub caps_chance: f64,
    pub elongation_chance: f64,
    pub punctuation_chance: f64,
}

impl Default for MessageConfig {
    fn default() -> Self {
        Self {
            archetypes: ArchetypeWeights::default(),
            emote_chance: 0.45,
            mention_chance: 0.14,
            viewer_mention_chance: 0.15,
            caps_chance: 0.10,
            elongation_chance: 0.12,
            punctuation_chance: 0.25,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct EventWeights {
    pub chat: u32,
    pub moderation_delete: u32,
    pub moderation_clear_user: u32,
    pub moderation_clear_chat: u32,
    pub notice_timeout: u32,
    pub notice_ban: u32,
    pub notice_clear_chat: u32,
}

impl Default for EventWeights {
    fn default() -> Self {
        Self {
            chat: 940,
            moderation_delete: 18,
            moderation_clear_user: 10,
            moderation_clear_chat: 4,
            notice_timeout: 16,
            notice_ban: 8,
            notice_clear_chat: 4,
        }
    }
}

#[derive(Clone)]
pub(crate) struct GeneratorConfig {
    pub room: ChatRoomInfo,
    pub seed: Option<u64>,
    pub timestamps: TimestampMode,
    pub viewer_login: Option<String>,
    pub chatter_pool: Option<Arc<ChatterPool>>,
    pub emotes: EmotePoolConfig,
    pub badges: BadgePoolConfig,
    pub notice_subscription_generation: Option<u64>,
    pub roster: RosterConfig,
    pub chatter: ChatterConfig,
    pub messages: MessageConfig,
    pub events: EventWeights,
}

impl Default for GeneratorConfig {
    fn default() -> Self {
        Self {
            room: ChatRoomInfo {
                broadcaster_id: "900000000".into(),
                broadcaster_login: "mockchannel".into(),
                broadcaster_name: "MockChannel".into(),
            },
            seed: None,
            timestamps: TimestampMode::default(),
            viewer_login: None,
            chatter_pool: None,
            emotes: EmotePoolConfig::default(),
            badges: BadgePoolConfig::default(),
            notice_subscription_generation: None,
            roster: RosterConfig::default(),
            chatter: ChatterConfig::default(),
            messages: MessageConfig::default(),
            events: EventWeights::default(),
        }
    }
}

enum EventKind {
    Chat,
    ModDelete,
    ModClearUser,
    ModClearChat,
    NoticeTimeout,
    NoticeBan,
    NoticeClearChat,
}

struct ClockState {
    mode: TimestampMode,
    current_synthetic: Option<jiff::Timestamp>,
}

impl ClockState {
    fn new(mode: TimestampMode) -> Self {
        Self {
            mode,
            current_synthetic: None,
        }
    }

    fn set_mode(&mut self, mode: TimestampMode) {
        self.mode = mode;
        self.current_synthetic = None;
    }

    fn next_timestamp(&mut self, rng: &mut StdRng) -> String {
        match &self.mode {
            TimestampMode::WallClock => jiff::Timestamp::now().to_string(),
            TimestampMode::Synthetic {
                start,
                min_step_ms,
                max_step_ms,
            } => {
                let ts = match self.current_synthetic {
                    None => *start,
                    Some(prev) => {
                        let lo = (*min_step_ms).max(1);
                        let hi = (*max_step_ms).max(lo);
                        let step = rng.random_range(lo..=hi) as i64;
                        prev.checked_add(jiff::SignedDuration::from_millis(step))
                            .unwrap_or(prev)
                    }
                };
                self.current_synthetic = Some(ts);
                ts.to_string()
            }
        }
    }
}

pub(crate) struct MockGenerator {
    config: GeneratorConfig,
    rng: StdRng,
    clock: ClockState,
    roster: ChatterRoster,
    emote_pool: Vec<String>,
    badge_pool: Vec<BadgeSpec>,
}

impl MockGenerator {
    pub fn new(config: GeneratorConfig) -> Self {
        let mut rng = match config.seed {
            Some(seed) => StdRng::seed_from_u64(seed),
            None => StdRng::from_rng(&mut rand::rng()),
        };
        let emote_pool = config.emotes.resolve();
        let badge_pool = config.badges.resolve();
        let clock = ClockState::new(config.timestamps.clone());
        let pool = config
            .chatter_pool
            .clone()
            .unwrap_or_else(|| Arc::new(ChatterPool::default_isolated()));
        let roster =
            ChatterRoster::new(pool, &config.roster, &config.chatter, &badge_pool, &mut rng);
        Self {
            config,
            rng,
            clock,
            roster,
            emote_pool,
            badge_pool,
        }
    }

    #[allow(dead_code, reason = "convenience constructor for tests and callers")]
    pub fn seeded(seed: u64) -> Self {
        Self::new(GeneratorConfig {
            seed: Some(seed),
            ..GeneratorConfig::default()
        })
    }

    pub fn set_emotes(&mut self, emotes: EmotePoolConfig) {
        self.emote_pool = emotes.resolve();
        self.config.emotes = emotes;
    }

    pub fn set_timestamps(&mut self, timestamps: TimestampMode) {
        self.clock.set_mode(timestamps.clone());
        self.config.timestamps = timestamps;
    }

    pub fn next_delay_ms(&mut self, min_ms: u64, max_ms: u64) -> u64 {
        let hi = max_ms.max(min_ms);
        self.rng.random_range(min_ms..=hi)
    }

    #[allow(dead_code, reason = "public inspection API for tests and callers")]
    pub fn roster(&self) -> &[GeneratedChatter] {
        self.roster.chatters()
    }

    pub fn chatter_by_id(&self, user_id: &str) -> Option<&GeneratedChatter> {
        self.roster.chatter_by_id(user_id)
    }

    pub fn next_event(&mut self) -> IncomingChatEvent {
        let kind = self.pick_event_kind();
        match kind {
            EventKind::Chat => IncomingChatEvent::Message(self.next_chat_message()),
            EventKind::ModDelete => self
                .build_moderation_delete()
                .map(IncomingChatEvent::Moderation)
                .unwrap_or_else(|| IncomingChatEvent::Message(self.next_chat_message())),
            EventKind::ModClearUser => self
                .build_moderation_clear_user()
                .map(IncomingChatEvent::Moderation)
                .unwrap_or_else(|| IncomingChatEvent::Message(self.next_chat_message())),
            EventKind::ModClearChat => {
                IncomingChatEvent::Moderation(self.build_moderation_clear_chat())
            }
            EventKind::NoticeTimeout => self
                .build_notice_timeout()
                .map(IncomingChatEvent::Notice)
                .unwrap_or_else(|| IncomingChatEvent::Message(self.next_chat_message())),
            EventKind::NoticeBan => self
                .build_notice_ban()
                .map(IncomingChatEvent::Notice)
                .unwrap_or_else(|| IncomingChatEvent::Message(self.next_chat_message())),
            EventKind::NoticeClearChat => IncomingChatEvent::Notice(self.build_notice_clear_chat()),
        }
    }

    pub fn next_chat_message(&mut self) -> IncomingMessage {
        let speaker = self.roster.pick_speaker(
            &self.config.roster,
            &self.config.chatter,
            &self.badge_pool,
            &mut self.rng,
        );
        let mention_target = self.roster.pick_mention_target(
            &speaker.user_id,
            self.config.viewer_login.as_deref(),
            self.config.messages.viewer_mention_chance,
            &mut self.rng,
        );
        let (text, parts) = generate_message(
            &self.config.messages,
            &self.emote_pool,
            mention_target.as_ref(),
            &mut self.rng,
        );
        let id = self.next_uuid();
        let timestamp = self.clock.next_timestamp(&mut self.rng);
        self.roster
            .record_message(&id, &speaker, self.config.roster.recent_message_capacity);
        IncomingMessage {
            room: self.config.room.clone(),
            id,
            timestamp,
            author_id: speaker.user_id,
            author_login: speaker.login,
            author_name: speaker.display_name,
            text,
            parts,
            message_type: ChannelMessageType::Text,
            badges: speaker.badges.iter().map(BadgeSpec::to_incoming).collect(),
            color: speaker.color,
        }
    }

    #[allow(dead_code, reason = "direct pull API from plan_6a58f50d9970")]
    pub fn next_moderation_event(&mut self) -> Option<ModerationEvent> {
        let w = &self.config.events;
        let total = w.moderation_delete + w.moderation_clear_user + w.moderation_clear_chat;
        if total == 0 {
            return None;
        }
        let roll = self.rng.random_range(0..total);
        if roll < w.moderation_delete {
            self.build_moderation_delete()
                .or_else(|| self.build_moderation_clear_user())
                .or_else(|| Some(self.build_moderation_clear_chat()))
        } else if roll < w.moderation_delete + w.moderation_clear_user {
            self.build_moderation_clear_user()
                .or_else(|| Some(self.build_moderation_clear_chat()))
        } else {
            Some(self.build_moderation_clear_chat())
        }
    }

    #[allow(dead_code, reason = "direct pull API from plan_6a58f50d9970")]
    pub fn next_notice_event(&mut self) -> Option<NoticeEvent> {
        let w = &self.config.events;
        let total = w.notice_timeout + w.notice_ban + w.notice_clear_chat;
        if total == 0 {
            return None;
        }
        let roll = self.rng.random_range(0..total);
        if roll < w.notice_timeout {
            self.build_notice_timeout()
                .or_else(|| Some(self.build_notice_clear_chat()))
        } else if roll < w.notice_timeout + w.notice_ban {
            self.build_notice_ban()
                .or_else(|| Some(self.build_notice_clear_chat()))
        } else {
            Some(self.build_notice_clear_chat())
        }
    }

    #[allow(dead_code, reason = "batch pull API from plan_6a58f50d9970")]
    pub fn next_batch(&mut self, count: usize) -> Vec<IncomingChatEvent> {
        (0..count).map(|_| self.next_event()).collect()
    }

    fn pick_event_kind(&mut self) -> EventKind {
        let w = &self.config.events;
        let weights = [
            (EventKind::Chat, w.chat),
            (EventKind::ModDelete, w.moderation_delete),
            (EventKind::ModClearUser, w.moderation_clear_user),
            (EventKind::ModClearChat, w.moderation_clear_chat),
            (EventKind::NoticeTimeout, w.notice_timeout),
            (EventKind::NoticeBan, w.notice_ban),
            (EventKind::NoticeClearChat, w.notice_clear_chat),
        ];
        let total: u32 = weights.iter().map(|(_, weight)| *weight).sum();
        if total == 0 {
            return EventKind::Chat;
        }
        let mut roll = self.rng.random_range(0..total);
        for (kind, weight) in weights {
            if roll < weight {
                return kind;
            }
            roll -= weight;
        }
        EventKind::Chat
    }

    fn build_moderation_delete(&mut self) -> Option<ModerationEvent> {
        let recorded = self.roster.take_deletable_message(&mut self.rng)?;
        Some(self.moderation_event(ModerationAction::MessageDeleted {
            target: ModerationUser {
                user_id: recorded.author_id,
                login: recorded.author_login,
                display_name: recorded.author_name,
            },
            message_id: recorded.message_id,
        }))
    }

    fn build_moderation_clear_user(&mut self) -> Option<ModerationEvent> {
        let target = self.roster.pick_moderation_target(&mut self.rng)?;
        self.roster.record_user_cleared(&target.user_id);
        Some(
            self.moderation_event(ModerationAction::UserMessagesCleared {
                target: ModerationUser {
                    user_id: target.user_id,
                    login: target.login,
                    display_name: target.display_name,
                },
            }),
        )
    }

    fn build_moderation_clear_chat(&mut self) -> ModerationEvent {
        self.roster.record_chat_cleared();
        self.moderation_event(ModerationAction::ChatCleared)
    }

    fn build_notice_timeout(&mut self) -> Option<NoticeEvent> {
        let target = self.roster.pick_moderation_target(&mut self.rng)?;
        self.roster.record_user_cleared(&target.user_id);
        let idx = self.rng.random_range(0..TIMEOUT_DURATIONS_SECS.len());
        let duration_secs = TIMEOUT_DURATIONS_SECS[idx];
        Some(self.notice_event(NoticeAction::UserTimedOut {
            user_id: target.user_id,
            login: target.login,
            duration_secs,
        }))
    }

    fn build_notice_ban(&mut self) -> Option<NoticeEvent> {
        let target = self.roster.pick_moderation_target(&mut self.rng)?;
        self.roster.record_user_banned(&target.user_id);
        Some(self.notice_event(NoticeAction::UserBanned {
            user_id: target.user_id,
            login: target.login,
        }))
    }

    fn build_notice_clear_chat(&mut self) -> NoticeEvent {
        self.roster.record_chat_cleared();
        self.notice_event(NoticeAction::ChatCleared)
    }

    fn moderation_event(&mut self, action: ModerationAction) -> ModerationEvent {
        ModerationEvent {
            notification_id: self.next_uuid(),
            ts: self.clock.next_timestamp(&mut self.rng),
            broadcaster_user_id: self.config.room.broadcaster_id.clone(),
            broadcaster_user_login: self.config.room.broadcaster_login.clone(),
            broadcaster_user_name: self.config.room.broadcaster_name.clone(),
            action,
        }
    }

    fn notice_event(&mut self, action: NoticeAction) -> NoticeEvent {
        NoticeEvent {
            id: self.next_uuid(),
            timestamp: self.clock.next_timestamp(&mut self.rng),
            room: self.config.room.clone(),
            subscription_generation: self.config.notice_subscription_generation,
            action,
        }
    }

    fn next_uuid(&mut self) -> String {
        let mut bytes = [0u8; 16];
        bytes[..8].copy_from_slice(&self.rng.random::<u64>().to_le_bytes());
        bytes[8..].copy_from_slice(&self.rng.random::<u64>().to_le_bytes());
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        format!(
            "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
            bytes[0],
            bytes[1],
            bytes[2],
            bytes[3],
            bytes[4],
            bytes[5],
            bytes[6],
            bytes[7],
            bytes[8],
            bytes[9],
            bytes[10],
            bytes[11],
            bytes[12],
            bytes[13],
            bytes[14],
            bytes[15],
        )
    }
}
