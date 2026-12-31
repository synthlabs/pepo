import type {
	AppearanceTheme,
	AppSettings,
	BackgroundChatCollection,
	DeletedMessageDisplayMode,
	EmoteProviderId,
	GoLiveChannel,
	ReduceMotionPreference
} from '#lib/bindings.ts';

export const BACKGROUND_CHAT_COLLECTION_ORDER: readonly BackgroundChatCollection[] = [
	'recent',
	'live',
	'offline'
];

const DEFAULT_LOGIN_ACTIVATION_DELAY_MS = 2200;
const LEGACY_LOGIN_ACTIVATION_DELAY_MS = new Set([500, 1400]);
export const MAX_INITIAL_HISTORY_ROWS = 200;

export const DEFAULT_APP_SETTINGS: AppSettings = {
	schema_version: 1,
	appearance: {
		theme: 'dark',
		reduce_motion: 'system'
	},
	diagnostics: {
		capture_window_errors: true
	},
	chat: {
		background_collection: ['recent', 'live', 'offline'],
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
		timestamp_locale: 'en',
		timestamp_style: 'short',
		show_badges: true,
		inline_badge_px: 20,
		show_emotes: true,
		alternate_backgrounds: true,
		center_system_messages: false,
		show_system_message_background: true,
		moderation_notices_enabled: true,
		deleted_message_display: 'muted',
		clear_chat_on_chat_cleared: false,
		retry_rejected_sends: true,
		trim_trailing_whitespace: true,
		show_login_for_different_display_name: true,
		use_display_names_in_mentions: false,
		bold_mentions: true,
		mention_autocomplete_enabled: true,
		highlight_mentions: true,
		user_card_close_on_unfocus: true,
		user_card_chrome: 'compact',
		user_card_placement: 'near_username'
	},
	notifications: {
		desktop_enabled: false,
		sound_enabled: true,
		mentions_enabled: true,
		mention_alert_mode: 'every_joined_chat',
		visible_mention_alert_mode: 'off',
		mention_match_case: false,
		mention_match_whole_username: true,
		mention_match_bare_username: true,
		go_live_enabled: true,
		go_live_channels: []
	},
	translation: {
		enabled: false,
		target_language: 'eng',
		layout: 'connector',
		translate_history: true,
		translate_deleted_messages: false,
		detection_policy: 'best_guess',
		queue_policy: 'newest_first',
		queue_capacity: 256,
		max_in_flight: 16
	},
	emotes: {
		providers: [
			{ id: 'twitch', enabled: true },
			{ id: 'bttv', enabled: true },
			{ id: 'ffz', enabled: true },
			{ id: 'seventv', enabled: true }
		],
		autocomplete_enabled: true,
		tab_completion_enabled: true,
		tab_completion_mode: 'picker',
		tab_completion_no_match_behavior: 'move_focus',
		search_sort_order: 'most_used',
		track_usage: true,
		autocomplete_min_chars: 2,
		search_debounce_ms: 75,
		autocomplete_result_limit: 25,
		picker_result_limit: 50,
		picker_columns: 8,
		picker_max_height_px: 192,
		inline_emote_px: 28
	},
	channel_cache: {
		recurring_poll_enabled: true,
		poll_interval_secs: 60,
		error_log_throttle_enabled: true,
		error_log_throttle_secs: 300,
		user_lookup_chunk_size: 100
	},
	auth: {
		login_activation_delay_ms: DEFAULT_LOGIN_ACTIVATION_DELAY_MS,
		refresh_supervisor_tick_secs: 15,
		validation_interval_secs: 300,
		refresh_if_remaining_lt_secs: 600
	},
	eventsub: {
		socket_idle_timeout_secs: 30,
		retry_base_secs: 5,
		retry_max_secs: 60,
		debug_cost_watcher_enabled: true,
		debug_cost_watcher_interval_secs: 30,
		repeated_log_throttle_enabled: true,
		unparseable_warning_throttle_secs: 60,
		subscription_error_throttle_secs: 300
	},
	network: {
		connect_timeout_secs: 15,
		request_timeout_secs: 30,
		metadata_concurrency: 4,
		retry_base_secs: 15,
		retry_max_secs: 300
	},
	providers: {
		http_connect_timeout_secs: 15,
		http_request_timeout_secs: 30,
		metadata_retention_enabled: true,
		metadata_retention_secs: 30 * 24 * 60 * 60,
		stale_metadata_fallback: true
	}
};

