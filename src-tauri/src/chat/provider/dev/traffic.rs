use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tauri::async_runtime::JoinHandle;
use tracing::{debug, warn};

use super::driver::{DevChannelContext, DevChannelDriver, DevChannelSink};
use super::types::{DevBadgeSpec, DevMessageInput};
use crate::chat::ingress::{IncomingChatEvent, IncomingMessage};
use crate::chat::moderation::{ModerationAction, ModerationEvent, ModerationUser};
use crate::chat::notices::{NoticeAction, NoticeEvent};
use crate::mock_gen::{
    BadgePoolConfig, ChatterConfig, ChatterPool, EmotePoolConfig, EventWeights, GeneratorConfig,
    MessageConfig, MockGenerator, RosterConfig, TimestampMode,
};

pub const PEPO_DEV_SEED_ENV: &str = "PEPO_DEV_SEED";

const EMOTE_REFRESH_INTERVAL_EVENTS: u64 = 16;

pub fn parse_seed_env(raw: Option<&str>) -> Option<u64> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() {
        return None;
    }
    match trimmed.parse::<u64>() {
        Ok(seed) => Some(seed),
        Err(error) => {
            warn!(
                env = PEPO_DEV_SEED_ENV,
                value = trimmed,
                %error,
                "ignoring invalid dev seed override"
            );
            None
        }
    }
}

