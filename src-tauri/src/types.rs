use serde::{Deserialize, Serialize};
use specta::Type;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use twitch_oauth2::TwitchToken;

use crate::{badgemanager::Badge, message};

pub const APP_SETTINGS_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, Type, Default)]
#[serde(default)]
pub struct AuthState {
    pub phase: AuthPhase,
    pub device_code: String,
    pub verification_uri: String,
    pub token: Option<UserToken>,
}

pub const DEFAULT_LOGIN_ACTIVATION_DELAY_MS: u64 = 2200;
const LEGACY_LOGIN_ACTIVATION_DELAY_MS: [u64; 2] = [500, 1400];

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum AuthPhase {
    #[default]
    Unauthorized,
    WaitingForDeviceCode,
    ShowingDeviceCode,
    WaitingForAuth,
    FailedAuth,
    Authorized,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum LoginOutcome {
    Authorized { token: UserToken },
    Cancelled,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Type)]
#[serde(default)]
pub struct AppSettings {
    pub schema_version: u32,
    pub appearance: AppearanceSettings,
    pub chat: ChatSettings,
    pub notifications: NotificationSettings,
    pub translation: TranslationSettings,
    pub emotes: EmoteSettings,
    pub channel_cache: ChannelCacheSettings,
    pub auth: AuthSettings,
    pub eventsub: EventSubSettings,
    pub providers: ProviderSettings,
    pub network: NetworkSettings,
    pub diagnostics: DiagnosticsSettings,
}

impl AppSettings {
    pub fn normalized(mut self) -> Self {
        self.schema_version = APP_SETTINGS_SCHEMA_VERSION;
        self.chat = self.chat.normalized();
        self.notifications = self.notifications.normalized();
        self.translation = self.translation.normalized();
        self.emotes = self.emotes.normalized();
        self.channel_cache = self.channel_cache.normalized();
        self.auth = self.auth.normalized();
        self.eventsub = self.eventsub.normalized();
        self.providers = self.providers.normalized();
        self.network = self.network.normalized();
        self
    }
}

pub fn migrate_app_settings(mut value: serde_json::Value) -> (AppSettings, bool) {
    let mut migrated = false;
    if let Some(root) = value.as_object_mut() {
        let missing_notifications = root
            .get("notifications")
            .is_none_or(serde_json::Value::is_null);
        if missing_notifications {
            if let Some(chat) = root.get("chat").and_then(serde_json::Value::as_object) {
                let mut notifications = serde_json::Map::new();
                let mappings = [
                    ("desktop_mention_notifications", "desktop_enabled"),
                    ("desktop_mention_notification_sound", "sound_enabled"),
                    ("mention_alert_mode", "mention_alert_mode"),
                    ("mention_match_case", "mention_match_case"),
                    (
                        "mention_match_whole_username",
                        "mention_match_whole_username",
                    ),
                    ("mention_match_bare_username", "mention_match_bare_username"),
                ];
                for (legacy_key, next_key) in mappings {
                    if let Some(legacy_value) = chat.get(legacy_key) {
                        notifications.insert(next_key.to_owned(), legacy_value.clone());
                        migrated = true;
                    }
                }
                if migrated {
                    root.insert(
                        "notifications".to_owned(),
                        serde_json::Value::Object(notifications),
                    );
                }
            }
        }
    }
    let settings = serde_json::from_value::<AppSettings>(value)
        .unwrap_or_default()
        .normalized();
    (settings, migrated)
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type)]
#[serde(default)]
pub struct ChannelCacheSettings {
    pub recurring_poll_enabled: bool,
    pub poll_interval_secs: u64,
    pub error_log_throttle_enabled: bool,
    pub error_log_throttle_secs: u64,
    pub user_lookup_chunk_size: usize,
}

impl Default for ChannelCacheSettings {
    fn default() -> Self {
        Self {
            recurring_poll_enabled: true,
            poll_interval_secs: 60,
            error_log_throttle_enabled: true,
            error_log_throttle_secs: 300,
            user_lookup_chunk_size: 100,
        }
    }
}

impl ChannelCacheSettings {
    pub fn normalized(mut self) -> Self {
        let defaults = Self::default();
        self.poll_interval_secs =
            u64_or_default(self.poll_interval_secs, defaults.poll_interval_secs);
        self.error_log_throttle_secs = u64_or_default(
            self.error_log_throttle_secs,
            defaults.error_log_throttle_secs,
        );
        self.user_lookup_chunk_size =
            usize_or_default(self.user_lookup_chunk_size, defaults.user_lookup_chunk_size);
        self
    }

    pub fn poll_interval(self) -> Duration {
        Duration::from_secs(self.poll_interval_secs)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type)]
#[serde(default)]
pub struct AuthSettings {
    pub login_activation_delay_ms: u64,
    pub refresh_supervisor_tick_secs: u64,
    pub validation_interval_secs: u64,
    pub refresh_if_remaining_lt_secs: u64,
}

impl Default for AuthSettings {
    fn default() -> Self {
        Self {
            login_activation_delay_ms: DEFAULT_LOGIN_ACTIVATION_DELAY_MS,
            refresh_supervisor_tick_secs: 15,
            validation_interval_secs: 300,
            refresh_if_remaining_lt_secs: 600,
        }
    }
}

impl AuthSettings {
    pub fn normalized(mut self) -> Self {
        let defaults = Self::default();
        self.login_activation_delay_ms = if self.login_activation_delay_ms == 0
            || LEGACY_LOGIN_ACTIVATION_DELAY_MS.contains(&self.login_activation_delay_ms)
        {
            defaults.login_activation_delay_ms
        } else {
            self.login_activation_delay_ms
        };
        self.refresh_supervisor_tick_secs = u64_or_default(
            self.refresh_supervisor_tick_secs,
            defaults.refresh_supervisor_tick_secs,
        );
        self.validation_interval_secs = u64_or_default(
            self.validation_interval_secs,
            defaults.validation_interval_secs,
        );
        self.refresh_if_remaining_lt_secs = u64_or_default(
            self.refresh_if_remaining_lt_secs,
            defaults.refresh_if_remaining_lt_secs,
        );
        self
    }

    pub fn login_activation_delay(self) -> Duration {
        Duration::from_millis(self.login_activation_delay_ms)
    }

    pub fn refresh_supervisor_tick(self) -> Duration {
        Duration::from_secs(self.refresh_supervisor_tick_secs)
    }

    pub fn validation_interval(self) -> Duration {
        Duration::from_secs(self.validation_interval_secs)
    }

    pub fn refresh_threshold(self) -> Duration {
        Duration::from_secs(self.refresh_if_remaining_lt_secs)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type)]
#[serde(default)]
pub struct EventSubSettings {
    pub socket_idle_timeout_secs: u64,
    pub retry_base_secs: u64,
    pub retry_max_secs: u64,
    pub debug_cost_watcher_enabled: bool,
    pub debug_cost_watcher_interval_secs: u64,
    pub repeated_log_throttle_enabled: bool,
    pub unparseable_warning_throttle_secs: u64,
    pub subscription_error_throttle_secs: u64,
}

impl Default for EventSubSettings {
    fn default() -> Self {
        Self {
            socket_idle_timeout_secs: 30,
            retry_base_secs: 5,
            retry_max_secs: 60,
            debug_cost_watcher_enabled: true,
            debug_cost_watcher_interval_secs: 30,
            repeated_log_throttle_enabled: true,
            unparseable_warning_throttle_secs: 60,
            subscription_error_throttle_secs: 300,
        }
    }
}

impl EventSubSettings {
    pub fn normalized(mut self) -> Self {
        let defaults = Self::default();
        self.socket_idle_timeout_secs = u64_or_default(
            self.socket_idle_timeout_secs,
            defaults.socket_idle_timeout_secs,
        );
        self.retry_base_secs = u64_or_default(self.retry_base_secs, defaults.retry_base_secs);
        self.retry_max_secs = u64_or_default(self.retry_max_secs, defaults.retry_max_secs);
        self.debug_cost_watcher_interval_secs = u64_or_default(
            self.debug_cost_watcher_interval_secs,
            defaults.debug_cost_watcher_interval_secs,
        );
        self.unparseable_warning_throttle_secs = u64_or_default(
            self.unparseable_warning_throttle_secs,
            defaults.unparseable_warning_throttle_secs,
        );
        self.subscription_error_throttle_secs = u64_or_default(
            self.subscription_error_throttle_secs,
            defaults.subscription_error_throttle_secs,
        );
        self
    }

    pub fn socket_idle_timeout(self) -> Duration {
        Duration::from_secs(self.socket_idle_timeout_secs)
    }

    pub fn retry_delay_secs(self, attempt: u32) -> u64 {
        let exponent = attempt.min(4);
        self.retry_base_secs
            .saturating_mul(2u64.pow(exponent))
            .min(self.retry_max_secs)
    }

