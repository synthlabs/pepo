import { describe, expect, it } from 'vitest';
import type { AppSettings } from '#lib/bindings.ts';
import {
	DEFAULT_APP_SETTINGS,
	gridTemplateColumns,
	normalizeAppSettings,
	px
} from '#lib/settings.ts';

describe('settings helpers', () => {
	it('defaults and bounds the initial history row setting', () => {
		const settings = structuredClone(DEFAULT_APP_SETTINGS);
		expect(settings.chat.initial_history_rows).toBe(40);
		for (const invalid of [0, 201, 2.5, NaN]) {
			settings.chat.initial_history_rows = invalid;
			expect(normalizeAppSettings(settings).chat.initial_history_rows).toBe(40);
		}
		for (const valid of [1, 40, 200]) {
			settings.chat.initial_history_rows = valid;
			expect(normalizeAppSettings(settings).chat.initial_history_rows).toBe(valid);
		}
	});
	it('defaults mention highlighting on for legacy settings and preserves opt-out', () => {
		expect(DEFAULT_APP_SETTINGS.chat.highlight_mentions).toBe(true);
		const legacy = JSON.parse(JSON.stringify(DEFAULT_APP_SETTINGS));
		delete legacy.chat.highlight_mentions;
		expect(normalizeAppSettings(legacy).chat.highlight_mentions).toBe(true);
		for (const enabled of [true, false]) {
			legacy.chat.highlight_mentions = enabled;
			expect(normalizeAppSettings(legacy).chat.highlight_mentions).toBe(enabled);
		}
		legacy.chat.highlight_mentions = 'no';
		expect(normalizeAppSettings(legacy).chat.highlight_mentions).toBe(true);
	});

	it('defaults notification settings, migrates legacy chat fields, and normalizes go-live channels', () => {
		expect(DEFAULT_APP_SETTINGS.notifications).toEqual({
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
		});
		const legacy = JSON.parse(JSON.stringify(DEFAULT_APP_SETTINGS));
		delete legacy.notifications;
		legacy.chat.desktop_mention_notifications = true;
		legacy.chat.desktop_mention_notification_sound = false;
		legacy.chat.mention_alert_mode = 'only_when_unfocused';
		legacy.chat.mention_match_case = true;
		legacy.chat.mention_match_whole_username = false;
		legacy.chat.mention_match_bare_username = false;

		const migrated = normalizeAppSettings(legacy);
		expect(migrated.notifications).toEqual({
			desktop_enabled: true,
			sound_enabled: false,
			mentions_enabled: true,
			mention_alert_mode: 'only_when_unfocused',
			visible_mention_alert_mode: 'off',
			mention_match_case: true,
			mention_match_whole_username: false,
			mention_match_bare_username: false,
			go_live_enabled: true,
			go_live_channels: []
		});
		expect(migrated.chat).not.toHaveProperty('desktop_mention_notifications');
		expect(migrated.chat).not.toHaveProperty('desktop_mention_notification_sound');

		const invalidSound = JSON.parse(JSON.stringify(DEFAULT_APP_SETTINGS));
		invalidSound.notifications.sound_enabled = 'no';
		invalidSound.notifications.visible_mention_alert_mode = 'yes';
		const normalizedInvalid = normalizeAppSettings(invalidSound);
		expect(normalizedInvalid.notifications.sound_enabled).toBe(true);
		expect(normalizedInvalid.notifications.visible_mention_alert_mode).toBe('off');

		for (const mode of ['off', 'sound_only', 'desktop_alert'] as const) {
			const visibleAlerts = structuredClone(DEFAULT_APP_SETTINGS);
			visibleAlerts.notifications.visible_mention_alert_mode = mode;
			expect(normalizeAppSettings(visibleAlerts).notifications.visible_mention_alert_mode).toBe(
				mode
			);
		}

		const channels = structuredClone(DEFAULT_APP_SETTINGS);
		channels.notifications.go_live_enabled = true;
		channels.notifications.go_live_channels = [
			{ provider: ' TWITCH ', login: ' #Maya ' },
			{ provider: '', login: '@maya' },
			{ provider: 'twitch', login: '   ' },
			{ provider: 'twitch', login: 'Luna' }
		];
		expect(normalizeAppSettings(channels).notifications.go_live_channels).toEqual([
			{ provider: 'twitch', login: 'maya' },
			{ provider: 'twitch', login: 'luna' }
		]);
	});

	it('defaults system backgrounds on and badge size to 20px, preserving explicit choices without migrating legacy emotes.inline_badge_px', () => {
		expect(DEFAULT_APP_SETTINGS.chat.show_system_message_background).toBe(true);
		expect(DEFAULT_APP_SETTINGS.chat.inline_badge_px).toBe(20);
		const legacy = JSON.parse(JSON.stringify(DEFAULT_APP_SETTINGS));
		delete legacy.chat.show_system_message_background;
		delete legacy.chat.inline_badge_px;
		legacy.emotes.inline_badge_px = 32;
		const normalized = normalizeAppSettings(legacy);
		expect(normalized.chat.show_system_message_background).toBe(true);
		expect(normalized.chat.inline_badge_px).toBe(20);
		expect(normalized.emotes).not.toHaveProperty('inline_badge_px');
		for (const enabled of [true, false]) {
			legacy.chat.show_system_message_background = enabled;
			expect(normalizeAppSettings(legacy).chat.show_system_message_background).toBe(enabled);
		}
		legacy.chat.show_system_message_background = 'yes';
		expect(normalizeAppSettings(legacy).chat.show_system_message_background).toBe(true);
		legacy.chat.inline_badge_px = 0;
		expect(normalizeAppSettings(legacy).chat.inline_badge_px).toBe(20);
		legacy.chat.inline_badge_px = 24;
		expect(normalizeAppSettings(legacy).chat.inline_badge_px).toBe(24);
	});

	it('defaults reduce_motion to system for legacy or invalid values and preserves explicit choices', () => {
		expect(DEFAULT_APP_SETTINGS.appearance.reduce_motion).toBe('system');
		const legacy = JSON.parse(JSON.stringify(DEFAULT_APP_SETTINGS));
		delete legacy.appearance.reduce_motion;
		expect(normalizeAppSettings(legacy).appearance.reduce_motion).toBe('system');
		for (const choice of ['system', 'on', 'off'] as const) {
			legacy.appearance.reduce_motion = choice;
			expect(normalizeAppSettings(legacy).appearance.reduce_motion).toBe(choice);
		}
		legacy.appearance.reduce_motion = 'always';
		expect(normalizeAppSettings(legacy).appearance.reduce_motion).toBe('system');
	});

	it('discards legacy sidebar settings without mutating the saved object', () => {
		const legacy = {
			...structuredClone(DEFAULT_APP_SETTINGS),
			layout: { sidebar_open: false }
		};
		legacy.appearance.theme = 'light';
		legacy.chat.message_limit = 900;
		const normalized = normalizeAppSettings(legacy);
		expect(normalized).not.toHaveProperty('layout');
		expect(JSON.parse(JSON.stringify(normalized))).not.toHaveProperty('layout');
		expect(normalized.appearance.theme).toBe('light');
		expect(normalized.chat.message_limit).toBe(900);
		expect(normalized.schema_version).toBe(1);
		expect(legacy.layout.sidebar_open).toBe(false);
	});

	it('defaults history translation on and preserves an explicit opt-out', () => {
		expect(DEFAULT_APP_SETTINGS.translation.translate_history).toBe(true);
		const legacy = { ...DEFAULT_APP_SETTINGS, translation: { enabled: true } } as AppSettings;
		expect(normalizeAppSettings(legacy).translation.translate_history).toBe(true);
		const disabled = structuredClone(DEFAULT_APP_SETTINGS);
		disabled.translation.translate_history = false;
		expect(normalizeAppSettings(disabled).translation.translate_history).toBe(false);
	});
	it('fills older translation preferences and normalizes processing bounds', () => {
		const older = {
			...DEFAULT_APP_SETTINGS,
			translation: { enabled: true, target_language: 'rus', layout: 'connector' }
		} as AppSettings;
		expect(normalizeAppSettings(older).translation).toEqual({
			...DEFAULT_APP_SETTINGS.translation,
			...older.translation
		});
		const configured = normalizeAppSettings({
			...DEFAULT_APP_SETTINGS,
			translation: {
				...DEFAULT_APP_SETTINGS.translation,
				translate_history: true,
				detection_policy: 'best_guess',
				queue_policy: 'oldest_first',
				queue_capacity: 0,
				max_in_flight: 999
			}
		});
		expect(configured.translation).toMatchObject({
			translate_history: true,
			detection_policy: 'best_guess',
			queue_policy: 'oldest_first',
			queue_capacity: 1,
			max_in_flight: 256
		});
		for (const invalid of [NaN, Infinity, 1.5, undefined]) {
			const settings = structuredClone(DEFAULT_APP_SETTINGS);
			settings.translation.queue_capacity = invalid as number;
			settings.translation.max_in_flight = invalid as number;
			expect(normalizeAppSettings(settings).translation).toMatchObject({
				queue_capacity: 256,
				max_in_flight: 16
			});
		}
	});
	it('defaults translation independently of the discarded legacy layout', () => {
		const legacy = structuredClone(DEFAULT_APP_SETTINGS) as Partial<AppSettings>;
		delete legacy.translation;
		Object.assign(legacy.chat!, { translation_layout: 'connector' });
		expect(normalizeAppSettings(legacy as AppSettings).translation).toEqual(
			DEFAULT_APP_SETTINGS.translation
		);
		const invalid = {
			...DEFAULT_APP_SETTINGS,
			translation: { enabled: 'yes', target_language: 'deu', layout: 'future' }
		} as unknown as AppSettings;
		expect(normalizeAppSettings(invalid).translation).toEqual(DEFAULT_APP_SETTINGS.translation);
		const configured = {
			...DEFAULT_APP_SETTINGS,
			translation: {
				...DEFAULT_APP_SETTINGS.translation,
				enabled: true,
				target_language: 'rus',
				layout: 'connector' as const
			}
		};
		expect(normalizeAppSettings(configured).translation).toEqual(configured.translation);
	});
	it('defaults the diagnostics section and rejects non-boolean capture flags', () => {
		const legacy = structuredClone(DEFAULT_APP_SETTINGS) as Partial<AppSettings>;
		delete legacy.diagnostics;
		expect(normalizeAppSettings(legacy as AppSettings).diagnostics).toEqual({
			capture_window_errors: true
		});
		const invalid = structuredClone(DEFAULT_APP_SETTINGS);
		invalid.diagnostics.capture_window_errors = 'no' as unknown as boolean;
		expect(normalizeAppSettings(invalid).diagnostics.capture_window_errors).toBe(true);
		const disabled = structuredClone(DEFAULT_APP_SETTINGS);
		disabled.diagnostics.capture_window_errors = false;
		expect(normalizeAppSettings(disabled).diagnostics.capture_window_errors).toBe(false);
	});

	it('defaults missing history policy fields and preserves explicit toggles', () => {
		expect(DEFAULT_APP_SETTINGS.chat.history_persistence_enabled).toBe(true);
		const legacy = structuredClone(DEFAULT_APP_SETTINGS) as Partial<AppSettings>;
		legacy.chat = { message_limit: 500 } as AppSettings['chat'];
		const defaults = normalizeAppSettings(legacy as AppSettings).chat;
		expect(defaults.history_persistence_enabled).toBe(true);
		expect(defaults.pause_message_gc_while_paused).toBe(true);
		expect(defaults.batch_live_messages).toBe(true);
		expect(defaults.message_batch_interval_ms).toBe(200);
		expect(defaults.message_gc_interval_ms).toBe(250);

		const invalidPersistence = structuredClone(DEFAULT_APP_SETTINGS);
		invalidPersistence.chat.history_persistence_enabled = 'no' as unknown as boolean;
		expect(normalizeAppSettings(invalidPersistence).chat.history_persistence_enabled).toBe(true);

		const configured = normalizeAppSettings({
			...DEFAULT_APP_SETTINGS,
			chat: {
				...DEFAULT_APP_SETTINGS.chat,
				history_persistence_enabled: false,
				pause_message_gc_while_paused: false,
				batch_live_messages: false,
				message_batch_interval_ms: 0,
				message_gc_interval_ms: -1
			}
		}).chat;
		expect(configured.history_persistence_enabled).toBe(false);
		expect(configured.pause_message_gc_while_paused).toBe(false);
		expect(configured.batch_live_messages).toBe(false);
		expect(configured.message_batch_interval_ms).toBe(200);
		expect(configured.message_gc_interval_ms).toBe(250);
	});
	it('defaults emote tab completion settings for legacy configs and normalizes invalid values', () => {
		expect(DEFAULT_APP_SETTINGS.emotes.tab_completion_enabled).toBe(true);
		expect(DEFAULT_APP_SETTINGS.emotes.tab_completion_mode).toBe('picker');
		expect(DEFAULT_APP_SETTINGS.emotes.tab_completion_no_match_behavior).toBe('move_focus');

		const legacy = JSON.parse(JSON.stringify(DEFAULT_APP_SETTINGS));
		delete legacy.emotes.tab_completion_enabled;
		delete legacy.emotes.tab_completion_mode;
		delete legacy.emotes.tab_completion_no_match_behavior;
		expect(normalizeAppSettings(legacy).emotes).toMatchObject({
			tab_completion_enabled: true,
			tab_completion_mode: 'picker',
			tab_completion_no_match_behavior: 'move_focus'
		});

		const invalid = {
			...structuredClone(DEFAULT_APP_SETTINGS),
			emotes: {
				...structuredClone(DEFAULT_APP_SETTINGS.emotes),
				autocomplete_enabled: 'yes',
				tab_completion_enabled: 'no',
				tab_completion_mode: 'unknown',
				tab_completion_no_match_behavior: 'unknown'
			}
		} as unknown as AppSettings;
		expect(normalizeAppSettings(invalid).emotes).toMatchObject({
			autocomplete_enabled: true,
			tab_completion_enabled: true,
			tab_completion_mode: 'picker',
			tab_completion_no_match_behavior: 'move_focus'
		});

		const configured = normalizeAppSettings({
			...structuredClone(DEFAULT_APP_SETTINGS),
			emotes: {
				...structuredClone(DEFAULT_APP_SETTINGS.emotes),
				tab_completion_enabled: false,
				tab_completion_mode: 'inline',
				tab_completion_no_match_behavior: 'stay_in_input'
			}
		});
		expect(configured.emotes).toMatchObject({
			tab_completion_enabled: false,
			tab_completion_mode: 'inline',
			tab_completion_no_match_behavior: 'stay_in_input'
		});
	});

	it('defaults and normalizes emote usage sorting and tracking settings', () => {
		expect(DEFAULT_APP_SETTINGS.emotes.search_sort_order).toBe('most_used');
		expect(DEFAULT_APP_SETTINGS.emotes.track_usage).toBe(true);

		const legacy = JSON.parse(JSON.stringify(DEFAULT_APP_SETTINGS));
		delete legacy.emotes.search_sort_order;
		delete legacy.emotes.track_usage;
		expect(normalizeAppSettings(legacy).emotes).toMatchObject({
			search_sort_order: 'most_used',
			track_usage: true
		});

		const invalid = {
			...structuredClone(DEFAULT_APP_SETTINGS),
			emotes: {
				...structuredClone(DEFAULT_APP_SETTINGS.emotes),
				search_sort_order: 'alphabetical',
				track_usage: 'nope'
			}
		} as unknown as AppSettings;
		expect(normalizeAppSettings(invalid).emotes).toMatchObject({
			search_sort_order: 'most_used',
			track_usage: true
		});

		const configured = normalizeAppSettings({
			...structuredClone(DEFAULT_APP_SETTINGS),
			emotes: {
				...structuredClone(DEFAULT_APP_SETTINGS.emotes),
				search_sort_order: 'default',
				track_usage: false
			}
		});
		expect(configured.emotes).toMatchObject({
			search_sort_order: 'default',
			track_usage: false
		});
	});

	it('dedupes provider preferences and appends missing defaults', () => {
		const settings: AppSettings = {
			...DEFAULT_APP_SETTINGS,
			emotes: {
				...DEFAULT_APP_SETTINGS.emotes,
				providers: [
					{ id: 'bttv', enabled: false },
					{ id: 'twitch', enabled: true },
					{ id: 'bttv', enabled: true }
				]
			}
		};

		expect(normalizeAppSettings(settings).emotes.providers).toEqual([
			{ id: 'bttv', enabled: false },
			{ id: 'twitch', enabled: true },
			{ id: 'ffz', enabled: true },
			{ id: 'seventv', enabled: true }
		]);
	});

	it('falls back for non-positive numeric values without changing boolean toggles', () => {
		const settings = normalizeAppSettings({
			...DEFAULT_APP_SETTINGS,
			channel_cache: {
				...DEFAULT_APP_SETTINGS.channel_cache,
				recurring_poll_enabled: false,
				poll_interval_secs: 0,
				error_log_throttle_enabled: false,
				error_log_throttle_secs: 0,
				user_lookup_chunk_size: 0
			},
			eventsub: {
				...DEFAULT_APP_SETTINGS.eventsub,
				debug_cost_watcher_enabled: false,
				repeated_log_throttle_enabled: false,
				socket_idle_timeout_secs: 0,
				retry_base_secs: 0,
				retry_max_secs: 0,
				debug_cost_watcher_interval_secs: 0,
				unparseable_warning_throttle_secs: 0,
				subscription_error_throttle_secs: 0
			}
		});

		expect(settings.channel_cache.recurring_poll_enabled).toBe(false);
		expect(settings.channel_cache.poll_interval_secs).toBe(60);
		expect(settings.channel_cache.error_log_throttle_enabled).toBe(false);
		expect(settings.channel_cache.error_log_throttle_secs).toBe(300);
		expect(settings.channel_cache.user_lookup_chunk_size).toBe(100);
		expect(settings.eventsub.debug_cost_watcher_enabled).toBe(false);
		expect(settings.eventsub.repeated_log_throttle_enabled).toBe(false);
		expect(settings.eventsub.socket_idle_timeout_secs).toBe(30);
		expect(settings.eventsub.retry_base_secs).toBe(5);
		expect(settings.eventsub.retry_max_secs).toBe(60);
		expect(settings.eventsub.debug_cost_watcher_interval_secs).toBe(30);
		expect(settings.eventsub.unparseable_warning_throttle_secs).toBe(60);
		expect(settings.eventsub.subscription_error_throttle_secs).toBe(300);
	});

	it('accepts the timestamp-end chat translation layout', () => {
		const settings = normalizeAppSettings({
			...DEFAULT_APP_SETTINGS,
			translation: {
				...DEFAULT_APP_SETTINGS.translation,
				layout: 'timestamp_end'
			}
		});

		expect(settings.translation.layout).toBe('timestamp_end');
	});

	it('accepts the connector chat translation layout', () => {
		const settings = normalizeAppSettings({
			...DEFAULT_APP_SETTINGS,
			translation: {
				...DEFAULT_APP_SETTINGS.translation,
				layout: 'connector'
			}
		});

		expect(settings.translation.layout).toBe('connector');
	});

	it('falls back to the default chat translation layout when missing or invalid', () => {
		const missingLayout = normalizeAppSettings({
			...DEFAULT_APP_SETTINGS,
			translation: {
				...DEFAULT_APP_SETTINGS.translation,
				layout: undefined
			}
		} as unknown as AppSettings);
		const invalidLayout = normalizeAppSettings({
			...DEFAULT_APP_SETTINGS,
			translation: {
				...DEFAULT_APP_SETTINGS.translation,
				layout: 'future_layout'
			}
		} as unknown as AppSettings);

		expect(missingLayout.translation.layout).toBe('connector');
		expect(invalidLayout.translation.layout).toBe('connector');
	});

	it('formats positive layout values', () => {
		expect(px(0)).toBe('1px');
		expect(gridTemplateColumns(0)).toBe('repeat(8, minmax(0, 1fr))');
	});

	it('defaults login activation delay to 2200ms and upgrades legacy delays while preserving custom values', () => {
		expect(DEFAULT_APP_SETTINGS.auth.login_activation_delay_ms).toBe(2200);

		for (const legacyDelay of [500, 1400]) {
			const legacy = structuredClone(DEFAULT_APP_SETTINGS);
			legacy.auth.login_activation_delay_ms = legacyDelay;
			expect(normalizeAppSettings(legacy).auth.login_activation_delay_ms).toBe(2200);
		}

		for (const invalid of [0, -1, Number.NaN]) {
			const settings = structuredClone(DEFAULT_APP_SETTINGS);
			settings.auth.login_activation_delay_ms = invalid;
			expect(normalizeAppSettings(settings).auth.login_activation_delay_ms).toBe(2200);
		}

		const custom = structuredClone(DEFAULT_APP_SETTINGS);
		custom.auth.login_activation_delay_ms = 2500;
		expect(normalizeAppSettings(custom).auth.login_activation_delay_ms).toBe(2500);
	});
});