const PROVIDER_ORDER: EmoteProviderId[] = ['twitch', 'bttv', 'ffz', 'seventv'];

export function normalizeAppSettings(settings: AppSettings): AppSettings {
	const source: AppSettings & { layout?: unknown } = { ...(settings ?? DEFAULT_APP_SETTINGS) };
	delete source.layout;
	const appearance = source.appearance ?? DEFAULT_APP_SETTINGS.appearance;
	const diagnostics = source.diagnostics ?? DEFAULT_APP_SETTINGS.diagnostics;
	const rawChat = (source.chat ?? DEFAULT_APP_SETTINGS.chat) as AppSettings['chat'] & {
		join_mode?: unknown;
		desktop_mention_notifications?: unknown;
		desktop_mention_notification_sound?: unknown;
		mention_alert_mode?: unknown;
		mention_match_case?: unknown;
		mention_match_whole_username?: unknown;
		mention_match_bare_username?: unknown;
	};
	const chat = { ...rawChat };
	delete chat.join_mode;
	delete chat.desktop_mention_notifications;
	delete chat.desktop_mention_notification_sound;
	delete chat.mention_alert_mode;
	delete chat.mention_match_case;
	delete chat.mention_match_whole_username;
	delete chat.mention_match_bare_username;
	const hasNotifications = source.notifications != null;
	const notifications = source.notifications ?? {
		...DEFAULT_APP_SETTINGS.notifications,
		desktop_enabled: rawChat.desktop_mention_notifications === true,
		sound_enabled: rawChat.desktop_mention_notification_sound !== false,
		mention_alert_mode:
			rawChat.mention_alert_mode === 'open_chats_only' ||
			rawChat.mention_alert_mode === 'only_when_unfocused'
				? rawChat.mention_alert_mode
				: DEFAULT_APP_SETTINGS.notifications.mention_alert_mode,
		mention_match_case: rawChat.mention_match_case === true,
		mention_match_whole_username: rawChat.mention_match_whole_username !== false,
		mention_match_bare_username: rawChat.mention_match_bare_username !== false
	};
	const translation = source.translation ?? DEFAULT_APP_SETTINGS.translation;
	const rawEmotes = (source.emotes ?? DEFAULT_APP_SETTINGS.emotes) as AppSettings['emotes'] & {
		inline_badge_px?: unknown;
	};
	const emotes = { ...rawEmotes };
	delete emotes.inline_badge_px;
	const channelCache = source.channel_cache ?? DEFAULT_APP_SETTINGS.channel_cache;
	const auth = source.auth ?? DEFAULT_APP_SETTINGS.auth;
	const eventsub = source.eventsub ?? DEFAULT_APP_SETTINGS.eventsub;
	const network = source.network ?? DEFAULT_APP_SETTINGS.network;
	const providersSettings = source.providers ?? DEFAULT_APP_SETTINGS.providers;
	const providers: AppSettings['emotes']['providers'] = [];
	const seen = new Set<EmoteProviderId>();

	for (const provider of emotes.providers ?? []) {
		if (!seen.has(provider.id)) {
			providers.push(provider);
			seen.add(provider.id);
		}
	}

	for (const id of PROVIDER_ORDER) {
		if (!seen.has(id)) {
			providers.push({ id, enabled: true });
		}
	}

	return {
		...DEFAULT_APP_SETTINGS,
		...source,
		appearance: {
			...DEFAULT_APP_SETTINGS.appearance,
			...appearance,
			reduce_motion: normalizeReduceMotion(appearance.reduce_motion)
		},
		diagnostics: {
			capture_window_errors:
				typeof diagnostics.capture_window_errors === 'boolean'
					? diagnostics.capture_window_errors
					: DEFAULT_APP_SETTINGS.diagnostics.capture_window_errors
		},
		chat: {
			...DEFAULT_APP_SETTINGS.chat,
			...chat,
			message_limit: positive(chat.message_limit, DEFAULT_APP_SETTINGS.chat.message_limit),
			initial_history_rows:
				Number.isInteger(chat.initial_history_rows) &&
				chat.initial_history_rows >= 1 &&
				chat.initial_history_rows <= MAX_INITIAL_HISTORY_ROWS
					? chat.initial_history_rows
					: DEFAULT_APP_SETTINGS.chat.initial_history_rows,
			background_collection: normalizeBackgroundCollection(chat.background_collection),
			history_persistence_enabled:
				typeof chat.history_persistence_enabled === 'boolean'
					? chat.history_persistence_enabled
					: DEFAULT_APP_SETTINGS.chat.history_persistence_enabled,
			retry_rejected_sends: chat.retry_rejected_sends !== false,
			trim_trailing_whitespace: chat.trim_trailing_whitespace !== false,
			moderation_notices_enabled:
				typeof chat.moderation_notices_enabled === 'boolean'
					? chat.moderation_notices_enabled
					: true,
			deleted_message_display: normalizeDeletedMessageDisplay(chat.deleted_message_display),
			clear_chat_on_chat_cleared:
				typeof chat.clear_chat_on_chat_cleared === 'boolean'
					? chat.clear_chat_on_chat_cleared
					: false,
			show_login_for_different_display_name:
				typeof chat.show_login_for_different_display_name === 'boolean'
					? chat.show_login_for_different_display_name
					: true,
			use_display_names_in_mentions:
				typeof chat.use_display_names_in_mentions === 'boolean'
					? chat.use_display_names_in_mentions
					: false,
			bold_mentions: typeof chat.bold_mentions === 'boolean' ? chat.bold_mentions : true,
			mention_autocomplete_enabled:
				typeof chat.mention_autocomplete_enabled === 'boolean'
					? chat.mention_autocomplete_enabled
					: true,
			highlight_mentions: chat.highlight_mentions !== false,
			user_card_close_on_unfocus:
				typeof chat.user_card_close_on_unfocus === 'boolean'
					? chat.user_card_close_on_unfocus
					: true,
			user_card_chrome: chat.user_card_chrome === 'native' ? 'native' : 'compact',
			user_card_placement:
				chat.user_card_placement === 'centered' || chat.user_card_placement === 'os'
					? chat.user_card_placement
					: 'near_username',
			show_history_divider: chat.show_history_divider ?? true,
			center_system_messages:
				typeof chat.center_system_messages === 'boolean' ? chat.center_system_messages : false,
			show_system_message_background:
				typeof chat.show_system_message_background === 'boolean'
					? chat.show_system_message_background
					: DEFAULT_APP_SETTINGS.chat.show_system_message_background,
			inline_badge_px: positive(chat.inline_badge_px, DEFAULT_APP_SETTINGS.chat.inline_badge_px),

			pause_message_gc_while_paused:
				chat.pause_message_gc_while_paused ??
				DEFAULT_APP_SETTINGS.chat.pause_message_gc_while_paused,
			batch_live_messages:
				chat.batch_live_messages ?? DEFAULT_APP_SETTINGS.chat.batch_live_messages,
			message_batch_interval_ms: positive(
				chat.message_batch_interval_ms,
				DEFAULT_APP_SETTINGS.chat.message_batch_interval_ms
			),
			message_gc_interval_ms: positive(
				chat.message_gc_interval_ms,
				DEFAULT_APP_SETTINGS.chat.message_gc_interval_ms
			),
			autoscroll_threshold_px: positive(
				chat.autoscroll_threshold_px,
				DEFAULT_APP_SETTINGS.chat.autoscroll_threshold_px
			),
			timestamp_locale:
				(chat.timestamp_locale ?? '').trim() || DEFAULT_APP_SETTINGS.chat.timestamp_locale
		},
		notifications: {
			desktop_enabled: hasNotifications
				? notifications.desktop_enabled === true
				: notifications.desktop_enabled === true,
			sound_enabled: notifications.sound_enabled !== false,
			mentions_enabled: notifications.mentions_enabled !== false,
			mention_alert_mode:
				notifications.mention_alert_mode === 'open_chats_only' ||
				notifications.mention_alert_mode === 'only_when_unfocused'
					? notifications.mention_alert_mode
					: 'every_joined_chat',
			visible_mention_alert_mode:
				notifications.visible_mention_alert_mode === 'sound_only' ||
				notifications.visible_mention_alert_mode === 'desktop_alert'
					? notifications.visible_mention_alert_mode
					: 'off',
			mention_match_case: notifications.mention_match_case === true,
			mention_match_whole_username: notifications.mention_match_whole_username !== false,
			mention_match_bare_username: notifications.mention_match_bare_username !== false,
			go_live_enabled: notifications.go_live_enabled !== false,
			go_live_channels: normalizeGoLiveChannels(notifications.go_live_channels)
		},
		translation: {
			enabled: typeof translation.enabled === 'boolean' ? translation.enabled : false,
			target_language: translation.target_language === 'rus' ? 'rus' : 'eng',
			translate_history:
				typeof translation.translate_history === 'boolean'
					? translation.translate_history
					: DEFAULT_APP_SETTINGS.translation.translate_history,
			translate_deleted_messages:
				typeof translation.translate_deleted_messages === 'boolean'
					? translation.translate_deleted_messages
					: DEFAULT_APP_SETTINGS.translation.translate_deleted_messages,
			detection_policy:
				translation.detection_policy === 'reliable_only' ? 'reliable_only' : 'best_guess',
			queue_policy: translation.queue_policy === 'oldest_first' ? 'oldest_first' : 'newest_first',
			queue_capacity: translationLimit(translation.queue_capacity, 256),
			max_in_flight: translationLimit(translation.max_in_flight, 16),
			layout:
				translation.layout === 'language_tag' ||
				translation.layout === 'message_text' ||
				translation.layout === 'timestamp_end' ||
				translation.layout === 'connector'
					? translation.layout
					: DEFAULT_APP_SETTINGS.translation.layout
		},
		emotes: {
			...DEFAULT_APP_SETTINGS.emotes,
			...emotes,
			providers,
			autocomplete_enabled:
				typeof emotes.autocomplete_enabled === 'boolean'
					? emotes.autocomplete_enabled
					: DEFAULT_APP_SETTINGS.emotes.autocomplete_enabled,
			tab_completion_enabled:
				typeof emotes.tab_completion_enabled === 'boolean'
					? emotes.tab_completion_enabled
					: DEFAULT_APP_SETTINGS.emotes.tab_completion_enabled,
			tab_completion_mode:
				emotes.tab_completion_mode === 'inline'
					? 'inline'
					: DEFAULT_APP_SETTINGS.emotes.tab_completion_mode,
			tab_completion_no_match_behavior:
				emotes.tab_completion_no_match_behavior === 'stay_in_input'
					? 'stay_in_input'
					: DEFAULT_APP_SETTINGS.emotes.tab_completion_no_match_behavior,
			search_sort_order:
				emotes.search_sort_order === 'default'
					? 'default'
					: DEFAULT_APP_SETTINGS.emotes.search_sort_order,
			track_usage:
				typeof emotes.track_usage === 'boolean'
					? emotes.track_usage
					: DEFAULT_APP_SETTINGS.emotes.track_usage,
			autocomplete_min_chars: positive(
				emotes.autocomplete_min_chars,
				DEFAULT_APP_SETTINGS.emotes.autocomplete_min_chars
			),
			search_debounce_ms: positive(
				emotes.search_debounce_ms,
				DEFAULT_APP_SETTINGS.emotes.search_debounce_ms
			),
			autocomplete_result_limit: positive(
				emotes.autocomplete_result_limit,
				DEFAULT_APP_SETTINGS.emotes.autocomplete_result_limit
			),
			picker_result_limit: positive(
				emotes.picker_result_limit,
				DEFAULT_APP_SETTINGS.emotes.picker_result_limit
			),
			picker_columns: positive(emotes.picker_columns, DEFAULT_APP_SETTINGS.emotes.picker_columns),
			picker_max_height_px: positive(
				emotes.picker_max_height_px,
				DEFAULT_APP_SETTINGS.emotes.picker_max_height_px
			),
			inline_emote_px: positive(emotes.inline_emote_px, DEFAULT_APP_SETTINGS.emotes.inline_emote_px)
		},
		channel_cache: {
			...DEFAULT_APP_SETTINGS.channel_cache,
			...channelCache,
			poll_interval_secs: positive(
				channelCache.poll_interval_secs,
				DEFAULT_APP_SETTINGS.channel_cache.poll_interval_secs
			),
			error_log_throttle_secs: positive(
				channelCache.error_log_throttle_secs,
				DEFAULT_APP_SETTINGS.channel_cache.error_log_throttle_secs
			),
			user_lookup_chunk_size: positive(
				channelCache.user_lookup_chunk_size,
				DEFAULT_APP_SETTINGS.channel_cache.user_lookup_chunk_size
			)
		},
		auth: {
			...DEFAULT_APP_SETTINGS.auth,
			...auth,
			login_activation_delay_ms: normalizeLoginActivationDelay(auth.login_activation_delay_ms),
			refresh_supervisor_tick_secs: positive(
				auth.refresh_supervisor_tick_secs,
				DEFAULT_APP_SETTINGS.auth.refresh_supervisor_tick_secs
			),
			validation_interval_secs: positive(
				auth.validation_interval_secs,
				DEFAULT_APP_SETTINGS.auth.validation_interval_secs
			),
			refresh_if_remaining_lt_secs: positive(
				auth.refresh_if_remaining_lt_secs,
				DEFAULT_APP_SETTINGS.auth.refresh_if_remaining_lt_secs
			)
		},
		eventsub: {
			...DEFAULT_APP_SETTINGS.eventsub,
			...eventsub,
			socket_idle_timeout_secs: positive(
				eventsub.socket_idle_timeout_secs,
				DEFAULT_APP_SETTINGS.eventsub.socket_idle_timeout_secs
			),
			retry_base_secs: positive(
				eventsub.retry_base_secs,
				DEFAULT_APP_SETTINGS.eventsub.retry_base_secs
			),
			retry_max_secs: positive(
				eventsub.retry_max_secs,
				DEFAULT_APP_SETTINGS.eventsub.retry_max_secs
			),
			debug_cost_watcher_interval_secs: positive(
				eventsub.debug_cost_watcher_interval_secs,
				DEFAULT_APP_SETTINGS.eventsub.debug_cost_watcher_interval_secs
			),
			unparseable_warning_throttle_secs: positive(
				eventsub.unparseable_warning_throttle_secs,
				DEFAULT_APP_SETTINGS.eventsub.unparseable_warning_throttle_secs
			),
			subscription_error_throttle_secs: positive(
				eventsub.subscription_error_throttle_secs,
				DEFAULT_APP_SETTINGS.eventsub.subscription_error_throttle_secs
			)
		},
		network: {
			...DEFAULT_APP_SETTINGS.network,
			...network,
			connect_timeout_secs: positive(
				network.connect_timeout_secs,
				DEFAULT_APP_SETTINGS.network.connect_timeout_secs
			),
			request_timeout_secs: positive(
				network.request_timeout_secs,
				DEFAULT_APP_SETTINGS.network.request_timeout_secs
			),
			metadata_concurrency: Math.min(
				32,
				positive(network.metadata_concurrency, DEFAULT_APP_SETTINGS.network.metadata_concurrency)
			),
			retry_base_secs: positive(
				network.retry_base_secs,
				DEFAULT_APP_SETTINGS.network.retry_base_secs
			),
			retry_max_secs: Math.max(
				positive(network.retry_base_secs, DEFAULT_APP_SETTINGS.network.retry_base_secs),
				positive(network.retry_max_secs, DEFAULT_APP_SETTINGS.network.retry_max_secs)
			)
		},
		providers: {
			...DEFAULT_APP_SETTINGS.providers,
			...providersSettings,
			http_connect_timeout_secs: positive(
				providersSettings.http_connect_timeout_secs,
				DEFAULT_APP_SETTINGS.providers.http_connect_timeout_secs
			),
			http_request_timeout_secs: positive(
				providersSettings.http_request_timeout_secs,
				DEFAULT_APP_SETTINGS.providers.http_request_timeout_secs
			),
			metadata_retention_secs: positive(
				providersSettings.metadata_retention_secs,
				DEFAULT_APP_SETTINGS.providers.metadata_retention_secs
			)
		}
	};
}