    pub fn debug_cost_watcher_interval(self) -> Duration {
        Duration::from_secs(self.debug_cost_watcher_interval_secs)
    }

    pub fn unparseable_warning_throttle(self) -> Duration {
        Duration::from_secs(self.unparseable_warning_throttle_secs)
    }

    pub fn subscription_error_throttle(self) -> Duration {
        Duration::from_secs(self.subscription_error_throttle_secs)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type)]
#[serde(default)]
pub struct ProviderSettings {
    pub http_connect_timeout_secs: u64,
    pub http_request_timeout_secs: u64,
    pub metadata_retention_enabled: bool,
    pub metadata_retention_secs: u64,
    pub stale_metadata_fallback: bool,
}

impl Default for ProviderSettings {
    fn default() -> Self {
        Self {
            http_connect_timeout_secs: 15,
            http_request_timeout_secs: 30,
            metadata_retention_enabled: true,
            metadata_retention_secs: 30 * 24 * 60 * 60,
            stale_metadata_fallback: true,
        }
    }
}

impl ProviderSettings {
    pub fn normalized(mut self) -> Self {
        let defaults = Self::default();
        self.http_connect_timeout_secs = u64_or_default(
            self.http_connect_timeout_secs,
            defaults.http_connect_timeout_secs,
        );
        self.http_request_timeout_secs = u64_or_default(
            self.http_request_timeout_secs,
            defaults.http_request_timeout_secs,
        );
        self.metadata_retention_secs = u64_or_default(
            self.metadata_retention_secs,
            defaults.metadata_retention_secs,
        );
        self
    }

    pub fn http_connect_timeout(self) -> Duration {
        Duration::from_secs(self.http_connect_timeout_secs)
    }

    pub fn http_request_timeout(self) -> Duration {
        Duration::from_secs(self.http_request_timeout_secs)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type)]
#[serde(default)]
pub struct NetworkSettings {
    pub connect_timeout_secs: u64,
    pub request_timeout_secs: u64,
    pub metadata_concurrency: usize,
    pub retry_base_secs: u64,
    pub retry_max_secs: u64,
}

impl Default for NetworkSettings {
    fn default() -> Self {
        Self {
            connect_timeout_secs: 15,
            request_timeout_secs: 30,
            metadata_concurrency: 4,
            retry_base_secs: 15,
            retry_max_secs: 300,
        }
    }
}

impl NetworkSettings {
    pub fn normalized(mut self) -> Self {
        let defaults = Self::default();
        self.connect_timeout_secs =
            u64_or_default(self.connect_timeout_secs, defaults.connect_timeout_secs);
        self.request_timeout_secs =
            u64_or_default(self.request_timeout_secs, defaults.request_timeout_secs);
        self.metadata_concurrency =
            usize_or_default(self.metadata_concurrency, defaults.metadata_concurrency).min(32);
        self.retry_base_secs = u64_or_default(self.retry_base_secs, defaults.retry_base_secs);
        self.retry_max_secs =
            u64_or_default(self.retry_max_secs, defaults.retry_max_secs).max(self.retry_base_secs);
        self
    }

    pub fn retry_delay(self, attempt: u32) -> Duration {
        Duration::from_secs(
            self.retry_base_secs
                .saturating_mul(2u64.saturating_pow(attempt.saturating_sub(1).min(63)))
                .min(self.retry_max_secs),
        )
    }
}

fn u64_or_default(value: u64, fallback: u64) -> u64 {
    if value == 0 {
        fallback
    } else {
        value
    }
}