describe('chat engine settings', () => {
	it('defaults background collection and divider while dropping legacy join_mode', () => {
		const old = structuredClone(DEFAULT_APP_SETTINGS);
		delete (old.chat as Partial<typeof old.chat>).background_collection;
		delete (old.chat as Partial<typeof old.chat>).show_history_divider;
		Object.assign(old.chat, { join_mode: 'single' });
		const normalized = normalizeAppSettings(old);
		expect(normalized.chat.background_collection).toEqual(['recent', 'live', 'offline']);
		expect(normalized.chat).not.toHaveProperty('join_mode');
		expect(normalized.chat.show_history_divider).toBe(true);

		const openOnly = structuredClone(DEFAULT_APP_SETTINGS);
		openOnly.chat.background_collection = [];
		openOnly.chat.show_history_divider = false;
		expect(normalizeAppSettings(openOnly).chat.background_collection).toEqual([]);
		expect(normalizeAppSettings(openOnly).chat.show_history_divider).toBe(false);
	});
	it('normalizes background collection combinations and defaults moderation notices while preserving opt-out', () => {
		const unordered = structuredClone(DEFAULT_APP_SETTINGS);
		Object.assign(unordered.chat, {
			background_collection: ['offline', 'live', 'offline', 'invalid', 'recent']
		});
		expect(normalizeAppSettings(unordered).chat.background_collection).toEqual([
			'recent',
			'live',
			'offline'
		]);

		for (const combo of [
			[],
			['recent'],
			['live'],
			['offline'],
			['recent', 'live'],
			['recent', 'offline'],
			['live', 'offline'],
			['recent', 'live', 'offline']
		] as const) {
			const value = structuredClone(DEFAULT_APP_SETTINGS);
			value.chat.background_collection = [...combo];
			expect(normalizeAppSettings(value).chat.background_collection).toEqual([...combo]);
		}

		const old = structuredClone(DEFAULT_APP_SETTINGS);
		delete (old.chat as Partial<typeof old.chat>).moderation_notices_enabled;
		expect(normalizeAppSettings(old).chat.moderation_notices_enabled).toBe(true);
		old.chat.moderation_notices_enabled = false;
		expect(normalizeAppSettings(old).chat.moderation_notices_enabled).toBe(false);
	});

	it('defaults and normalizes deleted-message display, channel clear, and deleted-message translation settings', () => {
		expect(DEFAULT_APP_SETTINGS.chat.deleted_message_display).toBe('muted');
		expect(DEFAULT_APP_SETTINGS.chat.clear_chat_on_chat_cleared).toBe(false);
		expect(DEFAULT_APP_SETTINGS.translation.translate_deleted_messages).toBe(false);

		const legacy = JSON.parse(JSON.stringify(DEFAULT_APP_SETTINGS));
		delete legacy.chat.deleted_message_display;
		delete legacy.chat.clear_chat_on_chat_cleared;
		delete legacy.translation.translate_deleted_messages;
		const normalizedLegacy = normalizeAppSettings(legacy);
		expect(normalizedLegacy.chat.deleted_message_display).toBe('muted');
		expect(normalizedLegacy.chat.clear_chat_on_chat_cleared).toBe(false);
		expect(normalizedLegacy.translation.translate_deleted_messages).toBe(false);

		const invalid = JSON.parse(JSON.stringify(DEFAULT_APP_SETTINGS));
		invalid.chat.deleted_message_display = 'strikethrough';
		invalid.chat.clear_chat_on_chat_cleared = 'yes';
		invalid.translation.translate_deleted_messages = 'yes';
		const normalizedInvalid = normalizeAppSettings(invalid);
		expect(normalizedInvalid.chat.deleted_message_display).toBe('muted');
		expect(normalizedInvalid.chat.clear_chat_on_chat_cleared).toBe(false);
		expect(normalizedInvalid.translation.translate_deleted_messages).toBe(false);

		for (const mode of ['muted', 'marker', 'remove'] as const) {
			const next = structuredClone(DEFAULT_APP_SETTINGS);
			next.chat.deleted_message_display = mode;
			next.chat.clear_chat_on_chat_cleared = true;
			next.translation.translate_deleted_messages = true;
			const normalized = normalizeAppSettings(next);
			expect(normalized.chat.deleted_message_display).toBe(mode);
			expect(normalized.chat.clear_chat_on_chat_cleared).toBe(true);
			expect(normalized.translation.translate_deleted_messages).toBe(true);
		}
	});

	it('defaults and normalizes chat.trim_trailing_whitespace with opt-out preserved', () => {
		expect(DEFAULT_APP_SETTINGS.chat.trim_trailing_whitespace).toBe(true);

		const legacy = JSON.parse(JSON.stringify(DEFAULT_APP_SETTINGS));
		delete legacy.chat.trim_trailing_whitespace;
		expect(normalizeAppSettings(legacy).chat.trim_trailing_whitespace).toBe(true);

		const invalid = JSON.parse(JSON.stringify(DEFAULT_APP_SETTINGS));
		invalid.chat.trim_trailing_whitespace = 'no';
		expect(normalizeAppSettings(invalid).chat.trim_trailing_whitespace).toBe(true);

		const optedOut = structuredClone(DEFAULT_APP_SETTINGS);
		optedOut.chat.trim_trailing_whitespace = false;
		expect(normalizeAppSettings(optedOut).chat.trim_trailing_whitespace).toBe(false);
	});
});