export function applyThemePreference(theme: AppearanceTheme): () => void {
	const root = document.documentElement;
	const media = window.matchMedia('(prefers-color-scheme: dark)');
	const update = () => {
		const dark = theme === 'dark' || (theme === 'system' && media.matches);
		root.classList.toggle('dark', dark);
		root.classList.toggle('light', !dark);
	};

	update();

	if (theme !== 'system') return () => {};

	media.addEventListener('change', update);
	return () => media.removeEventListener('change', update);
}

export function gridTemplateColumns(columns: number): string {
	return `repeat(${positive(columns, DEFAULT_APP_SETTINGS.emotes.picker_columns)}, minmax(0, 1fr))`;
}

export function px(value: number): string {
	return `${Math.max(1, Math.floor(value))}px`;
}

function normalizeReduceMotion(value: unknown): ReduceMotionPreference {
	return value === 'on' || value === 'off' ? value : 'system';
}

function normalizeDeletedMessageDisplay(value: unknown): DeletedMessageDisplayMode {
	return value === 'marker' || value === 'remove' ? value : 'muted';
}

function positive(value: number, fallback: number): number {
	return Number.isFinite(value) && value > 0 ? Math.floor(value) : fallback;
}

function normalizeLoginActivationDelay(value: number): number {
	const normalized = positive(value, DEFAULT_LOGIN_ACTIVATION_DELAY_MS);
	return LEGACY_LOGIN_ACTIVATION_DELAY_MS.has(normalized)
		? DEFAULT_LOGIN_ACTIVATION_DELAY_MS
		: normalized;
}