fn usize_or_default(value: usize, fallback: usize) -> usize {
    if value == 0 {
        fallback
    } else {
        value
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(default)]
pub struct AppearanceSettings {
    pub theme: AppearanceTheme,
    pub reduce_motion: ReduceMotionPreference,
}

impl Default for AppearanceSettings {
    fn default() -> Self {
        Self {
            theme: AppearanceTheme::Dark,
            reduce_motion: ReduceMotionPreference::System,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ReduceMotionPreference {
    #[default]
    System,
    On,
    Off,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum AppearanceTheme {
    System,
    Light,
    #[default]
    Dark,
}

#[derive(
    Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq, PartialOrd, Ord, Hash,
)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundChatCollection {
    Recent,
    Live,
    Offline,
}

impl BackgroundChatCollection {
    pub const ALL: [Self; 3] = [Self::Recent, Self::Live, Self::Offline];
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ChatCollectionPolicy {
    pub recent: bool,
    pub live: bool,
    pub offline: bool,
}

impl ChatCollectionPolicy {
    pub const ALL: Self = Self {
        recent: true,
        live: true,
        offline: true,
    };
    pub const OPEN_ONLY: Self = Self {
        recent: false,
        live: false,
        offline: false,
    };

    pub fn from_categories(categories: &[BackgroundChatCollection]) -> Self {
        let mut policy = Self::OPEN_ONLY;
        for category in categories {
            match category {
                BackgroundChatCollection::Recent => policy.recent = true,
                BackgroundChatCollection::Live => policy.live = true,
                BackgroundChatCollection::Offline => policy.offline = true,
            }
        }
        policy
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(default)]
pub struct DiagnosticsSettings {
    pub capture_window_errors: bool,
}

impl Default for DiagnosticsSettings {
    fn default() -> Self {
        Self {
            capture_window_errors: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(default)]
pub struct ChatSettings {
    pub background_collection: Vec<BackgroundChatCollection>,
    pub history_persistence_enabled: bool,
    pub show_history_divider: bool,
    pub message_limit: usize,
    pub initial_history_rows: u32,
    pub pause_message_gc_while_paused: bool,
    pub batch_live_messages: bool,
    pub message_batch_interval_ms: u32,
    pub message_gc_interval_ms: u32,
    pub autoscroll_threshold_px: u32,
    pub show_timestamps: bool,
    pub timestamp_locale: String,
    pub timestamp_style: TimestampStyle,
    pub show_badges: bool,
    pub inline_badge_px: u32,
    pub show_emotes: bool,
    pub alternate_backgrounds: bool,
    pub center_system_messages: bool,
    pub show_system_message_background: bool,
    pub moderation_notices_enabled: bool,
    pub deleted_message_display: DeletedMessageDisplayMode,
    pub clear_chat_on_chat_cleared: bool,
    pub retry_rejected_sends: bool,
    pub trim_trailing_whitespace: bool,
    pub show_login_for_different_display_name: bool,
    pub use_display_names_in_mentions: bool,
    pub bold_mentions: bool,
    pub mention_autocomplete_enabled: bool,
    pub highlight_mentions: bool,
    pub user_card_close_on_unfocus: bool,
    pub user_card_chrome: UserCardChrome,
    pub user_card_placement: UserCardPlacement,
}

impl Default for ChatSettings {
    fn default() -> Self {
        Self {
            background_collection: BackgroundChatCollection::ALL.to_vec(),
            history_persistence_enabled: true,
            show_history_divider: true,
            message_limit: 500,
            initial_history_rows: 40,
            pause_message_gc_while_paused: true,
            batch_live_messages: true,
            message_batch_interval_ms: 200,
            message_gc_interval_ms: 250,
            autoscroll_threshold_px: 32,
            show_timestamps: true,
            timestamp_locale: "en".to_string(),
            timestamp_style: TimestampStyle::Short,
            show_badges: true,
            inline_badge_px: 20,
            show_emotes: true,
            alternate_backgrounds: true,
            center_system_messages: false,
            show_system_message_background: true,
            moderation_notices_enabled: true,
            deleted_message_display: DeletedMessageDisplayMode::Muted,
            clear_chat_on_chat_cleared: false,
            retry_rejected_sends: true,
            trim_trailing_whitespace: true,
            show_login_for_different_display_name: true,
            use_display_names_in_mentions: false,
            bold_mentions: true,
            mention_autocomplete_enabled: true,
            highlight_mentions: true,
            user_card_close_on_unfocus: true,
            user_card_chrome: UserCardChrome::Compact,
            user_card_placement: UserCardPlacement::NearUsername,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(default)]
pub struct GoLiveChannel {
    pub provider: String,
    pub login: String,
}

impl Default for GoLiveChannel {
    fn default() -> Self {
        Self {
            provider: "twitch".to_owned(),
            login: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(default)]
pub struct NotificationSettings {
    pub desktop_enabled: bool,
    pub sound_enabled: bool,
    pub mentions_enabled: bool,
    pub mention_alert_mode: MentionAlertMode,
    pub visible_mention_alert_mode: VisibleMentionAlertMode,
    pub mention_match_case: bool,
    pub mention_match_whole_username: bool,
    pub mention_match_bare_username: bool,
    pub go_live_enabled: bool,
    pub go_live_channels: Vec<GoLiveChannel>,
}

impl Default for NotificationSettings {
    fn default() -> Self {
        Self {
            desktop_enabled: false,
            sound_enabled: true,
            mentions_enabled: true,
            mention_alert_mode: MentionAlertMode::EveryJoinedChat,
            visible_mention_alert_mode: VisibleMentionAlertMode::Off,
            mention_match_case: false,
            mention_match_whole_username: true,
            mention_match_bare_username: true,
            go_live_enabled: true,
            go_live_channels: Vec::new(),
        }
    }
}

impl NotificationSettings {
    pub fn normalized(mut self) -> Self {
        let mut seen = std::collections::HashSet::new();
        let mut channels = Vec::with_capacity(self.go_live_channels.len());
        for channel in self.go_live_channels {
            let provider = channel.provider.trim().to_lowercase();
            let provider = if provider.is_empty() {
                "twitch".to_owned()
            } else {
                provider
            };
            let login = channel
                .login
                .trim()
                .trim_start_matches(['#', '@'])
                .trim()
                .to_lowercase();
            if login.is_empty() {
                continue;
            }
            if seen.insert((provider.clone(), login.clone())) {
                channels.push(GoLiveChannel { provider, login });
            }
        }
        self.go_live_channels = channels;
        self
    }

    pub fn watches_channel(&self, provider: &str, login: &str) -> bool {
        let provider = provider.trim();
        let login = login.trim();
        self.go_live_channels.iter().any(|channel| {
            channel.provider.eq_ignore_ascii_case(provider)
                && channel.login.eq_ignore_ascii_case(login)
        })
    }

    pub fn watched_logins_for(&self, provider: &str) -> Vec<String> {
        let provider = provider.trim();
        self.go_live_channels
            .iter()
            .filter(|channel| channel.provider.eq_ignore_ascii_case(provider))
            .map(|channel| channel.login.clone())
            .collect()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum MentionAlertMode {
    #[default]
    EveryJoinedChat,
    OpenChatsOnly,
    OnlyWhenUnfocused,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum VisibleMentionAlertMode {
    #[default]
    Off,
    SoundOnly,
    DesktopAlert,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum DeletedMessageDisplayMode {
    #[default]
    Muted,
    Marker,
    Remove,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum UserCardChrome {
    #[default]
    Compact,
    Native,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum UserCardPlacement {
    #[default]
    NearUsername,
    Centered,
    Os,
}

impl ChatSettings {
    pub fn collection_policy(&self) -> ChatCollectionPolicy {
        ChatCollectionPolicy::from_categories(&self.background_collection)
    }

    pub fn normalized(mut self) -> Self {
        let defaults = Self::default();
        let policy = self.collection_policy();
        self.background_collection = BackgroundChatCollection::ALL
            .into_iter()
            .filter(|category| match category {
                BackgroundChatCollection::Recent => policy.recent,
                BackgroundChatCollection::Live => policy.live,
                BackgroundChatCollection::Offline => policy.offline,
            })
            .collect();
        if self.message_limit == 0 {
            self.message_limit = defaults.message_limit;
        }
        if !(1..=200).contains(&self.initial_history_rows) {
            self.initial_history_rows = defaults.initial_history_rows;
        }
        if self.message_batch_interval_ms == 0 {
            self.message_batch_interval_ms = defaults.message_batch_interval_ms;
        }
        if self.message_gc_interval_ms == 0 {
            self.message_gc_interval_ms = defaults.message_gc_interval_ms;
        }
        if self.autoscroll_threshold_px == 0 {
            self.autoscroll_threshold_px = defaults.autoscroll_threshold_px;
        }
        if self.inline_badge_px == 0 {
            self.inline_badge_px = defaults.inline_badge_px;
        }
        if self.timestamp_locale.trim().is_empty() {
            self.timestamp_locale = defaults.timestamp_locale;
        }
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(default)]
pub struct TranslationSettings {
    pub enabled: bool,
    pub target_language: String,
    pub layout: ChatTranslationLayout,
    pub translate_history: bool,
    pub translate_deleted_messages: bool,
    pub detection_policy: ChatDetectionPolicy,
    pub queue_policy: TranslationQueuePolicy,
    pub queue_capacity: usize,
    pub max_in_flight: usize,
}

impl Default for TranslationSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            target_language: "eng".to_owned(),
            layout: ChatTranslationLayout::Connector,
            translate_history: true,
            translate_deleted_messages: false,
            detection_policy: ChatDetectionPolicy::BestGuess,
            queue_policy: TranslationQueuePolicy::NewestFirst,
            queue_capacity: 256,
            max_in_flight: 16,
        }
    }
}

impl TranslationSettings {
    pub fn normalized(mut self) -> Self {
        if !matches!(self.target_language.as_str(), "eng" | "rus") {
            self.target_language = Self::default().target_language;
        }
        self.queue_capacity = self.queue_capacity.clamp(1, 256);
        self.max_in_flight = self.max_in_flight.clamp(1, 256);
        self
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ChatDetectionPolicy {
    ReliableOnly,
    #[default]
    BestGuess,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TranslationQueuePolicy {
    #[default]
    NewestFirst,
    OldestFirst,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ChatTranslationLayout {
    LanguageTag,
    MessageText,
    TimestampEnd,
    #[default]
    Connector,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum TimestampStyle {
    #[default]
    Short,
    Medium,
    Long,
    Full,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum EmoteTabCompletionMode {
    #[default]
    Picker,
    Inline,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum EmoteTabNoMatchBehavior {
    #[default]
    MoveFocus,
    StayInInput,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum EmoteSearchSortOrder {
    #[default]
    MostUsed,
    Default,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(default)]
pub struct EmoteSettings {
    pub providers: Vec<EmoteProviderPreference>,
    pub autocomplete_enabled: bool,
    pub tab_completion_enabled: bool,
    pub tab_completion_mode: EmoteTabCompletionMode,
    pub tab_completion_no_match_behavior: EmoteTabNoMatchBehavior,
    pub search_sort_order: EmoteSearchSortOrder,
    pub track_usage: bool,
    pub autocomplete_min_chars: usize,
    pub search_debounce_ms: u64,
    pub autocomplete_result_limit: usize,
    pub picker_result_limit: usize,
    pub picker_columns: usize,
    pub picker_max_height_px: u32,
    pub inline_emote_px: u32,
}

impl Default for EmoteSettings {
    fn default() -> Self {
        Self {
            providers: EmoteProviderId::default_preferences(),
            autocomplete_enabled: true,
            tab_completion_enabled: true,
            tab_completion_mode: EmoteTabCompletionMode::Picker,
            tab_completion_no_match_behavior: EmoteTabNoMatchBehavior::MoveFocus,
            search_sort_order: EmoteSearchSortOrder::MostUsed,
            track_usage: true,
            autocomplete_min_chars: 2,
            search_debounce_ms: 75,
            autocomplete_result_limit: 25,
            picker_result_limit: 50,
            picker_columns: 8,
            picker_max_height_px: 192,
            inline_emote_px: 28,
        }
    }
}

impl EmoteSettings {
    pub fn normalized(mut self) -> Self {
        let defaults = Self::default();
        let mut providers = Vec::new();

        for preference in self.providers {
            if !providers
                .iter()
                .any(|p: &EmoteProviderPreference| p.id == preference.id)
            {
                providers.push(preference);
            }
        }

        for preference in EmoteProviderId::default_preferences() {
            if !providers.iter().any(|p| p.id == preference.id) {
                providers.push(preference);
            }
        }

        self.providers = providers;

        if self.autocomplete_min_chars == 0 {
            self.autocomplete_min_chars = defaults.autocomplete_min_chars;
        }
        if self.search_debounce_ms == 0 {
            self.search_debounce_ms = defaults.search_debounce_ms;
        }
        if self.autocomplete_result_limit == 0 {
            self.autocomplete_result_limit = defaults.autocomplete_result_limit;
        }
        if self.picker_result_limit == 0 {
            self.picker_result_limit = defaults.picker_result_limit;
        }
        if self.picker_columns == 0 {
            self.picker_columns = defaults.picker_columns;
        }
        if self.picker_max_height_px == 0 {
            self.picker_max_height_px = defaults.picker_max_height_px;
        }
        if self.inline_emote_px == 0 {
            self.inline_emote_px = defaults.inline_emote_px;
        }

        self
    }

    pub fn provider_enabled(&self, id: EmoteProviderId) -> bool {
        self.providers
            .iter()
            .find(|preference| preference.id == id)
            .map(|preference| preference.enabled)
            .unwrap_or(true)
    }

    pub fn enabled_provider_ids_ordered(&self) -> Vec<EmoteProviderId> {
        self.providers
            .iter()
            .filter(|preference| preference.enabled)
            .map(|preference| preference.id)
            .collect()
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
pub struct EmoteProviderPreference {
    pub id: EmoteProviderId,
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum EmoteProviderId {
    Twitch,
    Bttv,
    Ffz,
    Seventv,
}

impl EmoteProviderId {
    pub fn default_preferences() -> Vec<EmoteProviderPreference> {
        vec![
            EmoteProviderPreference {
                id: EmoteProviderId::Twitch,
                enabled: true,
            },
            EmoteProviderPreference {
                id: EmoteProviderId::Bttv,
                enabled: true,
            },
            EmoteProviderPreference {
                id: EmoteProviderId::Ffz,
                enabled: true,
            },
            EmoteProviderPreference {
                id: EmoteProviderId::Seventv,
                enabled: true,
            },
        ]
    }

    pub fn provider_name(self) -> &'static str {
        match self {
            EmoteProviderId::Twitch => "TwitchProvider",
            EmoteProviderId::Bttv => "BttvProvider",
            EmoteProviderId::Ffz => "FfzProvider",
            EmoteProviderId::Seventv => "SeventvProvider",
        }
    }
}

pub fn normalize_scope_strings<I, S>(scopes: I) -> Vec<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut normalized: Vec<String> = scopes
        .into_iter()
        .map(|scope| scope.as_ref().trim().to_ascii_lowercase())
        .filter(|scope| !scope.is_empty())
        .collect();
    normalized.sort();
    normalized.dedup();
    normalized
}

#[derive(Clone, Serialize, Deserialize, Type)]
pub struct UserToken {
    /// The access token used to authenticate requests with
    pub access_token: String,
    pub client_id: String,
    /// Username of user associated with this token
    pub login: String,
    /// User ID of the user associated with this token
    pub user_id: String,
    /// The refresh token used to extend the life of this user token
    pub refresh_token: Option<String>,
    pub expires_in: u64,
    #[serde(default)]
    pub profile_image_url: String,
    /// Confirmed OAuth scopes granted to this token, or `None` for legacy tokens not yet validated.
    #[serde(default)]
    pub scopes: Option<Vec<String>>,
}

impl core::fmt::Debug for UserToken {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        let UserToken {
            access_token: _,
            client_id,
            login,
            user_id,
            refresh_token: _,
            expires_in,
            profile_image_url,
            scopes,
        } = self;
        f.debug_struct("UserToken")
            .field("access_token", &"********")
            .field("client_id", &client_id)
            .field("login", &login)
            .field("user_id", &user_id)
            .field("refresh_token", &"********")
            .field("expires_in", &expires_in)
            .field("profile_image_url", &profile_image_url)
            .field("scopes", &scopes)
            .finish()
    }
}

impl UserToken {
    pub fn from_twitch_token(token: twitch_oauth2::UserToken) -> UserToken {
        let scopes = Some(normalize_scope_strings(
            token.scopes().iter().map(twitch_oauth2::Scope::as_str),
        ));
        Self::from_twitch_token_with_scopes(token, scopes)
    }

    pub fn from_twitch_token_with_scopes(
        token: twitch_oauth2::UserToken,
        scopes: Option<Vec<String>>,
    ) -> UserToken {
        UserToken {
            access_token: token.access_token.secret().to_string(),
            client_id: token.client_id().to_string(),
            login: token.login.to_string(),
            user_id: token.user_id.to_string(),
            refresh_token: Some(
                token
                    .refresh_token
                    .clone()
                    .unwrap_or("".into())
                    .secret()
                    .to_string(),
            ),
            expires_in: token.expires_in().as_secs(),
            profile_image_url: String::new(),
            scopes: scopes.map(normalize_scope_strings),
        }
    }

    pub fn into_unvalidated_twitch_token(self) -> Option<twitch_oauth2::UserToken> {
        if self.access_token.is_empty()
            || self.client_id.is_empty()
            || self.user_id.is_empty()
            || self.login.is_empty()
        {
            return None;
        }
        let scopes = self.scopes.map(|scopes| {
            normalize_scope_strings(scopes)
                .into_iter()
                .map(twitch_oauth2::Scope::parse)
                .collect()
        });
        Some(twitch_oauth2::UserToken::from_existing_unchecked(
            self.access_token,
            self.refresh_token
                .filter(|token| !token.is_empty())
                .map(twitch_oauth2::RefreshToken::from),
            self.client_id,
            None,
            self.login.into(),
            self.user_id.into(),
            scopes,
            Some(Duration::from_secs(self.expires_in)),
        ))
    }
}

impl From<twitch_oauth2::UserToken> for UserToken {
    fn from(item: twitch_oauth2::UserToken) -> Self {
        Self::from_twitch_token(item)
    }
}

#[derive(Clone, Serialize, Deserialize, Type, Debug)]
pub struct Stream {
    /// ID of the game being played on the stream.
    pub game_id: String,
    /// Name of the game being played.
    pub game_name: String,
    /// Stream ID.
    pub id: String,
    /// Stream language.
    pub language: String,
    /// Indicates if the broadcaster has specified their channel contains mature content that may be inappropriate for younger audiences.
    pub is_mature: bool,
    /// UTC timestamp.
    pub started_at: String,
    pub tags: Vec<String>,
    /// Thumbnail URL of the stream. All image URLs have variable width and height. You can replace {width} and {height} with any values to get that size image
    pub thumbnail_url: String,
    /// Stream title.
    pub title: String,
    /// ID of the user who is streaming.
    pub user_id: String,
    /// Display name corresponding to user_id.
    pub user_name: String,
    /// Login of the user who is streaming.
    pub user_login: String,
    /// Number of viewers watching the stream at the time of the query.
    pub viewer_count: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ChannelCacheLoadState {
    #[default]
    Idle,
    Loading,
    Ready,
    Error,
}

#[derive(Clone, Debug, Serialize, Deserialize, Type, Default)]
#[serde(default)]
pub struct ChannelCache {
    pub providers: HashMap<String, ProviderChannelCache>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Type, Default)]
#[serde(default)]
pub struct ProviderChannelCache {
    pub channels: HashMap<String, ChannelStatus>,
    pub load_state: ChannelCacheLoadState,
    pub last_refreshed_at: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Type, Default)]
#[serde(default)]
pub struct ChannelStatus {
    pub broadcaster_id: String,
    pub login: String,
    pub display_name: String,
    pub profile_image_url: String,
    pub is_live: bool,
    pub is_partner: bool,
    pub is_followed: bool,
    pub is_joined: bool,
    pub is_watched: bool,
    pub stream: Option<Stream>,
}

impl From<twitch_api::helix::streams::Stream> for Stream {
    fn from(item: twitch_api::helix::streams::Stream) -> Self {
        Stream {
            game_id: item.game_id.to_string(),
            game_name: item.game_name,
            id: item.id.to_string(),
            language: item.language,
            is_mature: item.is_mature,
            started_at: item.started_at.to_string(),
            tags: item.tags,
            thumbnail_url: item.thumbnail_url,
            title: item.title,
            user_id: item.user_id.to_string(),
            user_name: item.user_name.to_string(),
            user_login: item.user_login.to_string(),
            viewer_count: item.viewer_count,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, Type, PartialEq, Eq)]
pub struct ChatRoomInfo {
    pub broadcaster_id: String,
    pub broadcaster_login: String,
    pub broadcaster_name: String,
}

impl From<twitch_api::helix::channels::ChannelInformation> for ChatRoomInfo {
    fn from(channel: twitch_api::helix::channels::ChannelInformation) -> Self {
        Self {
            broadcaster_id: channel.broadcaster_id.into(),
            broadcaster_login: channel.broadcaster_login.into(),
            broadcaster_name: channel.broadcaster_name.into(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, Type, PartialEq, Eq, Hash)]
pub struct BadgeRef {
    /// An ID that identifies this set of chat badges. For example, Bits or Subscriber.
    pub set_id: String,
    /// An ID that identifies this version of the badge. The ID can be any value.
    /// For example, for Bits, the ID is the Bits tier level, but for World of Warcraft, it could be Alliance or Horde.
    pub id: String,
    /// Contains metadata related to the chat badges in the badges tag.
    /// Currently, this tag contains metadata only for subscriber badges, to indicate the number of months the user has been a subscriber.
    pub info: String,
    /// The info for displaying the badge
    pub badge: Arc<Badge>,
}

#[derive(Clone, Debug, Deserialize, Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ChannelMessageType {
    /// An Unknown Message Type
    Unknown,
    /// A regular text message
    Text,
    /// A highlighted message with channel points
    ChannelPointsHighlighted,
    /// A message sent with channel points during sub-only mode
    ChannelPointsSubOnly,
    /// A first message from a user
    UserIntro,
    /// A gigantified emote
    PowerUpsGigantifiedEmote,
    /// A message sent with effects
    PowerUpsMessageEffect,
}

#[derive(Clone, Debug, Deserialize, Serialize, specta::Type, PartialEq, Eq)]
pub struct ChannelMessageTranslation {
    pub source_language: String,
    pub target_language: String,
    pub translated_text: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, specta::Type, PartialEq, Eq)]
pub struct ChannelMessageTranslationUpdate {
    pub message_id: String,
    pub translation: ChannelMessageTranslation,
}

#[derive(Clone, Debug, Deserialize, Serialize, specta::Type)]
pub struct ChannelMessage {
    pub ts: String,
    #[serde(default)]
    pub formatted_time: String,
    #[serde(skip)]
    pub(crate) timestamp_generation: u64,
    // pub payload: String,
    /// The broadcaster user ID.
    pub broadcaster_user_id: String,
    /// The broadcaster display name.
    pub broadcaster_user_name: String,
    /// The broadcaster login.
    pub broadcaster_user_login: String,
    /// The user ID of the user that sent the message.
    pub chatter_user_id: String,
    /// The user name of the user that sent the message.
    pub chatter_user_name: String,
    #[serde(default)]
    pub chatter_user_login: String,
    /// A UUID that identifies the message.
    pub message_id: String,
    pub text: String,
    /// The parsed fragments of the text field for rendering
    pub fragments: Vec<message::Fragment>,
    /// The type of message.
    pub message_type: ChannelMessageType,
    /// List of chat badges.
    pub badges: Vec<Arc<BadgeRef>>,
    /// Metadata if this message is a cheer.
    // pub cheer: Option<Cheer>,
    /// The color of the user's name in the chat room.
    /// This is a hexadecimal RGB color code in the form, `#<RGB>`.
    /// This may be empty if it is never set.
    pub color: String,
    // Metadata if this message is a reply.
    // pub reply: Option<Reply>,
    /// Translated message text when available.
    pub translation: Option<ChannelMessageTranslation>,
    /// Session event position used for message identity and history boundaries.
    pub index: u64,
    // Repository-assigned message position within this broadcaster.
    pub channel_sequence: u64,
    /// Whether this message mentions the signed-in user according to the mention matching rules at ingress.
    #[serde(default)]
    pub mentions_current_user: bool,
    /// Whether this message has been deleted or cleared by channel moderation.
    #[serde(default)]
    pub deleted: bool,
}

pub(crate) fn translation_input_from_fragments(fragments: &[message::Fragment]) -> Option<String> {
    let text = fragments
        .iter()
        .filter_map(|fragment| match fragment {
            message::Fragment::Text(fragment) => Some(fragment.text.as_str()),
            message::Fragment::Mention(fragment) => Some(fragment.text.as_str()),
            message::Fragment::Emote(_) | message::Fragment::Cheer(_) => None,
        })
        .collect::<String>();
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    #[test]
    fn deleted_message_settings_default_and_round_trip() {
        use super::{ChannelMessage, ChatSettings, DeletedMessageDisplayMode, TranslationSettings};

        let chat_defaults: ChatSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(
            chat_defaults.deleted_message_display,
            DeletedMessageDisplayMode::Muted
        );
        assert!(!chat_defaults.clear_chat_on_chat_cleared);
        assert!(chat_defaults.history_persistence_enabled);

        let translation_defaults: TranslationSettings = serde_json::from_str("{}").unwrap();
        assert!(!translation_defaults.translate_deleted_messages);

        let chat_saved: ChatSettings = serde_json::from_value(serde_json::json!({
            "deleted_message_display": "marker",
            "clear_chat_on_chat_cleared": true,
            "history_persistence_enabled": false
        }))
        .unwrap();
        let chat_round_trip: ChatSettings =
            serde_json::from_value(serde_json::to_value(chat_saved).unwrap()).unwrap();
        assert_eq!(
            chat_round_trip.deleted_message_display,
            DeletedMessageDisplayMode::Marker
        );
        assert!(chat_round_trip.clear_chat_on_chat_cleared);
        assert!(!chat_round_trip.history_persistence_enabled);

        let remove_saved: ChatSettings = serde_json::from_value(serde_json::json!({
            "deleted_message_display": "remove"
        }))
        .unwrap();
        assert_eq!(
            remove_saved.deleted_message_display,
            DeletedMessageDisplayMode::Remove
        );

        let translation_saved: TranslationSettings = serde_json::from_value(serde_json::json!({
            "translate_deleted_messages": true
        }))
        .unwrap();
        let translation_round_trip: TranslationSettings =
            serde_json::from_value(serde_json::to_value(translation_saved).unwrap()).unwrap();
        assert!(translation_round_trip.translate_deleted_messages);

        let legacy_message: ChannelMessage = serde_json::from_value(serde_json::json!({
            "ts": "2026-12-25T00:00:00Z",
            "broadcaster_user_id": "b1",
            "broadcaster_user_name": "Alpha",
            "broadcaster_user_login": "alpha",
            "chatter_user_id": "u1",
            "chatter_user_name": "User",
            "chatter_user_login": "user",
            "message_id": "m1",
            "text": "hello",
            "fragments": [],
            "message_type": "text",
            "badges": [],
            "color": "#ffffff",
            "translation": null,
            "index": 1,
            "channel_sequence": 0
        }))
        .unwrap();
        assert!(!legacy_message.deleted);
    }

    #[test]
    fn user_card_preferences_default_and_preserve_explicit_choices() {
        let defaults: super::ChatSettings = serde_json::from_str("{}").unwrap();
        assert!(defaults.user_card_close_on_unfocus);
        assert_eq!(defaults.user_card_chrome, super::UserCardChrome::Compact);
        assert_eq!(
            defaults.user_card_placement,
            super::UserCardPlacement::NearUsername
        );
        let saved: super::ChatSettings = serde_json::from_value(serde_json::json!({
            "user_card_close_on_unfocus": false, "user_card_chrome": "native", "user_card_placement": "os"
        })).unwrap();
        let round_trip: super::ChatSettings =
            serde_json::from_value(serde_json::to_value(saved).unwrap()).unwrap();
        assert!(!round_trip.user_card_close_on_unfocus);
        assert_eq!(round_trip.user_card_chrome, super::UserCardChrome::Native);
        assert_eq!(round_trip.user_card_placement, super::UserCardPlacement::Os);
    }
    #[test]
    fn username_preferences_default_and_round_trip_without_a_schema_change() {
        let defaults: super::ChatSettings = serde_json::from_str("{}").unwrap();
        assert!(defaults.show_login_for_different_display_name);
        assert!(!defaults.use_display_names_in_mentions);
        assert!(defaults.bold_mentions);
        assert!(defaults.mention_autocomplete_enabled);
        assert!(defaults.highlight_mentions);
        let settings: super::ChatSettings = serde_json::from_value(serde_json::json!({
            "show_login_for_different_display_name": false,
            "use_display_names_in_mentions": true,
            "bold_mentions": false,
            "mention_autocomplete_enabled": false,
            "highlight_mentions": false
        }))
        .unwrap();
        let saved = serde_json::to_value(settings).unwrap();
        assert_eq!(saved["show_login_for_different_display_name"], false);
        assert_eq!(saved["use_display_names_in_mentions"], true);
        assert_eq!(saved["bold_mentions"], false);
        assert_eq!(saved["mention_autocomplete_enabled"], false);
        assert_eq!(saved["highlight_mentions"], false);
    }

    #[test]
    fn background_collection_defaults_normalizes_and_round_trips() {
        use super::{BackgroundChatCollection, ChatCollectionPolicy, ChatSettings};

        let defaults: ChatSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(
            defaults.background_collection,
            BackgroundChatCollection::ALL.to_vec()
        );
        assert_eq!(defaults.collection_policy(), ChatCollectionPolicy::ALL);
        assert!(defaults.moderation_notices_enabled);

        // Legacy saved settings without background_collection default to all categories.
        let legacy: ChatSettings =
            serde_json::from_value(serde_json::json!({ "join_mode": "single" })).unwrap();
        assert_eq!(
            legacy.background_collection,
            BackgroundChatCollection::ALL.to_vec()
        );

        let normalized = serde_json::from_value::<ChatSettings>(serde_json::json!({
            "background_collection": ["offline", "live", "offline", "recent"]
        }))
        .unwrap()
        .normalized();
        assert_eq!(
            normalized.background_collection,
            vec![
                BackgroundChatCollection::Recent,
                BackgroundChatCollection::Live,
                BackgroundChatCollection::Offline,
            ]
        );

        let combinations: &[&[BackgroundChatCollection]] = &[
            &[],
            &[BackgroundChatCollection::Recent],
            &[BackgroundChatCollection::Live],
            &[BackgroundChatCollection::Offline],
            &[
                BackgroundChatCollection::Recent,
                BackgroundChatCollection::Live,
            ],
            &[
                BackgroundChatCollection::Recent,
                BackgroundChatCollection::Offline,
            ],
            &[
                BackgroundChatCollection::Live,
                BackgroundChatCollection::Offline,
            ],
            &[
                BackgroundChatCollection::Recent,
                BackgroundChatCollection::Live,
                BackgroundChatCollection::Offline,
            ],
        ];
        for expected in combinations {
            let settings = ChatSettings {
                background_collection: expected.to_vec(),
                ..Default::default()
            };
            let saved = serde_json::to_value(&settings).unwrap();
            let restored = serde_json::from_value::<ChatSettings>(saved)
                .unwrap()
                .normalized();
            assert_eq!(restored.background_collection, *expected);
        }

        let disabled: ChatSettings =
            serde_json::from_str(r#"{"moderation_notices_enabled":false}"#).unwrap();
        assert!(!disabled.moderation_notices_enabled);
    }
    use super::*;

    #[test]
    fn translation_input_uses_text_fragments_only() {
        let input = translation_input_from_fragments(&[
            message::Fragment::Text(message::TextFragment {
                index: 0,
                text: "ты видел ".to_owned(),
            }),
            message::Fragment::Emote(message::EmoteFragment {
                index: 1,
                emote: Arc::new(crate::emote::Emote {
                    name: "LUL".to_owned(),
                    ..Default::default()
                }),
            }),
            message::Fragment::Text(message::TextFragment {
                index: 2,
                text: " как он нюхал".to_owned(),
            }),
        ]);

        assert_eq!(input.as_deref(), Some("ты видел как он нюхал"));
    }

    #[test]
    fn translation_input_skips_emote_only_fragments() {
        let input =
            translation_input_from_fragments(&[message::Fragment::Emote(message::EmoteFragment {
                index: 0,
                emote: Arc::new(crate::emote::Emote {
                    name: "LUL".to_owned(),
                    ..Default::default()
                }),
            })]);

        assert_eq!(input, None);
    }

    #[test]
    fn default_app_settings_preserve_current_behavior() {
        let settings = AppSettings::default().normalized();

        assert_eq!(settings.schema_version, APP_SETTINGS_SCHEMA_VERSION);
        assert!(matches!(settings.appearance.theme, AppearanceTheme::Dark));
        assert_eq!(settings.chat.message_limit, 500);
        assert_eq!(settings.chat.autoscroll_threshold_px, 32);
        assert_eq!(settings.chat.inline_badge_px, 20);
        assert!(settings.chat.show_system_message_background);
        assert_eq!(
            settings.translation.layout,
            ChatTranslationLayout::Connector
        );
        assert!(settings.translation.translate_history);
        assert_eq!(
            settings.translation.detection_policy,
            ChatDetectionPolicy::BestGuess
        );
        assert_eq!(settings.emotes.autocomplete_min_chars, 2);
        assert!(settings.emotes.tab_completion_enabled);
        assert_eq!(
            settings.emotes.tab_completion_mode,
            EmoteTabCompletionMode::Picker
        );
        assert_eq!(
            settings.emotes.tab_completion_no_match_behavior,
            EmoteTabNoMatchBehavior::MoveFocus
        );
        assert_eq!(settings.emotes.autocomplete_result_limit, 25);
        assert_eq!(settings.emotes.picker_result_limit, 50);
        assert_eq!(
            settings.emotes.enabled_provider_ids_ordered(),
            vec![
                EmoteProviderId::Twitch,
                EmoteProviderId::Bttv,
                EmoteProviderId::Ffz,
                EmoteProviderId::Seventv
            ]
        );
        assert!(settings.channel_cache.recurring_poll_enabled);
        assert_eq!(settings.channel_cache.poll_interval_secs, 60);
        assert!(settings.channel_cache.error_log_throttle_enabled);
        assert_eq!(settings.channel_cache.error_log_throttle_secs, 300);
        assert_eq!(settings.channel_cache.user_lookup_chunk_size, 100);
        assert_eq!(settings.auth.login_activation_delay_ms, 2200);
        assert_eq!(settings.auth.refresh_supervisor_tick_secs, 15);
        assert_eq!(settings.auth.validation_interval_secs, 300);
        assert_eq!(settings.auth.refresh_if_remaining_lt_secs, 600);
        assert_eq!(settings.eventsub.socket_idle_timeout_secs, 30);
        assert_eq!(settings.eventsub.retry_base_secs, 5);
        assert_eq!(settings.eventsub.retry_max_secs, 60);
        assert!(settings.eventsub.debug_cost_watcher_enabled);
        assert_eq!(settings.eventsub.debug_cost_watcher_interval_secs, 30);
        assert!(settings.eventsub.repeated_log_throttle_enabled);
        assert_eq!(settings.eventsub.unparseable_warning_throttle_secs, 60);
        assert_eq!(settings.eventsub.subscription_error_throttle_secs, 300);
        assert_eq!(settings.providers.http_connect_timeout_secs, 15);
        assert_eq!(settings.providers.http_request_timeout_secs, 30);
        assert!(settings.providers.metadata_retention_enabled);
        assert_eq!(
            settings.providers.metadata_retention_secs,
            30 * 24 * 60 * 60
        );
    }

    #[test]
    fn chat_translation_layout_connector_uses_snake_case_serde_value() {
        let serialized = serde_json::to_string(&ChatTranslationLayout::Connector).unwrap();
        assert_eq!(serialized, "\"connector\"");

        let deserialized: ChatTranslationLayout = serde_json::from_str(&serialized).unwrap();
        assert_eq!(deserialized, ChatTranslationLayout::Connector);
    }

    #[test]
    fn emote_provider_normalization_dedupes_and_appends_missing_defaults() {
        let settings = EmoteSettings {
            providers: vec![
                EmoteProviderPreference {
                    id: EmoteProviderId::Bttv,
                    enabled: false,
                },
                EmoteProviderPreference {
                    id: EmoteProviderId::Twitch,
                    enabled: true,
                },
                EmoteProviderPreference {
                    id: EmoteProviderId::Bttv,
                    enabled: true,
                },
            ],
            ..Default::default()
        }
        .normalized();

        assert_eq!(
            settings.providers,
            vec![
                EmoteProviderPreference {
                    id: EmoteProviderId::Bttv,
                    enabled: false,
                },
                EmoteProviderPreference {
                    id: EmoteProviderId::Twitch,
                    enabled: true,
                },
                EmoteProviderPreference {
                    id: EmoteProviderId::Ffz,
                    enabled: true,
                },
                EmoteProviderPreference {
                    id: EmoteProviderId::Seventv,
                    enabled: true,
                },
            ]
        );
        assert_eq!(
            settings.enabled_provider_ids_ordered(),
            vec![
                EmoteProviderId::Twitch,
                EmoteProviderId::Ffz,
                EmoteProviderId::Seventv
            ]
        );
    }

    #[test]
    fn all_disabled_providers_stay_disabled() {
        let settings = EmoteSettings {
            providers: EmoteProviderId::default_preferences()
                .into_iter()
                .map(|mut preference| {
                    preference.enabled = false;
                    preference
                })
                .collect(),
            ..Default::default()
        }
        .normalized();

        assert!(settings.enabled_provider_ids_ordered().is_empty());
        assert!(!settings.provider_enabled(EmoteProviderId::Twitch));
    }

    #[test]
    fn app_settings_deserialize_missing_fields_from_defaults() {
        let settings: AppSettings = serde_json::from_str("{}").unwrap();
        let settings = settings.normalized();

        assert_eq!(settings.chat.message_limit, 500);
        assert!(!settings.translation.enabled);
        assert_eq!(settings.translation.target_language, "eng");
        assert!(settings.chat.pause_message_gc_while_paused);
        assert!(settings.chat.batch_live_messages);
        assert_eq!(settings.chat.message_batch_interval_ms, 200);
        assert_eq!(settings.chat.message_gc_interval_ms, 250);
        assert!(settings.chat.show_timestamps);
        assert_eq!(settings.chat.inline_badge_px, 20);
        assert!(settings.chat.show_system_message_background);
        assert_eq!(
            settings.translation.layout,
            ChatTranslationLayout::Connector
        );
        assert_eq!(settings.emotes.providers.len(), 4);
        assert_eq!(settings.channel_cache.poll_interval_secs, 60);
        assert_eq!(settings.auth.refresh_if_remaining_lt_secs, 600);
        assert_eq!(settings.eventsub.retry_max_secs, 60);
        assert_eq!(
            settings.providers.metadata_retention_secs,
            30 * 24 * 60 * 60
        );
    }

    #[test]
    fn system_message_background_round_trips_explicit_preferences() {
        for enabled in [false, true] {
            let settings: AppSettings = serde_json::from_value(serde_json::json!({
                "chat": { "show_system_message_background": enabled }
            }))
            .unwrap();
            let saved = serde_json::to_value(settings.normalized()).unwrap();
            let restored: AppSettings = serde_json::from_value(saved).unwrap();
            assert_eq!(restored.chat.show_system_message_background, enabled);
        }
    }

    #[test]
    fn chat_send_retry_defaults_on_and_round_trips_opt_out() {
        let legacy: AppSettings = serde_json::from_str(r#"{"chat":{}}"#).unwrap();
        assert!(legacy.normalized().chat.retry_rejected_sends);

        let opted_out: AppSettings =
            serde_json::from_str(r#"{"chat":{"retry_rejected_sends":false}}"#).unwrap();
        let saved = serde_json::to_value(opted_out.normalized()).unwrap();
        assert_eq!(saved["chat"]["retry_rejected_sends"], false);
    }

    #[test]
    fn chat_trim_trailing_whitespace_defaults_on_and_round_trips_opt_out() {
        let legacy: AppSettings = serde_json::from_str(r#"{"chat":{}}"#).unwrap();
        assert!(legacy.normalized().chat.trim_trailing_whitespace);

        let opted_out: AppSettings =
            serde_json::from_str(r#"{"chat":{"trim_trailing_whitespace":false}}"#).unwrap();
        let saved = serde_json::to_value(opted_out.normalized()).unwrap();
        assert_eq!(saved["chat"]["trim_trailing_whitespace"], false);
    }

    #[test]
    fn app_settings_discard_legacy_sidebar_layout_and_preserve_other_preferences() {
        for open in [true, false] {
            let settings: AppSettings = serde_json::from_value(serde_json::json!({
                "schema_version": 1,
                "layout": { "sidebar_open": open },
                "appearance": { "theme": "light" },
                "chat": { "message_limit": 900 }
            }))
            .unwrap();
            let saved = serde_json::to_value(settings.normalized()).unwrap();
            assert!(saved.get("layout").is_none());
            assert_eq!(saved["schema_version"], 1);
            assert_eq!(saved["appearance"]["theme"], "light");
            assert_eq!(saved["chat"]["message_limit"], 900);
        }
    }

    #[test]
    fn translation_settings_reset_legacy_layout_and_round_trip_new_preferences() {
        let legacy: AppSettings = serde_json::from_str(
            r#"{"schema_version":1,"chat":{"translation_layout":"timestamp_end","message_limit":900},"emotes":{"inline_badge_px":32}}"#,
        )
        .unwrap();
        assert_eq!(legacy.translation.layout, ChatTranslationLayout::Connector);
        assert_eq!(legacy.chat.message_limit, 900);
        assert_eq!(legacy.chat.inline_badge_px, 20);
        let serialized = serde_json::to_value(&legacy).unwrap();
        assert!(serialized["chat"].get("translation_layout").is_none());
        assert!(serialized["emotes"].get("inline_badge_px").is_none());

        let configured: AppSettings = serde_json::from_str(
            r#"{"translation":{"enabled":true,"target_language":"rus","layout":"message_text"}}"#,
        )
        .unwrap();
        let round_trip: AppSettings =
            serde_json::from_value(serde_json::to_value(configured).unwrap()).unwrap();
        assert!(round_trip.translation.enabled);
        assert_eq!(round_trip.translation.target_language, "rus");
        assert_eq!(
            round_trip.translation.layout,
            ChatTranslationLayout::MessageText
        );
        let invalid = TranslationSettings {
            target_language: "deu".into(),
            ..Default::default()
        }
        .normalized();
        assert_eq!(invalid.target_language, "eng");
    }

    #[test]
    fn chat_history_policy_normalizes_intervals_without_changing_toggles() {
        let settings = ChatSettings {
            pause_message_gc_while_paused: false,
            batch_live_messages: false,
            message_batch_interval_ms: 0,
            message_gc_interval_ms: 0,
            inline_badge_px: 0,
            ..Default::default()
        }
        .normalized();

        assert!(!settings.pause_message_gc_while_paused);
        assert!(!settings.batch_live_messages);
        assert_eq!(settings.message_batch_interval_ms, 200);
        assert_eq!(settings.message_gc_interval_ms, 250);
        assert_eq!(settings.inline_badge_px, 20);
    }

    #[test]
    fn app_settings_zero_numbers_fallback_without_changing_boolean_toggles() {
        let settings = AppSettings {
            channel_cache: ChannelCacheSettings {
                recurring_poll_enabled: false,
                poll_interval_secs: 0,
                error_log_throttle_enabled: false,
                error_log_throttle_secs: 0,
                user_lookup_chunk_size: 0,
            },
            auth: AuthSettings {
                login_activation_delay_ms: 0,
                refresh_supervisor_tick_secs: 0,
                validation_interval_secs: 0,
                refresh_if_remaining_lt_secs: 0,
            },
            eventsub: EventSubSettings {
                socket_idle_timeout_secs: 0,
                retry_base_secs: 0,
                retry_max_secs: 0,
                debug_cost_watcher_enabled: false,
                debug_cost_watcher_interval_secs: 0,
                repeated_log_throttle_enabled: false,
                unparseable_warning_throttle_secs: 0,
                subscription_error_throttle_secs: 0,
            },
            providers: ProviderSettings {
                http_connect_timeout_secs: 0,
                http_request_timeout_secs: 0,
                metadata_retention_enabled: false,
                metadata_retention_secs: 0,
                stale_metadata_fallback: true,
            },
            ..Default::default()
        }
        .normalized();

        assert!(!settings.channel_cache.recurring_poll_enabled);
        assert_eq!(settings.channel_cache.poll_interval_secs, 60);
        assert!(!settings.channel_cache.error_log_throttle_enabled);
        assert_eq!(settings.channel_cache.error_log_throttle_secs, 300);
        assert_eq!(settings.channel_cache.user_lookup_chunk_size, 100);
        assert_eq!(settings.auth.login_activation_delay_ms, 2200);
        assert_eq!(settings.auth.refresh_supervisor_tick_secs, 15);
        assert_eq!(settings.auth.validation_interval_secs, 300);
        assert_eq!(settings.auth.refresh_if_remaining_lt_secs, 600);
        assert_eq!(settings.eventsub.socket_idle_timeout_secs, 30);
        assert_eq!(settings.eventsub.retry_base_secs, 5);
        assert_eq!(settings.eventsub.retry_max_secs, 60);
        assert!(!settings.eventsub.debug_cost_watcher_enabled);
        assert_eq!(settings.eventsub.debug_cost_watcher_interval_secs, 30);
        assert!(!settings.eventsub.repeated_log_throttle_enabled);
        assert_eq!(settings.eventsub.unparseable_warning_throttle_secs, 60);
        assert_eq!(settings.eventsub.subscription_error_throttle_secs, 300);
        assert_eq!(settings.providers.http_connect_timeout_secs, 15);
        assert_eq!(settings.providers.http_request_timeout_secs, 30);
        assert!(!settings.providers.metadata_retention_enabled);
        assert_eq!(
            settings.providers.metadata_retention_secs,
            30 * 24 * 60 * 60
        );
    }

    #[test]
    fn auth_settings_upgrades_legacy_login_activation_delay_and_preserves_custom_values() {
        for legacy_delay in [500, 1400] {
            let legacy = AuthSettings {
                login_activation_delay_ms: legacy_delay,
                ..Default::default()
            }
            .normalized();
            assert_eq!(legacy.login_activation_delay_ms, 2200);
        }

        let custom = AuthSettings {
            login_activation_delay_ms: 2500,
            ..Default::default()
        }
        .normalized();
        assert_eq!(custom.login_activation_delay_ms, 2500);
    }
}

#[cfg(test)]
mod slow_network_settings_tests {
    use super::*;
    #[test]
    fn saved_credentials_restore_locally_without_inventing_granted_scopes() {
        let saved = UserToken {
            access_token: "saved-access".into(),
            refresh_token: Some("saved-refresh".into()),
            client_id: "client".into(),
            login: "viewer".into(),
            user_id: "1234".into(),
            expires_in: 3600,
            profile_image_url: "saved-avatar".into(),
            scopes: None,
        };
        let restored = saved.clone().into_unvalidated_twitch_token().unwrap();
        assert_eq!(restored.access_token.secret(), "saved-access");
        assert_eq!(
            restored.refresh_token.as_ref().unwrap().secret(),
            "saved-refresh"
        );
        assert_eq!(restored.user_id.as_str(), "1234");
        assert_eq!(restored.login.as_str(), "viewer");
        assert!(restored.scopes().is_empty());
        assert!(UserToken {
            access_token: String::new(),
            ..saved.clone()
        }
        .into_unvalidated_twitch_token()
        .is_none());

        let with_scopes = UserToken {
            scopes: Some(vec![
                "user:read:chat".into(),
                "moderator:manage:banned_users".into(),
                "user:read:chat".into(),
            ]),
            ..saved
        };
        let restored_with_scopes = with_scopes.into_unvalidated_twitch_token().unwrap();
        let restored_names: Vec<&str> = restored_with_scopes
            .scopes()
            .iter()
            .map(twitch_oauth2::Scope::as_str)
            .collect();
        assert_eq!(
            restored_names,
            vec!["moderator:manage:banned_users", "user:read:chat"]
        );
    }
    #[test]
    fn old_timeout_choices_survive_new_defaults() {
        let settings: AppSettings = serde_json::from_value(serde_json::json!({"providers":{"http_connect_timeout_secs":5,"http_request_timeout_secs":15}})).unwrap();
        let settings = settings.normalized();
        assert_eq!(settings.providers.http_connect_timeout_secs, 5);
        assert_eq!(settings.providers.http_request_timeout_secs, 15);
        assert_eq!(settings.network.metadata_concurrency, 4);
        assert!(settings.providers.stale_metadata_fallback);
        let restored: AppSettings =
            serde_json::from_str(&serde_json::to_string(&settings).unwrap()).unwrap();
        assert_eq!(restored.providers.http_request_timeout_secs, 15);
    }
    #[test]
    fn optional_request_backoff_caps_without_overflowing() {
        let settings = NetworkSettings::default();
        assert_eq!(
            [1, 2, 3, 4, 5, 6, 1000].map(|attempt| settings.retry_delay(attempt).as_secs()),
            [15, 30, 60, 120, 240, 300, 300]
        );
    }

    #[test]
    fn emote_tab_completion_settings_default_and_round_trip() {
        let legacy = serde_json::from_value::<EmoteSettings>(serde_json::json!({
            "autocomplete_enabled": false,
            "autocomplete_min_chars": 3
        }))
        .unwrap()
        .normalized();
        assert!(!legacy.autocomplete_enabled);
        assert_eq!(legacy.autocomplete_min_chars, 3);
        assert!(legacy.tab_completion_enabled);
        assert_eq!(legacy.tab_completion_mode, EmoteTabCompletionMode::Picker);
        assert_eq!(
            legacy.tab_completion_no_match_behavior,
            EmoteTabNoMatchBehavior::MoveFocus
        );

        let configured = serde_json::from_value::<EmoteSettings>(serde_json::json!({
            "tab_completion_enabled": false,
            "tab_completion_mode": "inline",
            "tab_completion_no_match_behavior": "stay_in_input"
        }))
        .unwrap()
        .normalized();
        assert!(!configured.tab_completion_enabled);
        assert_eq!(
            configured.tab_completion_mode,
            EmoteTabCompletionMode::Inline
        );
        assert_eq!(
            configured.tab_completion_no_match_behavior,
            EmoteTabNoMatchBehavior::StayInInput
        );
        let serialized = serde_json::to_value(&configured).unwrap();
        assert_eq!(serialized["tab_completion_enabled"], false);
        assert_eq!(serialized["tab_completion_mode"], "inline");
        assert_eq!(
            serialized["tab_completion_no_match_behavior"],
            "stay_in_input"
        );
    }

    #[test]
    fn emote_usage_sorting_settings_default_and_round_trip() {
        let legacy = serde_json::from_value::<EmoteSettings>(serde_json::json!({
            "autocomplete_enabled": true
        }))
        .unwrap()
        .normalized();
        assert_eq!(legacy.search_sort_order, EmoteSearchSortOrder::MostUsed);
        assert!(legacy.track_usage);

        let configured = serde_json::from_value::<EmoteSettings>(serde_json::json!({
            "search_sort_order": "default",
            "track_usage": false
        }))
        .unwrap()
        .normalized();
        assert_eq!(configured.search_sort_order, EmoteSearchSortOrder::Default);
        assert!(!configured.track_usage);

        let serialized = serde_json::to_value(&configured).unwrap();
        assert_eq!(serialized["search_sort_order"], "default");
        assert_eq!(serialized["track_usage"], false);
    }

    #[test]
    fn notification_settings_default_normalize_and_migrate_legacy_chat_fields() {
        let defaults = NotificationSettings::default();
        assert!(!defaults.desktop_enabled);
        assert!(defaults.sound_enabled);
        assert!(defaults.mentions_enabled);
        assert_eq!(
            defaults.mention_alert_mode,
            MentionAlertMode::EveryJoinedChat
        );
        assert_eq!(
            defaults.visible_mention_alert_mode,
            VisibleMentionAlertMode::Off
        );
        assert!(!defaults.mention_match_case);
        assert!(defaults.mention_match_whole_username);
        assert!(defaults.mention_match_bare_username);
        assert!(defaults.go_live_enabled);
        assert!(defaults.go_live_channels.is_empty());

        let normalized = NotificationSettings {
            go_live_channels: vec![
                GoLiveChannel {
                    provider: " TWITCH ".into(),
                    login: " #Maya ".into(),
                },
                GoLiveChannel {
                    provider: "".into(),
                    login: "@maya".into(),
                },
                GoLiveChannel {
                    provider: "twitch".into(),
                    login: "   ".into(),
                },
                GoLiveChannel {
                    provider: "twitch".into(),
                    login: "Luna".into(),
                },
            ],
            ..Default::default()
        }
        .normalized();
        assert_eq!(
            normalized.go_live_channels,
            vec![
                GoLiveChannel {
                    provider: "twitch".into(),
                    login: "maya".into(),
                },
                GoLiveChannel {
                    provider: "twitch".into(),
                    login: "luna".into(),
                },
            ]
        );
        assert!(normalized.watches_channel("twitch", "MAYA"));
        assert!(!normalized.watches_channel("twitch", "other"));

        let (migrated, changed) = migrate_app_settings(serde_json::json!({
            "chat": {
                "desktop_mention_notifications": true,
                "desktop_mention_notification_sound": false,
                "mention_alert_mode": "only_when_unfocused",
                "mention_match_case": true,
                "mention_match_whole_username": false,
                "mention_match_bare_username": false
            }
        }));
        assert!(changed);
        assert!(migrated.notifications.desktop_enabled);
        assert!(!migrated.notifications.sound_enabled);
        assert!(migrated.notifications.mentions_enabled);
        assert_eq!(
            migrated.notifications.mention_alert_mode,
            MentionAlertMode::OnlyWhenUnfocused
        );
        assert!(migrated.notifications.mention_match_case);
        assert!(!migrated.notifications.mention_match_whole_username);
        assert!(!migrated.notifications.mention_match_bare_username);
        assert!(migrated.notifications.go_live_enabled);

        let (already_new, changed) = migrate_app_settings(serde_json::json!({
            "chat": { "desktop_mention_notifications": true },
            "notifications": {
                "desktop_enabled": false,
                "go_live_enabled": true,
                "go_live_channels": [{ "provider": "twitch", "login": "Maya" }]
            }
        }));
        assert!(!changed);
        assert!(!already_new.notifications.desktop_enabled);
        assert!(already_new.notifications.go_live_enabled);
        assert_eq!(
            already_new.notifications.visible_mention_alert_mode,
            VisibleMentionAlertMode::Off
        );
        assert_eq!(
            already_new.notifications.watched_logins_for("twitch"),
            vec!["maya"]
        );

        let (legacy_visible, changed) = migrate_app_settings(serde_json::json!({
            "notifications": {
                "alert_for_visible_mentions": true
            }
        }));
        assert!(!changed);
        assert_eq!(
            legacy_visible.notifications.visible_mention_alert_mode,
            VisibleMentionAlertMode::Off
        );

        for (raw, expected) in [
            ("off", VisibleMentionAlertMode::Off),
            ("sound_only", VisibleMentionAlertMode::SoundOnly),
            ("desktop_alert", VisibleMentionAlertMode::DesktopAlert),
        ] {
            let (visible_alerts, changed) = migrate_app_settings(serde_json::json!({
                "notifications": {
                    "visible_mention_alert_mode": raw
                }
            }));
            assert!(!changed);
            assert_eq!(
                visible_alerts.notifications.visible_mention_alert_mode,
                expected
            );
            let serialized = serde_json::to_value(&visible_alerts.notifications).unwrap();
            assert_eq!(serialized["visible_mention_alert_mode"], raw);
        }
    }

    #[test]
    fn appearance_reduce_motion_defaults_and_roundtrips() {
        let legacy = serde_json::from_value::<AppearanceSettings>(serde_json::json!({
            "theme": "light"
        }))
        .unwrap();
        assert_eq!(legacy.reduce_motion, ReduceMotionPreference::System);

        for (raw, expected) in [
            ("system", ReduceMotionPreference::System),
            ("on", ReduceMotionPreference::On),
            ("off", ReduceMotionPreference::Off),
        ] {
            let parsed = serde_json::from_value::<AppearanceSettings>(serde_json::json!({
                "theme": "dark",
                "reduce_motion": raw
            }))
            .unwrap();
            assert_eq!(parsed.reduce_motion, expected);
            let serialized = serde_json::to_value(&parsed).unwrap();
            assert_eq!(serialized["reduce_motion"], raw);
        }
    }
}