pub fn derive_channel_seed(base_seed: u64, broadcaster_id: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in broadcaster_id.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    // SplitMix64 finalizer so adjacent broadcaster IDs diverge cleanly under one base seed.
    let mut z = base_seed
        .wrapping_add(hash)
        .wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

#[derive(Clone, Debug)]
pub struct TrafficProfile {
    pub backfill_count: usize,
    pub backfill_step_min_ms: u64,
    pub backfill_step_max_ms: u64,
    pub live_interval_min_ms: u64,
    pub live_interval_max_ms: u64,
    pub roster: RosterConfig,
    pub chatter: ChatterConfig,
    pub messages: MessageConfig,
    pub events: EventWeights,
}

impl TrafficProfile {
    pub fn dev_live() -> Self {
        Self {
            backfill_count: 15,
            backfill_step_min_ms: 1_200,
            backfill_step_max_ms: 3_500,
            live_interval_min_ms: 450,
            live_interval_max_ms: 1_400,
            roster: RosterConfig {
                initial_size: 24,
                max_size: 90,
                new_chatter_chance: 0.12,
                recent_message_capacity: 64,
                regular_bias: 0.65,
                ..RosterConfig::default()
            },
            chatter: ChatterConfig::default(),
            messages: MessageConfig {
                viewer_mention_chance: 0.0,
                ..MessageConfig::default()
            },
            events: EventWeights {
                chat: 970,
                moderation_delete: 12,
                moderation_clear_user: 0,
                moderation_clear_chat: 0,
                notice_timeout: 11,
                notice_ban: 5,
                notice_clear_chat: 2,
            },
        }
    }

    pub fn dev_mod() -> Self {
        Self {
            backfill_count: 12,
            backfill_step_min_ms: 1_500,
            backfill_step_max_ms: 4_000,
            live_interval_min_ms: 700,
            live_interval_max_ms: 1_900,
            roster: RosterConfig {
                initial_size: 18,
                max_size: 65,
                new_chatter_chance: 0.10,
                recent_message_capacity: 64,
                regular_bias: 0.60,
                ..RosterConfig::default()
            },
            chatter: ChatterConfig::default(),
            messages: MessageConfig {
                viewer_mention_chance: 0.0,
                ..MessageConfig::default()
            },
            events: EventWeights {
                chat: 820,
                moderation_delete: 65,
                moderation_clear_user: 0,
                moderation_clear_chat: 0,
                notice_timeout: 65,
                notice_ban: 35,
                notice_clear_chat: 15,
            },
        }
    }

    pub fn dev_broadcaster() -> Self {
        Self {
            backfill_count: 10,
            backfill_step_min_ms: 2_000,
            backfill_step_max_ms: 5_000,
            live_interval_min_ms: 1_800,
            live_interval_max_ms: 4_200,
            roster: RosterConfig {
                initial_size: 10,
                max_size: 30,
                new_chatter_chance: 0.06,
                recent_message_capacity: 48,
                regular_bias: 0.78,
                ..RosterConfig::default()
            },
            chatter: ChatterConfig::default(),
            messages: MessageConfig {
                viewer_mention_chance: 0.0,
                ..MessageConfig::default()
            },
            events: EventWeights {
                chat: 980,
                moderation_delete: 8,
                moderation_clear_user: 0,
                moderation_clear_chat: 0,
                notice_timeout: 8,
                notice_ban: 3,
                notice_clear_chat: 1,
            },
        }
    }
}

struct ChannelTrafficState {
    pool: Arc<ChatterPool>,
    generator: MockGenerator,
    active_emotes: Vec<String>,
    had_loaded_emotes: bool,
    tick: u64,
    generation: u64,
}

enum DispatchedEvent {
    Message(DevMessageInput),
    Moderation(ModerationEvent),
    Notice {
        paired_moderation: ModerationEvent,
        action: NoticeAction,
    },
}

pub struct SyntheticTrafficDriver {
    profile: TrafficProfile,
    seed_override: Option<u64>,
    channels: Mutex<HashMap<String, Arc<Mutex<ChannelTrafficState>>>>,
}

impl SyntheticTrafficDriver {
    pub fn new(profile: TrafficProfile) -> Self {
        Self {
            profile,
            seed_override: None,
            channels: Mutex::new(HashMap::new()),
        }
    }

    #[cfg(test)]
    pub fn with_seed(profile: TrafficProfile, seed: u64) -> Self {
        Self {
            profile,
            seed_override: Some(seed),
            channels: Mutex::new(HashMap::new()),
        }
    }

    fn resolve_seed(&self, broadcaster_id: &str) -> Option<u64> {
        let base = self.seed_override.or_else(|| {
            let raw = std::env::var(PEPO_DEV_SEED_ENV).ok();
            parse_seed_env(raw.as_deref())
        })?;
        Some(derive_channel_seed(base, broadcaster_id))
    }

    fn backfill_timestamp_mode(profile: &TrafficProfile) -> TimestampMode {
        let lookback_ms =
            (profile.backfill_count as u64).saturating_mul(profile.backfill_step_max_ms.max(1));
        let now = jiff::Timestamp::now();
        let start = now
            .checked_sub(jiff::SignedDuration::from_millis(lookback_ms as i64))
            .unwrap_or(now);
        TimestampMode::Synthetic {
            start,
            min_step_ms: profile.backfill_step_min_ms.max(1),
            max_step_ms: profile
                .backfill_step_max_ms
                .max(profile.backfill_step_min_ms.max(1)),
        }
    }

    fn acquire_channel_state(
        &self,
        ctx: &DevChannelContext,
        should_backfill: bool,
    ) -> (Arc<Mutex<ChannelTrafficState>>, u64, bool, usize) {
        let broadcaster_id = &ctx.descriptor.broadcaster_id;
        let timestamps = if should_backfill {
            Self::backfill_timestamp_mode(&self.profile)
        } else {
            TimestampMode::WallClock
        };

        let mut channels = self.channels.lock().unwrap();
        if let Some(existing_arc) = channels.get(broadcaster_id) {
            let mut existing = existing_arc.lock().unwrap();
            if Arc::ptr_eq(&existing.pool, &ctx.chatter_pool) {
                existing.generation = existing.generation.wrapping_add(1);
                existing.generator.set_timestamps(timestamps);
                let generation = existing.generation;
                let loaded_emotes = existing.active_emotes.len();
                return (Arc::clone(existing_arc), generation, true, loaded_emotes);
            }
        }

        let active_emotes = ctx.sink.available_emote_names();
        let had_loaded_emotes = !active_emotes.is_empty();
        let loaded_emotes = active_emotes.len();
        let seed = self.resolve_seed(broadcaster_id);
        let generator = MockGenerator::new(GeneratorConfig {
            room: ctx.descriptor.chat_room_info(),
            seed,
            timestamps,
            viewer_login: None,
            chatter_pool: Some(Arc::clone(&ctx.chatter_pool)),
            emotes: EmotePoolConfig::CustomWithFallback(active_emotes.clone()),
            badges: BadgePoolConfig::DefaultFallback,
            notice_subscription_generation: None,
            roster: self.profile.roster.clone(),
            chatter: self.profile.chatter.clone(),
            messages: self.profile.messages.clone(),
            events: self.profile.events.clone(),
        });

        let state = Arc::new(Mutex::new(ChannelTrafficState {
            pool: Arc::clone(&ctx.chatter_pool),
            generator,
            active_emotes,
            had_loaded_emotes,
            tick: 0,
            generation: 1,
        }));
        channels.insert(broadcaster_id.clone(), Arc::clone(&state));
        (state, 1, false, loaded_emotes)
    }
}

impl DevChannelDriver for SyntheticTrafficDriver {
    fn on_join(&self, ctx: DevChannelContext) -> Option<JoinHandle<()>> {
        let profile = self.profile.clone();
        let seed = self.resolve_seed(&ctx.descriptor.broadcaster_id);
        let channel_login = ctx.descriptor.login.clone();
        let should_backfill = profile.backfill_count > 0 && !ctx.sink.has_history();
        let (state_arc, my_generation, reused_roster, loaded_emotes) =
            self.acquire_channel_state(&ctx, should_backfill);

        Some(tauri::async_runtime::spawn(async move {
            debug!(
                channel = %channel_login,
                ?seed,
                reused_roster,
                backfill = if should_backfill {
                    profile.backfill_count
                } else {
                    0
                },
                loaded_emotes,
                "starting synthetic dev chat traffic"
            );

            if should_backfill {
                for _ in 0..profile.backfill_count {
                    if !ctx.sink.is_active() {
                        return;
                    }
                    let msg = {
                        let mut state = state_arc.lock().unwrap();
                        if state.generation != my_generation {
                            return;
                        }
                        state.generator.next_chat_message()
                    };
                    ctx.sink.emit_message(into_dev_message_input(msg));
                }
                let mut state = state_arc.lock().unwrap();
                if state.generation != my_generation {
                    return;
                }
                state.generator.set_timestamps(TimestampMode::WallClock);
            }

            while ctx.sink.is_active() {
                let (delay_ms, refresh_emotes) = {
                    let mut state = state_arc.lock().unwrap();
                    if state.generation != my_generation {
                        break;
                    }
                    let delay = state
                        .generator
                        .next_delay_ms(profile.live_interval_min_ms, profile.live_interval_max_ms);
                    let refresh = !state.had_loaded_emotes
                        || state.tick.is_multiple_of(EMOTE_REFRESH_INTERVAL_EVENTS);
                    (delay, refresh)
                };

                tokio::time::sleep(Duration::from_millis(delay_ms)).await;

                if !ctx.sink.is_active() {
                    break;
                }

                let latest_emotes = refresh_emotes.then(|| ctx.sink.available_emote_names());
                let dispatched = {
                    let mut state = state_arc.lock().unwrap();
                    if state.generation != my_generation {
                        break;
                    }
                    if let Some(latest) = latest_emotes {
                        if !latest.is_empty() {
                            state.had_loaded_emotes = true;
                            if latest != state.active_emotes {
                                state.active_emotes = latest;
                                let updated = state.active_emotes.clone();
                                state
                                    .generator
                                    .set_emotes(EmotePoolConfig::CustomWithFallback(updated));
                            }
                        }
                    }
                    state.tick = state.tick.wrapping_add(1);
                    let event = state.generator.next_event();
                    prepare_dispatch(&state.generator, event)
                };

                dispatch_event(&ctx.sink, dispatched);
            }
        }))
    }

    fn on_session_stop(&self) {
        self.channels.lock().unwrap().clear();
    }
}

fn into_dev_message_input(message: IncomingMessage) -> DevMessageInput {
    DevMessageInput {
        message_id: Some(message.id),
        ts: Some(message.timestamp),
        chatter_user_id: message.author_id,
        chatter_user_login: message.author_login,
        chatter_user_name: message.author_name,
        text: message.text,
        parts: message.parts,
        message_type: message.message_type,
        badges: message
            .badges
            .into_iter()
            .map(|badge| DevBadgeSpec {
                set_id: badge.set_id,
                id: badge.id,
                info: badge.info,
            })
            .collect(),
        color: message.color,
    }
}

fn paired_moderation_for_notice(
    notice: &NoticeEvent,
    generator: &MockGenerator,
) -> ModerationEvent {
    let action = match &notice.action {
        NoticeAction::UserBanned { user_id, login }
        | NoticeAction::UserTimedOut { user_id, login, .. } => {
            let display_name = generator
                .chatter_by_id(user_id)
                .map(|chatter| chatter.display_name.clone())
                .unwrap_or_else(|| login.clone());
            ModerationAction::UserMessagesCleared {
                target: ModerationUser {
                    user_id: user_id.clone(),
                    login: login.clone(),
                    display_name,
                },
            }
        }
        NoticeAction::ChatCleared => ModerationAction::ChatCleared,
    };

    ModerationEvent {
        notification_id: format!("{}-mod", notice.id),
        ts: notice.timestamp.clone(),
        broadcaster_user_id: notice.room.broadcaster_id.clone(),
        broadcaster_user_login: notice.room.broadcaster_login.clone(),
        broadcaster_user_name: notice.room.broadcaster_name.clone(),
        action,
    }
}

fn prepare_dispatch(generator: &MockGenerator, event: IncomingChatEvent) -> DispatchedEvent {
    match event {
        IncomingChatEvent::Message(message) => {
            DispatchedEvent::Message(into_dev_message_input(message))
        }
        IncomingChatEvent::Moderation(moderation) => DispatchedEvent::Moderation(moderation),
        IncomingChatEvent::Notice(notice) => {
            let paired_moderation = paired_moderation_for_notice(&notice, generator);
            DispatchedEvent::Notice {
                paired_moderation,
                action: notice.action,
            }
        }
    }
}

fn dispatch_event(sink: &DevChannelSink, event: DispatchedEvent) {
    match event {
        DispatchedEvent::Message(message) => {
            sink.emit_message(message);
        }
        DispatchedEvent::Moderation(moderation) => {
            sink.emit_moderation(moderation);
        }
        DispatchedEvent::Notice {
            paired_moderation,
            action,
        } => {
            sink.emit_moderation(paired_moderation);
            sink.emit_notice(action);
        }
    }
}