function translationLimit(value: number, fallback: number): number {
	return Number.isSafeInteger(value) ? Math.min(256, Math.max(1, value)) : fallback;
}

function normalizeGoLiveChannels(channels: unknown): GoLiveChannel[] {
	if (!Array.isArray(channels)) return [];
	const seen = new Set<string>();
	const normalized: GoLiveChannel[] = [];
	for (const entry of channels) {
		if (!entry || typeof entry !== 'object') continue;
		const candidate = entry as { provider?: unknown; login?: unknown };
		const provider =
			(typeof candidate.provider === 'string' ? candidate.provider.trim().toLowerCase() : '') ||
			'twitch';
		const login =
			typeof candidate.login === 'string'
				? candidate.login
						.trim()
						.replace(/^[#@]+/, '')
						.trim()
						.toLowerCase()
				: '';
		if (!login) continue;
		const key = `${provider}:${login}`;
		if (seen.has(key)) continue;
		seen.add(key);
		normalized.push({ provider, login });
	}
	return normalized;
}

export function normalizeBackgroundCollection(value: unknown): BackgroundChatCollection[] {
	if (!Array.isArray(value)) return [...BACKGROUND_CHAT_COLLECTION_ORDER];
	const present = new Set<BackgroundChatCollection>();
	for (const entry of value) {
		if (entry === 'recent' || entry === 'live' || entry === 'offline') {
			present.add(entry);
		}
	}
	return BACKGROUND_CHAT_COLLECTION_ORDER.filter((category) => present.has(category));
}
