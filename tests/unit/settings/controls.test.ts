import { describe, expect, it } from 'vitest';
import { DEFAULT_APP_SETTINGS, normalizeAppSettings } from '#lib/settings.ts';
import {
	applySettingsPatch,
	applySettingsUpdate,
	SettingsAutosave,
	type SettingsSnapshot
} from '#lib/settings/autosave.ts';
import {
	SETTINGS_CONTROLS,
	controlUpdate,
	matchingControls,
	resetSettingsPatch,
	validateControlInput
} from '#lib/settings/controls.ts';

describe('settings controls', () => {
	it('defaults and autosaves mention highlighting and Notifications category settings', async () => {
		const notificationDefaults = {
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
		} as const;
		const legacy = structuredClone(DEFAULT_APP_SETTINGS);
		delete (legacy.chat as unknown as Record<string, unknown>).highlight_mentions;
		delete (legacy as unknown as Record<string, unknown>).notifications;
		const normalized = normalizeAppSettings(legacy);
		expect(normalized.chat.highlight_mentions).toBe(true);
		expect(normalized.notifications).toEqual(notificationDefaults);

		let saved = normalized;
		const writer = new SettingsAutosave(
			async (settings) => {
				saved = structuredClone(settings);
				return true;
			},
			() => {}
		);
		writer.receive(saved);

		const highlightControl = SETTINGS_CONTROLS.find(
			(control) => control.id === 'chat.highlight_mentions'
		)!;
		expect(highlightControl.category).toBe('chat');
		expect(highlightControl.more ?? false).toBe(false);
		expect(matchingControls(highlightControl.label)).toContain(highlightControl);
		expect(await writer.update(controlUpdate(highlightControl, false))).toBe(true);
		expect(saved.chat.highlight_mentions).toBe(false);

		const changes = {
			desktop_enabled: true,
			sound_enabled: false,
			mentions_enabled: false,
			go_live_enabled: false,
			mention_alert_mode: 'only_when_unfocused',
			visible_mention_alert_mode: 'sound_only',
			mention_match_case: true,
			mention_match_whole_username: false,
			mention_match_bare_username: false
		} as const;
		const basicFields = new Set([
			'desktop_enabled',
			'sound_enabled',
			'mentions_enabled',
			'go_live_enabled'
		]);
		for (const [field, value] of Object.entries(changes)) {
			const control = SETTINGS_CONTROLS.find((control) => control.id === `notifications.${field}`)!;
			expect(control.category).toBe('notifications');
			expect(matchingControls(control.label)).toContain(control);
			expect(control.more ?? false).toBe(!basicFields.has(field));
			expect(await writer.update(controlUpdate(control, value))).toBe(true);
		}
		expect(saved.notifications).toMatchObject(changes);

		const channelListControl = SETTINGS_CONTROLS.find(
			(control) => control.id === 'notifications.go_live_channels'
		)!;
		expect(channelListControl).toMatchObject({
			category: 'notifications',
			kind: 'go-live-channels'
		});
		expect(matchingControls('live channels')).toContain(channelListControl);
		expect(matchingControls('go-live channels')).toContain(channelListControl);
		expect(matchingControls('went-live channels')).toContain(channelListControl);

		expect(resetSettingsPatch('chat').chat?.highlight_mentions).toBe(true);
		expect(resetSettingsPatch('notifications').notifications).toEqual(notificationDefaults);
		expect(resetSettingsPatch('all').notifications).toEqual(notificationDefaults);
	});

	it('defaults, searches, resets, and persists user-card behavior settings', async () => {
		const defaults = {
			user_card_close_on_unfocus: true,
			user_card_chrome: 'compact',
			user_card_placement: 'near_username'
		};
		const legacy = JSON.parse(JSON.stringify(DEFAULT_APP_SETTINGS));
		for (const key of Object.keys(defaults)) delete legacy.chat[key];
		expect(normalizeAppSettings(legacy).chat).toMatchObject(defaults);
		const patch = {
			user_card_close_on_unfocus: false,
			user_card_chrome: 'native',
			user_card_placement: 'os'
		} as const;
		const saved = normalizeAppSettings(applySettingsPatch(DEFAULT_APP_SETTINGS, { chat: patch }));
		expect(saved.chat).toMatchObject(patch);
		for (const key of Object.keys(defaults)) {
			const control = SETTINGS_CONTROLS.find((control) => control.id === `chat.${key}`)!;
			expect(matchingControls(control.label)).toContain(control);
			expect(control.more ?? false).toBe(key !== 'user_card_close_on_unfocus');
		}
		for (const category of ['chat', 'all'] as const)
			expect(resetSettingsPatch(category).chat).toMatchObject(defaults);
	});
	it('defaults, searches, resets, and persists the username and mention controls', async () => {
		const defaults = {
			show_login_for_different_display_name: true,
			use_display_names_in_mentions: false,
			bold_mentions: true,
			mention_autocomplete_enabled: true
		};
		const legacy = structuredClone(DEFAULT_APP_SETTINGS);
		for (const field of Object.keys(defaults))
			delete (legacy.chat as unknown as Record<string, unknown>)[field];
		expect(normalizeAppSettings(legacy).chat).toMatchObject(defaults);
		let saved = structuredClone(DEFAULT_APP_SETTINGS);
		let snapshot!: SettingsSnapshot;
		const writer = new SettingsAutosave(
			async (settings) => {
				saved = structuredClone(settings);
				return true;
			},
			(value) => {
				snapshot = value;
			}
		);
		writer.receive(saved);
		for (const [field, value] of Object.entries(defaults)) {
			const control = SETTINGS_CONTROLS.find((item) => item.id === `chat.${field}`)!;
			expect(control).toMatchObject({
				category: 'chat',
				kind: 'toggle',
				...(field === 'mention_autocomplete_enabled' ? { group: 'Mentions' } : { more: true })
			});
			expect(control.more ?? false).toBe(field !== 'mention_autocomplete_enabled');
			expect(matchingControls(control.label)).toContain(control);
			expect(await writer.update(controlUpdate(control, !value))).toBe(true);
			writer.receive(JSON.parse(JSON.stringify(saved)));
			expect(snapshot.value.chat[field as keyof typeof defaults]).toBe(!value);
			for (const category of ['chat', 'all'] as const)
				expect(resetSettingsPatch(category).chat?.[field as keyof typeof defaults]).toBe(value);
		}
	});
	it('keeps moderation notices in advanced Chat settings and resets to enabled', () => {
		const control = SETTINGS_CONTROLS.find(
			(item) => item.id === 'chat.moderation_notices_enabled'
		)!;
		expect(control).toMatchObject({
			more: true,
			category: 'chat',
			kind: 'toggle',
			label: 'Moderation notices'
		});
		expect(matchingControls('ban timeout').map((item) => item.id)).toContain(control.id);
		expect(resetSettingsPatch('chat').chat?.moderation_notices_enabled).toBe(true);
	});
	it('keeps background chat collection in advanced Chat settings, searchable, and resettable to all', () => {
		const control = SETTINGS_CONTROLS.find((item) => item.id === 'chat.background_collection')!;
		expect(control).toMatchObject({
			more: true,
			category: 'chat',
			path: 'chat.background_collection',
			kind: 'background-collection',
			label: 'Background chat collection'
		});
		for (const query of ['background chat collection', 'recent', 'live', 'offline', 'open']) {
			expect(matchingControls(query).map((item) => item.id)).toContain(control.id);
		}
		for (const category of ['chat', 'all'] as const) {
			expect(resetSettingsPatch(category).chat?.background_collection).toEqual([
				'recent',
				'live',
				'offline'
			]);
		}
	});
	it('keeps badge size in Chat advanced settings and resets with Chat', () => {
		const control = SETTINGS_CONTROLS.find((item) => item.id === 'chat.inline_badge_px')!;
		expect(control).toMatchObject({
			more: true,
			category: 'chat',
			path: 'chat.inline_badge_px',
			kind: 'number',
			unit: 'px'
		});
		expect(matchingControls('badge size')).toContain(control);
		expect(resetSettingsPatch('chat').chat?.inline_badge_px).toBe(20);
		expect(resetSettingsPatch('emotes').emotes).not.toHaveProperty('inline_badge_px');
	});
	it('keeps notice alignment in Advanced, searchable, and resettable with a legacy default', () => {
		const control = SETTINGS_CONTROLS.find((item) => item.id === 'chat.center_system_messages')!;
		expect(control.more).toBe(true);
		expect(matchingControls('system messages')).toContain(control);
		expect(controlUpdate(control, true)).toEqual({ chat: { center_system_messages: true } });
		expect(resetSettingsPatch('chat').chat?.center_system_messages).toBe(false);
		const legacy = JSON.parse(JSON.stringify(DEFAULT_APP_SETTINGS));
		delete legacy.chat.center_system_messages;
		expect(normalizeAppSettings(legacy).chat.center_system_messages).toBe(false);
	});
	it('keeps the system background beside centering, searchable, and resettable to on', () => {
		const control = SETTINGS_CONTROLS.find(
			(item) => item.id === 'chat.show_system_message_background'
		)!;
		expect(control).toMatchObject({ more: true, category: 'chat', kind: 'toggle' });
		expect(SETTINGS_CONTROLS[SETTINGS_CONTROLS.indexOf(control) - 1].id).toBe(
			'chat.center_system_messages'
		);
		expect(matchingControls('system background')).toContain(control);
		expect(controlUpdate(control, false)).toEqual({
			chat: { show_system_message_background: false }
		});
		for (const category of ['chat', 'all'] as const) {
			expect(resetSettingsPatch(category).chat?.show_system_message_background).toBe(true);
		}
	});
	it('autosaves and restores the system background independently of centering and striping', async () => {
		let snapshot!: SettingsSnapshot;
		let saved = structuredClone(DEFAULT_APP_SETTINGS);
		const writer = new SettingsAutosave(
			async (settings) => {
				saved = structuredClone(settings);
				return true;
			},
			(value) => {
				snapshot = value;
			}
		);
		writer.receive(saved);
		const control = SETTINGS_CONTROLS.find(
			(item) => item.id === 'chat.show_system_message_background'
		)!;
		for (const enabled of [true, false]) {
			expect(await writer.update(controlUpdate(control, enabled))).toBe(true);
			writer.receive(JSON.parse(JSON.stringify(saved)));
			expect(snapshot.value.chat).toMatchObject({
				show_system_message_background: enabled,
				center_system_messages: false,
				alternate_backgrounds: true
			});
			expect(saved.chat.show_system_message_background).toBe(enabled);
		}
	});
	it('keeps processing controls in Advanced and makes them searchable', () => {
		for (const field of [
			'translate_history',
			'detection_policy',
			'queue_policy',
			'queue_capacity',
			'max_in_flight'
		]) {
			const control = SETTINGS_CONTROLS.find((item) => item.id === `translation.${field}`)!;
			expect(control.more).toBe(true);
			expect(matchingControls(control.label).map((item) => item.id)).toContain(control.id);
			if (control.kind === 'number') {
				for (const value of ['0', '257', '1.5'])
					expect(validateControlInput(control, value).error).toBeDefined();
				expect(validateControlInput(control, '256')).toEqual({ value: 256 });
			}
		}
		expect(
			SETTINGS_CONTROLS.find((item) => item.id === 'translation.layout')?.more
		).toBeUndefined();
	});
	it('does not reapply a failed provider toggle when another provider toggle is queued', async () => {
		let snapshot!: SettingsSnapshot;
		const requests: ((saved: boolean) => void)[] = [];
		const writer = new SettingsAutosave(
			() => new Promise<boolean>((resolve) => requests.push(resolve)),
			(value) => {
				snapshot = value;
			}
		);
		writer.receive(structuredClone(DEFAULT_APP_SETTINGS));
		const twitch = SETTINGS_CONTROLS.find((control) => control.provider === 'twitch')!;
		const bttv = SETTINGS_CONTROLS.find((control) => control.provider === 'bttv')!;
		const first = writer.update(controlUpdate(twitch, false));
		const second = writer.update(controlUpdate(bttv, false));
		requests[0](false);
		await first;
		requests[1](true);
		await second;
		expect(snapshot.value.emotes.providers.slice(0, 2)).toEqual([
			{ id: 'twitch', enabled: true },
			{ id: 'bttv', enabled: false }
		]);
	});
	it('defaults, searches, resets, and persists emote Tab completion controls', async () => {
		const defaults = {
			tab_completion_enabled: true,
			tab_completion_mode: 'picker',
			tab_completion_no_match_behavior: 'move_focus'
		} as const;
		const legacy = structuredClone(DEFAULT_APP_SETTINGS);
		for (const field of Object.keys(defaults)) {
			delete (legacy.emotes as unknown as Record<string, unknown>)[field];
		}
		expect(normalizeAppSettings(legacy).emotes).toMatchObject(defaults);

		let saved = normalizeAppSettings(legacy);
		const writer = new SettingsAutosave(
			async (settings) => {
				saved = structuredClone(settings);
				return true;
			},
			() => {}
		);
		writer.receive(saved);

		const toggleControl = SETTINGS_CONTROLS.find(
			(control) => control.id === 'emotes.tab_completion_enabled'
		)!;
		expect(toggleControl.more).toBeUndefined();
		expect(SETTINGS_CONTROLS[SETTINGS_CONTROLS.indexOf(toggleControl) - 1].id).toBe(
			'emotes.autocomplete_enabled'
		);

		const changes = {
			tab_completion_enabled: false,
			tab_completion_mode: 'inline',
			tab_completion_no_match_behavior: 'stay_in_input'
		} as const;
		for (const [field, value] of Object.entries(changes)) {
			const control = SETTINGS_CONTROLS.find((item) => item.id === `emotes.${field}`)!;
			expect(control.category).toBe('emotes');
			expect(control.more ?? false).toBe(field !== 'tab_completion_enabled');
			expect(matchingControls(control.label)).toContain(control);
			expect(await writer.update(controlUpdate(control, value))).toBe(true);
		}
		expect(saved.emotes).toMatchObject(changes);
		for (const category of ['emotes', 'all'] as const) {
			expect(resetSettingsPatch(category).emotes).toMatchObject(defaults);
		}
	});

	it('defaults, searches, resets, and persists emote usage sorting and tracking controls', async () => {
		const defaults = {
			search_sort_order: 'most_used',
			track_usage: true
		} as const;
		const legacy = structuredClone(DEFAULT_APP_SETTINGS);
		delete (legacy.emotes as unknown as Record<string, unknown>).search_sort_order;
		delete (legacy.emotes as unknown as Record<string, unknown>).track_usage;
		expect(normalizeAppSettings(legacy).emotes).toMatchObject(defaults);

		let saved = normalizeAppSettings(legacy);
		const writer = new SettingsAutosave(
			async (settings) => {
				saved = structuredClone(settings);
				return true;
			},
			() => {}
		);
		writer.receive(saved);

		const sortControl = SETTINGS_CONTROLS.find(
			(control) => control.id === 'emotes.search_sort_order'
		)!;
		expect(sortControl.category).toBe('emotes');
		expect(sortControl.group).toBe('Typing & display');
		expect(sortControl.more ?? false).toBe(false);
		expect(matchingControls('most used')).toContain(sortControl);
		expect(await writer.update(controlUpdate(sortControl, 'default'))).toBe(true);

		const trackControl = SETTINGS_CONTROLS.find((control) => control.id === 'emotes.track_usage')!;
		expect(trackControl.category).toBe('emotes');
		expect(trackControl.more).toBe(true);
		expect(matchingControls('track emote usage')).toContain(trackControl);
		expect(await writer.update(controlUpdate(trackControl, false))).toBe(true);

		expect(saved.emotes).toMatchObject({
			search_sort_order: 'default',
			track_usage: false
		});
		for (const category of ['emotes', 'all'] as const) {
			expect(resetSettingsPatch(category).emotes).toMatchObject(defaults);
		}
	});

	it('covers user preferences and the approved advanced network controls', () => {
		expect(matchingControls('sidebar')).toEqual([]);
		expect(resetSettingsPatch('app')).not.toHaveProperty('layout');
		expect(resetSettingsPatch('all')).not.toHaveProperty('layout');
		const paths = [...new Set(SETTINGS_CONTROLS.map((control) => control.path))].sort();
		const excludedPaths = new Set([
			// Retained in AppSettings for backwards-compatible saved configs after chat virtualization retired staged prepends.
			'chat.initial_history_rows'
		]);
		const expected = (
			[
				'appearance',
				'diagnostics',
				'chat',
				'notifications',
				'emotes',
				'translation',
				'network'
			] as const
		)
			.flatMap((section) =>
				Object.keys(DEFAULT_APP_SETTINGS[section]).map((key) => `${section}.${key}`)
			)
			.filter((path) => !excludedPaths.has(path))
			.concat([
				'providers.http_connect_timeout_secs',
				'providers.http_request_timeout_secs',
				'providers.stale_metadata_fallback'
			])
			.sort();
		expect(paths).toEqual(expected);
		expect(new Set(SETTINGS_CONTROLS.map((control) => control.id)).size).toBe(
			SETTINGS_CONTROLS.length
		);
	});

	it('assigns section groups to main-view controls outside Translation and keeps More options ungrouped', () => {
		for (const control of SETTINGS_CONTROLS) {
			if (control.more) {
				expect(control.group, control.id).toBeUndefined();
			} else if (control.category === 'translation') {
				expect(control.group, control.id).toBeUndefined();
			} else {
				expect(control.group, control.id).toBeTruthy();
			}
		}
	});

	it('searches collapsed controls, category names, info popovers, keywords, and option labels', () => {
		expect(matchingControls('cleanup').map((control) => control.id)).toContain(
			'chat.message_gc_interval_ms'
		);
		expect(matchingControls('wayland').map((control) => control.id)).toEqual([
			'chat.user_card_placement'
		]);
		expect(matchingControls('debounce').map((control) => control.id)).toEqual([
			'emotes.search_debounce_ms'
		]);
		expect(matchingControls('backoff').map((control) => control.id)).toEqual([
			'network.retry_base_secs',
			'network.retry_max_secs'
		]);
		expect(matchingControls('connector').map((control) => control.id)).toEqual([
			'translation.layout'
		]);
		expect(matchingControls('app theme').map((control) => control.id)).toEqual([
			'appearance.theme'
		]);
		expect(matchingControls('reduce motion').map((control) => control.id)).toEqual([
			'appearance.reduce_motion'
		]);
		expect(resetSettingsPatch('app').appearance?.reduce_motion).toBe('system');
		expect(resetSettingsPatch('all').appearance?.reduce_motion).toBe('system');
		expect(matchingControls('not-a-setting')).toEqual([]);
	});

	it.each(['', '0', '-1', '1.5', 'Infinity', '9007199254740992'])(
		'rejects invalid numeric input %j',
		(input) => {
			const control = SETTINGS_CONTROLS.find((item) => item.id === 'chat.message_limit')!;
			expect(validateControlInput(control, input).error).toBeDefined();
		}
	);

	it('enforces u32 bounds and accepts positive integer input', () => {
		const control = SETTINGS_CONTROLS.find((item) => item.id === 'emotes.inline_emote_px')!;
		expect(validateControlInput(control, '4294967296').error).toBeDefined();
		expect(validateControlInput(control, ' 32 ')).toEqual({ value: 32 });
	});

	it('validates locale syntax before formatting can throw', () => {
		const control = SETTINGS_CONTROLS.find((item) => item.kind === 'locale')!;
		expect(validateControlInput(control, ' en-GB ')).toEqual({ value: 'en-GB' });
		expect(validateControlInput(control, 'en_XX').error).toBeDefined();
		expect(validateControlInput(control, '').error).toBeDefined();
	});

	it('preserves provider ordering and other toggles when disabling one provider', () => {
		const settings = structuredClone(DEFAULT_APP_SETTINGS);
		settings.emotes.providers.reverse();
		const control = SETTINGS_CONTROLS.find((item) => item.provider === 'bttv')!;
		const next = applySettingsUpdate(settings, controlUpdate(control, false));
		expect(next.emotes.providers.map((provider) => provider.id)).toEqual([
			'seventv',
			'ffz',
			'bttv',
			'twitch'
		]);
		expect(next.emotes.providers.map((provider) => provider.enabled)).toEqual([
			true,
			true,
			false,
			true
		]);
	});

	it('resets only the selected category and preserves operational values on reset all', () => {
		const settings = structuredClone(DEFAULT_APP_SETTINGS);
		settings.appearance.theme = 'light';
		settings.diagnostics.capture_window_errors = false;
		settings.chat.message_limit = 900;
		settings.translation = {
			...settings.translation,
			enabled: true,
			target_language: 'rus',
			layout: 'connector'
		};
		settings.channel_cache.poll_interval_secs = 99;
		const chat = applySettingsPatch(settings, resetSettingsPatch('chat'));
		expect(chat.chat.message_limit).toBe(500);
		expect(chat.translation).toEqual(settings.translation);
		const translation = applySettingsPatch(settings, resetSettingsPatch('translation'));
		expect(translation.translation).toEqual(DEFAULT_APP_SETTINGS.translation);
		expect(translation.chat.message_limit).toBe(900);
		expect(chat.appearance.theme).toBe('light');
		expect(chat.diagnostics.capture_window_errors).toBe(false);
		const app = applySettingsPatch(settings, resetSettingsPatch('app'));
		expect(app.diagnostics.capture_window_errors).toBe(true);
		expect(app.chat.message_limit).toBe(900);
		const all = applySettingsPatch(settings, resetSettingsPatch('all'));
		expect(all.appearance.theme).toBe('dark');
		expect(all.translation).toEqual(DEFAULT_APP_SETTINGS.translation);
		expect(all.channel_cache.poll_interval_secs).toBe(99);
	});

	it('exposes deleted-message display, channel clear, and deleted-message translation controls with search, autosave, and reset', async () => {
		const deletedDisplay = SETTINGS_CONTROLS.find(
			(control) => control.id === 'chat.deleted_message_display'
		)!;
		const clearOnClear = SETTINGS_CONTROLS.find(
			(control) => control.id === 'chat.clear_chat_on_chat_cleared'
		)!;
		const translateDeleted = SETTINGS_CONTROLS.find(
			(control) => control.id === 'translation.translate_deleted_messages'
		)!;

		expect(deletedDisplay).toMatchObject({
			category: 'chat',
			group: 'Display',
			kind: 'select',
			options: [
				{ value: 'muted', label: 'Show muted' },
				{ value: 'marker', label: 'Show deleted marker' },
				{ value: 'remove', label: 'Completely remove' }
			]
		});
		expect(deletedDisplay.more ?? false).toBe(false);
		expect(clearOnClear).toMatchObject({
			category: 'chat',
			more: true,
			kind: 'toggle'
		});
		expect(translateDeleted).toMatchObject({
			category: 'translation',
			more: true,
			kind: 'toggle'
		});

		expect(matchingControls('tombstone')).toContain(deletedDisplay);
		expect(matchingControls('clear chat')).toContain(clearOnClear);
		expect(matchingControls('translate deleted')).toContain(translateDeleted);

		let saved = structuredClone(DEFAULT_APP_SETTINGS);
		const writer = new SettingsAutosave(
			async (settings) => {
				saved = structuredClone(settings);
				return true;
			},
			() => {}
		);
		writer.receive(saved);

		expect(await writer.update(controlUpdate(deletedDisplay, 'marker'))).toBe(true);
		expect(await writer.update(controlUpdate(clearOnClear, true))).toBe(true);
		expect(await writer.update(controlUpdate(translateDeleted, true))).toBe(true);
		expect(saved.chat.deleted_message_display).toBe('marker');
		expect(saved.chat.clear_chat_on_chat_cleared).toBe(true);
		expect(saved.translation.translate_deleted_messages).toBe(true);

		expect(resetSettingsPatch('chat').chat).toMatchObject({
			deleted_message_display: 'muted',
			clear_chat_on_chat_cleared: false
		});
		expect(resetSettingsPatch('translation').translation?.translate_deleted_messages).toBe(false);
	});

	it('exposes trim trailing whitespace toggle under Chat More options with search, autosave, and reset', async () => {
		const trimControl = SETTINGS_CONTROLS.find(
			(control) => control.id === 'chat.trim_trailing_whitespace'
		)!;

		expect(trimControl).toMatchObject({
			category: 'chat',
			more: true,
			kind: 'toggle',
			label: 'Trim trailing spaces on send'
		});
		expect(matchingControls('trailing space')).toContain(trimControl);
		expect(matchingControls('whitespace')).toContain(trimControl);

		let saved = structuredClone(DEFAULT_APP_SETTINGS);
		const writer = new SettingsAutosave(
			async (settings) => {
				saved = structuredClone(settings);
				return true;
			},
			() => {}
		);
		writer.receive(saved);

		expect(await writer.update(controlUpdate(trimControl, false))).toBe(true);
		expect(saved.chat.trim_trailing_whitespace).toBe(false);
		expect(resetSettingsPatch('chat').chat?.trim_trailing_whitespace).toBe(true);
	});

	it('exposes chat history persistence toggle in Chat history group with search, autosave, and reset', async () => {
		const persistenceControl = SETTINGS_CONTROLS.find(
			(control) => control.id === 'chat.history_persistence_enabled'
		)!;
		const limitControl = SETTINGS_CONTROLS.find((control) => control.id === 'chat.message_limit')!;
		const userCardControl = SETTINGS_CONTROLS.find(
			(control) => control.id === 'chat.user_card_close_on_unfocus'
		)!;

		expect(persistenceControl).toMatchObject({
			category: 'chat',
			group: 'Chat history',
			kind: 'toggle',
			label: 'Save chat history'
		});
		expect(persistenceControl.more ?? false).toBe(false);
		expect(limitControl.group).toBe('Chat history');
		expect(userCardControl.group).toBe('User-cards');
		expect(matchingControls('sqlite')).toContain(persistenceControl);
		expect(matchingControls('save chat history')).toContain(persistenceControl);

		let saved = structuredClone(DEFAULT_APP_SETTINGS);
		const writer = new SettingsAutosave(
			async (settings) => {
				saved = structuredClone(settings);
				return true;
			},
			() => {}
		);
		writer.receive(saved);

		expect(await writer.update(controlUpdate(persistenceControl, false))).toBe(true);
		expect(saved.chat.history_persistence_enabled).toBe(false);

		for (const category of ['chat', 'all'] as const) {
			expect(resetSettingsPatch(category).chat?.history_persistence_enabled).toBe(true);
		}
	});
});
