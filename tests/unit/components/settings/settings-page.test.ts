import { flushSync, mount, tick, unmount } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type {
	AppSettings,
	AuthPermissionsState,
	ChannelCache,
	ChannelStatus,
	ChatHistoryStats,
	ClearHistoryOutcome,
	DesktopNotificationStatus
} from '#lib/bindings.ts';
import { DEFAULT_APP_SETTINGS } from '#lib/settings.ts';

import type { DeliveryMode, StateUpdatePayload } from 'tauri-svelte-synced-store';
import { createSyncedStoreMock, MockChannel } from '../../../support/unit/synced-store-mock';

const native = vi.hoisted(() => ({
	mock: null as ReturnType<typeof createSyncedStoreMock> | null,
	writes: [] as AppSettings[],
	save: undefined as ((value: AppSettings, subscriberId?: string) => Promise<boolean>) | undefined,
	desktopPermission: vi.fn<(confirm: boolean) => Promise<DesktopNotificationStatus>>(),
	openNotificationSettings: vi.fn(),
	resolveGoLiveChannel: vi.fn<(provider: string, login: string) => Promise<ChannelStatus>>(),
	resetEmoteUsage: vi.fn<() => Promise<null>>(),
	getChatHistoryStats: vi.fn<() => Promise<ChatHistoryStats>>(),
	clearChannelChatHistory:
		vi.fn<(provider: string, broadcasterId: string) => Promise<ClearHistoryOutcome>>(),
	clearAllChatHistory: vi.fn<() => Promise<ClearHistoryOutcome>>(),
	startTokenUpgrade: vi.fn<() => Promise<null>>(),
	cancelTokenUpgrade: vi.fn<() => Promise<null>>(),
	restartTokenUpgrade: vi.fn<() => Promise<null>>(),
	confirmTokenUpgradeAccountSwitch: vi.fn<() => Promise<null>>(),
	dismissTokenUpgrade: vi.fn<() => Promise<null>>(),
	emit(value: AppSettings, excludeSubscriberId?: string) {
		this.mock!.emitSnapshot('app_settings', value, excludeSubscriberId);
	},
	emitChannels(value: ChannelCache) {
		this.mock!.emitSnapshot('channel_cache', value);
	},
	emitPermissions(value: AuthPermissionsState) {
		this.mock!.emitSnapshot('auth_permissions', value);
	}
}));

vi.mock('@tauri-apps/api/core', () => ({
	Channel: MockChannel,
	invoke: async (
		command: string,
		args: {
			name?: string;
			subscriberId?: string;
			mode?: DeliveryMode;
			channel?: MockChannel;
			sendConfirmation?: boolean;
			provider?: string;
			login?: string;
			broadcasterId?: string;
			state?: StateUpdatePayload<AppSettings>;
		}
	) => {
		if (!native.mock) {
			native.mock = createSyncedStoreMock();
			native.mock.updateHandler = async (update, helpers) => {
				const value = structuredClone(update.value as AppSettings);
				native.writes.push(value);
				const ok = await native.save!(value, update.subscriberId);
				if (!ok) {
					throw { code: 'persistenceFailed', message: 'save failed' };
				}
				return helpers.commit(value);
			};
		}
		if (command === 'desktop_notification_permission') {
			return native.desktopPermission(args.sendConfirmation === true);
		}
		if (command === 'open_desktop_notification_settings') return native.openNotificationSettings();
		if (command === 'resolve_go_live_channel') {
			return native.resolveGoLiveChannel(args.provider ?? 'twitch', args.login ?? '');
		}
		if (command === 'reset_emote_usage') {
			return native.resetEmoteUsage();
		}
		if (command === 'get_chat_history_stats') {
			return native.getChatHistoryStats();
		}
		if (command === 'clear_channel_chat_history') {
			return native.clearChannelChatHistory(args.provider ?? 'twitch', args.broadcasterId ?? '');
		}
		if (command === 'clear_all_chat_history') {
			return native.clearAllChatHistory();
		}
		if (command === 'start_token_upgrade') return native.startTokenUpgrade();
		if (command === 'cancel_token_upgrade') return native.cancelTokenUpgrade();
		if (command === 'restart_token_upgrade') return native.restartTokenUpgrade();
		if (command === 'confirm_token_upgrade_account_switch') {
			return native.confirmTokenUpgradeAccountSwitch();
		}
		if (command === 'dismiss_token_upgrade') return native.dismissTokenUpgrade();
		const result = await native.mock.invoke(command, args);
		if (result === undefined) throw new Error(`Unexpected command ${command}`);
		return result;
	}
}));

import SettingsPage from '#lib/components/settings/settings-page.svelte';
import SettingsStatus from '#lib/components/settings/settings-status.svelte';
import TranslationConfirmation from '#lib/components/settings/translation-confirmation.svelte';
import {
	ContentOverlayController,
	type AppOverlayPanel
} from '#lib/overlay/content-overlay.svelte.ts';
import { getNormalizedAppSettings, updateAppSettings } from '#lib/stores/settings.svelte.ts';
import { TranslationSession } from '#lib/translation/session.svelte.ts';
import SettingsOverlayFixture from '../../../support/unit/fixtures/settings-overlay.svelte';
import { EN_RU, fixture, local, settle } from '../../../support/unit/translation';

let component: ReturnType<typeof mount> | undefined;
let status: ReturnType<typeof mount> | undefined;
let confirmation: ReturnType<typeof mount> | undefined;
const sessions: TranslationSession[] = [];
let sequence = 0;

async function flushUi() {
	for (let pass = 0; pass < 3; pass++) {
		flushSync();
		await tick();
		await vi.advanceTimersByTimeAsync(1);
	}
}
function element<T extends HTMLElement = HTMLElement>(selector: string) {
	const found = document.querySelector<T>(selector);
	expect(found, selector).not.toBeNull();
	return found!;
}
async function click(selector: string) {
	element(selector).click();
	await flushUi();
}
async function search(value: string) {
	const input = element<HTMLInputElement>('[aria-label="Search settings"]');
	input.value = value;
	input.dispatchEvent(new Event('input', { bubbles: true }));
	await flushUi();
}
async function edit(selector: string, value: string, key = 'Enter') {
	const input = element<HTMLInputElement>(selector);
	input.value = value;
	input.dispatchEvent(new Event('input', { bubbles: true }));
	input.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true }));
	await flushUi();
	return input;
}
async function translationPage() {
	await unmount(component!);
	const f = fixture();
	const session = new TranslationSession(f.client);
	sessions.push(session);
	const target = document.createElement('div');
	document.body.append(target);
	component = mount(SettingsPage, { target, props: { translationSession: session } });
	confirmation = mount(TranslationConfirmation, { target, props: { session } });
	await flushUi();
	await click('[data-settings-category="translation"]');
	return { ...f, session };
}
async function chooseLanguage(value: string) {
	const select = element<HTMLSelectElement>('#setting-translation-target_language');
	select.value = value;
	select.dispatchEvent(new Event('change', { bubbles: true }));
	await flushUi();
}

beforeEach(async () => {
	vi.useFakeTimers();
	vi.spyOn(console, 'log').mockImplementation(() => {});
	vi.spyOn(console, 'warn').mockImplementation((...args) => {
		throw new Error(args.map(String).join(' '));
	});
	await flushUi();
	native.desktopPermission.mockReset().mockResolvedValue({
		permission: 'available',
		sound_disabled: false
	});
	native.openNotificationSettings.mockReset();
	native.resolveGoLiveChannel.mockReset();
	native.resetEmoteUsage.mockReset().mockResolvedValue(null);
	native.getChatHistoryStats.mockReset().mockResolvedValue({
		db_bytes: 0,
		wal_bytes: 0,
		total_bytes: 0,
		total_entries: 0,
		channels: []
	});
	native.clearChannelChatHistory.mockReset().mockResolvedValue({
		deleted_entries: 0,
		stats: {
			db_bytes: 0,
			wal_bytes: 0,
			total_bytes: 0,
			total_entries: 0,
			channels: []
		}
	});
	native.clearAllChatHistory.mockReset().mockResolvedValue({
		deleted_entries: 0,
		stats: {
			db_bytes: 0,
			wal_bytes: 0,
			total_bytes: 0,
			total_entries: 0,
			channels: []
		}
	});
	native.startTokenUpgrade.mockReset().mockResolvedValue(null);
	native.cancelTokenUpgrade.mockReset().mockResolvedValue(null);
	native.restartTokenUpgrade.mockReset().mockResolvedValue(null);
	native.confirmTokenUpgradeAccountSwitch.mockReset().mockResolvedValue(null);
	native.dismissTokenUpgrade.mockReset().mockResolvedValue(null);
	native.writes = [];
	native.save = async (value, subscriberId) => {
		native.emit(value, subscriberId);
		return true;
	};
	const baseline = structuredClone(DEFAULT_APP_SETTINGS);
	baseline.channel_cache.poll_interval_secs = 1000 + sequence++;
	native.emit(baseline);
	native.emitChannels({
		providers: {
			twitch: {
				channels: {
					maya: {
						broadcaster_id: '1',
						login: 'maya',
						display_name: 'Maya',
						profile_image_url: '',
						is_live: true,
						is_partner: false,
						is_followed: true,
						is_joined: false,
						is_watched: false,
						stream: null
					}
				},
				load_state: 'ready',
				last_refreshed_at: 1700000000000
			}
		}
	});
	await flushUi();
	const target = document.createElement('div');
	document.body.append(target);
	component = mount(SettingsPage, { target });
	status = mount(SettingsStatus, { target });
	await flushUi();
});

afterEach(async () => {
	if (component) await unmount(component);
	if (status) await unmount(status);
	if (confirmation) await unmount(confirmation);
	for (const session of sessions.splice(0)) await session.dispose();
	await flushUi();
	component = undefined;
	status = undefined;
	confirmation = undefined;
	document.body.replaceChildren();
	vi.restoreAllMocks();
	vi.useRealTimers();
});

describe('settings page', () => {
	it('omits the sidebar preference from App settings and search', async () => {
		await click('[aria-label="Settings categories"] button:last-child');
		expect(element('[data-settings-content]').textContent).not.toContain('Sidebar expanded');
		expect(document.querySelector('#setting-layout-sidebar_open')).toBeNull();
		await search('sidebar');
		expect(document.querySelectorAll('[data-setting-row]')).toHaveLength(0);
		expect(native.writes).toHaveLength(0);
	});

	it('sends a confirmation only after each successful explicit enable', async () => {
		const selector = '#setting-notifications-desktop_enabled';
		await click('#setting-chat-show_badges');
		expect(native.desktopPermission).not.toHaveBeenCalled();

		await click('[data-settings-category="notifications"]');
		native.save = async () => false;
		await click(selector);
		expect(native.desktopPermission).not.toHaveBeenCalled();
		expect(element(selector).ariaChecked).toBe('false');

		let finishSave!: (saved: boolean) => void;
		native.save = () => new Promise((resolve) => (finishSave = resolve));
		await click(selector);
		expect(native.desktopPermission).not.toHaveBeenCalled();
		finishSave(true);
		await flushUi();
		expect(native.desktopPermission.mock.calls).toEqual([[true]]);

		native.save = async () => true;
		await click(selector);
		await click(selector);
		expect(native.desktopPermission.mock.calls).toEqual([[true], [true]]);
	});

	it('keeps the preference on and shows Notification Settings when macOS blocks alerts', async () => {
		await click('[data-settings-category="notifications"]');
		const selector = '#setting-notifications-desktop_enabled';
		native.desktopPermission.mockResolvedValueOnce({
			permission: 'blocked',
			sound_disabled: false
		});
		await click(selector);
		expect(element(selector).ariaChecked).toBe('true');
		const row = element('[data-setting-row="notifications.desktop_enabled"]');
		expect(row.textContent).toContain('Allow notifications for Pepo');
		const openSettings = row.querySelector<HTMLButtonElement>('button:not([role="switch"])')!;
		expect(openSettings.textContent).toContain('Open Notification Settings');
		openSettings.click();
		await flushUi();
		expect(native.openNotificationSettings).toHaveBeenCalledOnce();

		native.desktopPermission.mockResolvedValueOnce({
			permission: 'quiet',
			sound_disabled: false
		});
		window.dispatchEvent(new Event('focus'));
		await flushUi();
		expect(row.textContent).toContain('Pepo can send to Notification Center');
		expect(native.desktopPermission.mock.calls).toEqual([[true], [false]]);
	});

	it('shows a macOS sound hint when sound is disabled in OS settings and saves sound toggles quietly', async () => {
		await click('[data-settings-category="notifications"]');
		const soundSelector = '#setting-notifications-sound_enabled';
		expect(element(soundSelector).ariaChecked).toBe('true');
		expect(element(soundSelector).hasAttribute('disabled')).toBe(false);

		// Editable while desktop notifications are off, without sending a confirmation notification.
		await click(soundSelector);
		expect(getNormalizedAppSettings().notifications.sound_enabled).toBe(false);
		await click(soundSelector);
		expect(getNormalizedAppSettings().notifications.sound_enabled).toBe(true);
		expect(native.desktopPermission).not.toHaveBeenCalled();

		native.desktopPermission.mockResolvedValue({
			permission: 'available',
			sound_disabled: true
		});
		await click('#setting-notifications-desktop_enabled');
		const desktopRow = element('[data-setting-row="notifications.desktop_enabled"]');
		const soundRow = element('[data-setting-row="notifications.sound_enabled"]');
		expect(desktopRow.textContent).toContain('Allow notification sounds for Pepo');
		expect(soundRow.textContent).toContain('Allow notification sounds for Pepo');
		const openFromSound = soundRow.querySelector<HTMLButtonElement>('button:not([role="switch"])')!;
		expect(openFromSound.textContent).toContain('Open Notification Settings');
		openFromSound.click();
		await flushUi();
		expect(native.openNotificationSettings).toHaveBeenCalledOnce();

		// Toggling sound off clears the sound hint immediately; toggling back on does not send a confirmation.
		const callsBeforeToggle = native.desktopPermission.mock.calls.length;
		await click(soundSelector);
		expect(desktopRow.textContent).not.toContain('Allow notification sounds for Pepo');
		expect(soundRow.textContent).not.toContain('Allow notification sounds for Pepo');
		await click(soundSelector);
		const newCalls = native.desktopPermission.mock.calls.slice(callsBeforeToggle);
		expect(newCalls.every(([confirm]) => confirm === false)).toBe(true);
		expect(soundRow.textContent).toContain('Allow notification sounds for Pepo');

		// Quiet alerts + disabled sound combines both instructions on the desktop alerts row.
		native.desktopPermission.mockResolvedValue({
			permission: 'quiet',
			sound_disabled: true
		});
		window.dispatchEvent(new Event('focus'));
		await flushUi();
		expect(desktopRow.textContent).toContain('Enable banners and notification sounds');

		// Re-enabling sound in macOS clears the hint on focus.
		native.desktopPermission.mockResolvedValue({
			permission: 'available',
			sound_disabled: false
		});
		window.dispatchEvent(new Event('focus'));
		await flushUi();
		expect(desktopRow.textContent).not.toContain('Open Notification Settings');
		expect(soundRow.textContent).not.toContain('Open Notification Settings');
	});

	it('shows a request error without instructions to repeat a failed permission request', async () => {
		await click('[data-settings-category="notifications"]');
		native.desktopPermission.mockRejectedValueOnce(
			'Could not request macOS notification permission.'
		);
		native.desktopPermission.mockResolvedValue({
			permission: 'permission_needed',
			sound_disabled: false
		});
		await click('#setting-notifications-desktop_enabled');
		window.dispatchEvent(new Event('focus'));
		await flushUi();
		const row = element('[data-setting-row="notifications.desktop_enabled"]');
		expect(row.textContent).toContain('Could not request macOS notification permission.');
		expect(row.textContent).not.toContain('off and back on');
	});

	it('only reads permission for an existing enabled preference', async () => {
		await click('[data-settings-category="notifications"]');
		const incoming = structuredClone(DEFAULT_APP_SETTINGS);
		incoming.notifications.desktop_enabled = true;
		incoming.channel_cache.poll_interval_secs = 1000 + sequence++;
		native.emit(incoming);
		await flushUi();
		expect(native.desktopPermission.mock.calls).toEqual([[false]]);
		expect(native.writes).toHaveLength(0);
	});

	it('discards a late authorization result after switch-off', async () => {
		await click('[data-settings-category="notifications"]');
		const selector = '#setting-notifications-desktop_enabled';
		let finishPermission!: (permission: DesktopNotificationStatus) => void;
		native.desktopPermission.mockImplementationOnce(
			() => new Promise((resolve) => (finishPermission = resolve))
		);
		await click(selector);
		await click(selector);
		finishPermission({ permission: 'blocked', sound_disabled: false });
		await flushUi();
		expect(element(selector).ariaChecked).toBe('false');
		expect(document.body.textContent).not.toContain('Open Notification Settings');
		expect(native.desktopPermission.mock.calls).toEqual([[true]]);
	});

	it('manages go-live channels with followed suggestions, Twitch lookup validation, and removal', async () => {
		await click('[data-settings-category="notifications"]');
		expect(element('#setting-notifications-go_live_enabled').ariaChecked).toBe('true');
		expect(element('[data-go-live-empty]').textContent?.trim()).toBe('No channels added yet.');

		// Picking a followed channel adds it immediately without hitting Twitch lookup.
		const input = element<HTMLInputElement>('[data-go-live-input]');
		input.dispatchEvent(new FocusEvent('focus'));
		await flushUi();
		await click('[data-go-live-suggestion="maya"]');
		expect(native.resolveGoLiveChannel).not.toHaveBeenCalled();
		expect(getNormalizedAppSettings().notifications.go_live_channels).toEqual([
			{ provider: 'twitch', login: 'maya' }
		]);
		expect(element('[data-go-live-channel="maya"]').textContent).toContain('Maya');

		// Duplicate entry shows an inline error.
		input.value = '@MAYA';
		input.dispatchEvent(new Event('input', { bubbles: true }));
		await click('[data-go-live-add]');
		expect(element('[data-go-live-error]').textContent).toContain(
			'already in your live alerts list'
		);

		// Invalid username syntax fails before hitting Twitch.
		input.value = 'bad name!';
		input.dispatchEvent(new Event('input', { bubbles: true }));
		await click('[data-go-live-add]');
		expect(element('[data-go-live-error]').textContent).toContain('valid Twitch username');
		expect(native.resolveGoLiveChannel).not.toHaveBeenCalled();

		// Nonexistent unfollowed channel surfaces the backend error.
		native.resolveGoLiveChannel.mockRejectedValueOnce('Channel "ghost" was not found on Twitch.');
		input.value = 'ghost';
		input.dispatchEvent(new Event('input', { bubbles: true }));
		await click('[data-go-live-add]');
		expect(native.resolveGoLiveChannel).toHaveBeenCalledWith('twitch', 'ghost');
		expect(element('[data-go-live-error]').textContent).toContain('not found on Twitch');

		// Valid unfollowed channel resolves via Twitch and enters the list.
		const resolved: ChannelStatus = {
			broadcaster_id: '99',
			login: 'watcher',
			display_name: 'Watcher',
			profile_image_url: '',
			is_live: false,
			is_partner: false,
			is_followed: false,
			is_joined: false,
			is_watched: true,
			stream: null
		};
		native.resolveGoLiveChannel.mockImplementationOnce(async () => {
			native.emitChannels({
				providers: {
					twitch: {
						channels: {
							maya: {
								broadcaster_id: '1',
								login: 'maya',
								display_name: 'Maya',
								profile_image_url: '',
								is_live: true,
								is_partner: false,
								is_followed: true,
								is_joined: false,
								is_watched: true,
								stream: null
							},
							watcher: resolved
						},
						load_state: 'ready',
						last_refreshed_at: 1700000000000
					}
				}
			});
			return resolved;
		});
		input.value = 'Watcher';
		input.dispatchEvent(new Event('input', { bubbles: true }));
		await click('[data-go-live-add]');
		expect(getNormalizedAppSettings().notifications.go_live_channels).toEqual([
			{ provider: 'twitch', login: 'maya' },
			{ provider: 'twitch', login: 'watcher' }
		]);
		expect(element('[data-go-live-channel="watcher"]').textContent).toContain('Watcher');
		expect(input.value).toBe('');

		// Removing a channel updates settings immediately.
		await click('[data-go-live-remove="maya"]');
		expect(getNormalizedAppSettings().notifications.go_live_channels).toEqual([
			{ provider: 'twitch', login: 'watcher' }
		]);
		expect(document.querySelector('[data-go-live-channel="maya"]')).toBeNull();
	});

	it('exposes the notice toggle in advanced Chat settings, saves opt-out, and finds it by search', async () => {
		expect(document.querySelector('#setting-chat-moderation_notices_enabled')).toBeNull();
		await click('[aria-controls="settings-more-chat"]');
		expect(element('#setting-chat-moderation_notices_enabled').getAttribute('aria-checked')).toBe(
			'true'
		);
		expect(document.body.textContent).toContain(
			'Show moderation events in chat when someone is timed out, banned, etc.'
		);
		await click('#setting-chat-moderation_notices_enabled');
		expect(getNormalizedAppSettings().chat.moderation_notices_enabled).toBe(false);
		await click('[aria-controls="settings-more-chat"]');
		await search('moderation notices');
		expect(element('#setting-chat-moderation_notices_enabled').getAttribute('aria-checked')).toBe(
			'false'
		);
		expect(native.writes.at(-1)?.chat.moderation_notices_enabled).toBe(false);
	});
	it('exposes chat send retry under More options and saves opt-out', async () => {
		const selector = '#setting-chat-retry_rejected_sends';
		expect(document.querySelector(selector)).toBeNull();
		await click('[aria-controls="settings-more-chat"]');
		expect(element(selector).ariaChecked).toBe('true');

		await click(selector);
		expect(element(selector).ariaChecked).toBe('false');
		expect(native.writes.at(-1)?.chat.retry_rejected_sends).toBe(false);
	});

	it('exposes trim trailing spaces under More options and saves opt-out', async () => {
		const selector = '#setting-chat-trim_trailing_whitespace';
		expect(document.querySelector(selector)).toBeNull();
		await click('[aria-controls="settings-more-chat"]');
		expect(element(selector).ariaChecked).toBe('true');

		await click(selector);
		expect(element(selector).ariaChecked).toBe('false');
		expect(native.writes.at(-1)?.chat.trim_trailing_whitespace).toBe(false);
	});

	it('shows three translation preferences and asks consent before downloading or enabling', async () => {
		const f = await translationPage();
		expect(
			Array.from(document.querySelectorAll('[data-setting-row]'), (row) =>
				row.getAttribute('data-setting-row')
			)
		).toEqual(['translation.enabled', 'translation.target_language', 'translation.layout']);
		expect(document.querySelector('[data-model-manager]')).toBeNull();
		expect(f.client.watchState).not.toHaveBeenCalled();
		await click('#setting-translation-enabled');
		expect(element('[role="alertdialog"]').textContent).toContain('Download translation support?');
		expect(element('[role="alertdialog"]').textContent).toContain('Download & enable');
		expect(element('[role="alertdialog"]').textContent?.replace(/\s+/g, ' ')).toContain(
			'Pepo needs a small language model to translate messages into English.'
		);
		expect(f.client.startInstall).not.toHaveBeenCalled();
		expect(getNormalizedAppSettings().translation.enabled).toBe(false);
		f.session.respond(false);
		await flushUi();
		expect(element('#setting-translation-enabled').getAttribute('aria-checked')).toBe('false');
		expect(f.client.startInstall).not.toHaveBeenCalled();
		await click('#setting-translation-enabled');
		f.session.respond(true);
		await flushUi();
		expect(document.querySelector('[data-translation-setup]')).not.toBeNull();
		expect(getNormalizedAppSettings().translation.enabled).toBe(false);
		await click('[aria-label="Settings categories"] button:first-child');
		f.finish();
		await flushUi();
		expect(getNormalizedAppSettings().translation.enabled).toBe(true);
		await click('[data-settings-category="translation"]');
		expect(element('#setting-translation-enabled').getAttribute('aria-checked')).toBe('true');
	});
	it('keeps the previous target on declined consent and saves a new target only after setup succeeds', async () => {
		const f = await translationPage();
		f.rows([local()]);
		await click('#setting-translation-enabled');
		expect(getNormalizedAppSettings().translation.enabled).toBe(true);
		await chooseLanguage('rus');
		expect(f.session.confirmation?.pair).toEqual(EN_RU);
		expect(element('[role="alertdialog"]').textContent?.replace(/\s+/g, ' ')).toContain(
			'Pepo needs a small language model to translate messages into Russian.'
		);
		expect(getNormalizedAppSettings().translation.target_language).toBe('eng');
		f.session.respond(false);
		await flushUi();
		expect(element<HTMLSelectElement>('#setting-translation-target_language').value).toBe('eng');
		await chooseLanguage('rus');
		f.session.respond(true);
		await flushUi();
		expect(getNormalizedAppSettings().translation.target_language).toBe('eng');
		f.finish();
		await flushUi();
		expect(getNormalizedAppSettings().translation.target_language).toBe('rus');
	});
	it.each([
		{ intent: 'enable', searching: false },
		{ intent: 'enable', searching: true },
		{ intent: 'language', searching: false },
		{ intent: 'language', searching: true }
	] as const)(
		'keeps quick installed-model checks quiet for $intent (search: $searching)',
		async ({ intent, searching }) => {
			const f = await translationPage();
			f.rows([local(), local(EN_RU)]);
			if (intent === 'language') await click('#setting-translation-enabled');
			if (searching) await search(intent === 'enable' ? 'translate chat' : 'translate into');
			for (let attempt = 0; attempt < 2; attempt++) {
				let finish!: (value: ReturnType<typeof f.state>) => void;
				f.client.status.mockImplementationOnce(() => new Promise((resolve) => (finish = resolve)));
				try {
					const previous = { ...getNormalizedAppSettings().translation };
					const nextLanguage = previous.target_language === 'eng' ? 'rus' : 'eng';
					if (intent === 'enable') element('#setting-translation-enabled').click();
					else {
						const select = element<HTMLSelectElement>('#setting-translation-target_language');
						select.value = nextLanguage;
						select.dispatchEvent(new Event('change', { bubbles: true }));
					}
					await settle();
					flushSync();
					const preparing = () =>
						Array.from(document.querySelectorAll('[role="status"]')).find(
							(node) => node.textContent?.trim() === 'Preparing translation…'
						);
					expect(preparing()).toBeUndefined();
					expect(getNormalizedAppSettings().translation).toEqual(previous);
					await vi.advanceTimersByTimeAsync(299);
					flushSync();
					expect(preparing()).toBeUndefined();
					finish(f.state());
					await flushUi();
					expect(getNormalizedAppSettings().translation).toEqual({
						...previous,
						...(intent === 'enable' ? { enabled: true } : { target_language: nextLanguage })
					});
					await vi.advanceTimersByTimeAsync(301);
					flushSync();
					expect(preparing()).toBeUndefined();
					if (intent === 'enable') await click('#setting-translation-enabled');
				} finally {
					finish(f.state());
					await flushUi();
				}
			}
			expect(f.client.planInstall).not.toHaveBeenCalled();
			expect(f.client.startInstall).not.toHaveBeenCalled();
		}
	);
	it('shows preparation after 300 ms without restarting on model updates and hides it on completion', async () => {
		const f = await translationPage();
		f.rows([local()]);
		await f.session.connect();
		await flushUi();
		let finish!: (value: ReturnType<typeof f.state>) => void;
		f.client.status.mockImplementationOnce(() => new Promise((resolve) => (finish = resolve)));
		try {
			element('#setting-translation-enabled').click();
			await settle();
			flushSync();
			await vi.advanceTimersByTimeAsync(200);
			f.emit({});
			flushSync();
			await vi.advanceTimersByTimeAsync(99);
			flushSync();
			expect(document.body.textContent).not.toContain('Preparing translation…');
			await vi.advanceTimersByTimeAsync(1);
			flushSync();
			expect(document.body.textContent).toContain('Preparing translation…');
			finish(f.state());
			await flushUi();
			expect(document.body.textContent).not.toContain('Preparing translation…');
			expect(getNormalizedAppSettings().translation.enabled).toBe(true);
		} finally {
			finish(f.state());
			await flushUi();
		}
	});
	it('clears a pending preparation timer when navigating away and starts a fresh delay on return', async () => {
		const f = await translationPage();
		f.rows([local()]);
		await f.session.connect();
		await flushUi();
		let finish!: (value: ReturnType<typeof f.state>) => void;
		f.client.status.mockImplementationOnce(() => new Promise((resolve) => (finish = resolve)));
		try {
			await click('#setting-translation-enabled');
			await vi.advanceTimersByTimeAsync(200);
			await click('[aria-label="Settings categories"] button:first-child');
			await vi.advanceTimersByTimeAsync(300);
			flushSync();
			expect(document.body.textContent).not.toContain('Preparing translation…');
			element('[data-settings-category="translation"]').click();
			flushSync();
			await vi.advanceTimersByTimeAsync(299);
			flushSync();
			expect(document.body.textContent).not.toContain('Preparing translation…');
			await vi.advanceTimersByTimeAsync(1);
			flushSync();
			expect(document.body.textContent).toContain('Preparing translation…');
			finish(f.state());
			await flushUi();
			expect(document.body.textContent).not.toContain('Preparing translation…');
		} finally {
			finish(f.state());
			await flushUi();
		}
	});
	it('cancels setup without enabling translation and selects a language without downloading while off', async () => {
		const f = await translationPage();
		await chooseLanguage('rus');
		expect(f.client.watchState).not.toHaveBeenCalled();
		expect(getNormalizedAppSettings().translation.target_language).toBe('rus');
		await click('#setting-translation-enabled');
		f.session.respond(true);
		await flushUi();
		await click('[data-translation-cancel]');
		expect(f.client.cancelInstall).toHaveBeenCalledTimes(1);
		f.finish({ code: 'cancelled', message: 'Cancelled' });
		await flushUi();
		expect(getNormalizedAppSettings().translation.enabled).toBe(false);
		expect(document.querySelector('[data-translation-setup-error]')).toBeNull();
	});
	it('applies the same download consent when enabling from search', async () => {
		const f = await translationPage();
		await search('translate chat');
		await click('#setting-translation-enabled');
		expect(f.session.confirmation?.action).toBe('install');
		expect(f.client.startInstall).not.toHaveBeenCalled();
		f.session.respond(false);
		await flushUi();
		expect(getNormalizedAppSettings().translation.enabled).toBe(false);
	});
	it('shows setup failures and prevents a late download completion from undoing a reset', async () => {
		const f = await translationPage();
		f.emit({ phase: 'unavailable' });
		await click('#setting-translation-enabled');
		expect(element('[data-translation-setup-error]').textContent).toContain(
			'Try again or open Advanced'
		);
		expect(getNormalizedAppSettings().translation.enabled).toBe(false);
		f.emit({ phase: 'ready' });
		await click('#setting-translation-enabled');
		f.session.respond(true);
		await flushUi();
		await click('[data-open-translation-models]');
		await click('[aria-label="Reset settings"] > button');
		[...document.querySelectorAll<HTMLButtonElement>('[role="alertdialog"] button')]
			.find((button) => button.textContent === 'Reset to defaults')!
			.click();
		await flushUi();
		f.finish();
		await flushUi();
		expect(getNormalizedAppSettings().translation.enabled).toBe(false);
		expect(f.client.cancelInstall).not.toHaveBeenCalled();
		expect(f.client.removeModel).not.toHaveBeenCalled();
	});
	it.each([true, false])(
		'opens Advanced at its heading on every visit and unwinds via overlay Back (translation session: %s)',
		async (withSession) => {
			await unmount(component!);
			const controller = new ContentOverlayController<AppOverlayPanel>();
			controller.open('settings');
			const f = withSession ? fixture() : undefined;
			const session = f ? new TranslationSession(f.client) : undefined;
			if (session) sessions.push(session);
			const target = document.createElement('div');
			document.body.append(target);
			component = mount(SettingsOverlayFixture, {
				target,
				props: { controller, translationSession: session }
			});
			if (session) confirmation = mount(TranslationConfirmation, { target, props: { session } });
			await flushUi();
			await click('[data-settings-category="translation"]');
			expect(document.querySelector('[data-overlay-back]')).toBeNull();
			for (let visit = 0; visit < 2; visit++) {
				await click('[data-open-translation-models]');
				expect(document.activeElement).toBe(element('#settings-category-title'));
				expect(document.activeElement?.textContent?.trim()).toBe('Advanced translation');
				expect(document.querySelector('#setting-translation-translate_history')).not.toBeNull();
				expect(document.querySelector('[data-translation-back]')).toBeNull();
				expect(element('[data-overlay-back]').getAttribute('aria-label')).toBe(
					'Back to Translation'
				);
				if (f) expect(f.client.watchState).toHaveBeenCalledTimes(1);
				else expect(document.querySelector('#translation-models')).toBeNull();
				await click('[data-overlay-back]');
				expect(document.activeElement?.hasAttribute('data-open-translation-models')).toBe(true);
				expect(document.querySelector('[data-overlay-back]')).toBeNull();
			}
		}
	);
	it('finds model management and saves translation preferences with independent reset and rollback', async () => {
		await unmount(component!);
		const controller = new ContentOverlayController<AppOverlayPanel>();
		controller.open('settings');
		const f = fixture();
		f.rows([local(), local(EN_RU)]);
		const session = new TranslationSession(f.client);
		sessions.push(session);
		const target = document.createElement('div');
		document.body.append(target);
		component = mount(SettingsOverlayFixture, {
			target,
			props: { controller, translationSession: session }
		});
		await flushUi();
		await search('models');
		await click('[data-open-translation-models]');
		await settle();
		await flushUi();
		expect(document.activeElement?.id).toBe('translation-models');
		expect(document.querySelector('#setting-translation-layout')).toBeNull();
		expect(
			Array.from(
				document.querySelectorAll('[data-setting-row]'),
				(row) => (row as HTMLElement).dataset.settingRow
			)
		).toEqual([
			'translation.translate_history',
			'translation.translate_deleted_messages',
			'translation.detection_policy',
			'translation.queue_policy',
			'translation.queue_capacity',
			'translation.max_in_flight'
		]);
		expect(f.client.watchState).toHaveBeenCalledTimes(1);
		expect(getNormalizedAppSettings().translation.enabled).toBe(false);
		expect(element('[data-overlay-back]').getAttribute('aria-label')).toBe('Back to Translation');
		await click('[data-overlay-back]');
		expect(document.activeElement?.hasAttribute('data-open-translation-models')).toBe(true);
		const layout = element<HTMLSelectElement>('#setting-translation-layout');
		layout.value = 'connector';
		layout.dispatchEvent(new Event('change', { bubbles: true }));
		await flushUi();
		await click('#setting-translation-enabled');
		const select = element<HTMLSelectElement>('#setting-translation-target_language');
		select.value = 'rus';
		select.dispatchEvent(new Event('change', { bubbles: true }));
		await flushUi();
		expect(getNormalizedAppSettings().translation).toEqual({
			...DEFAULT_APP_SETTINGS.translation,
			enabled: true,
			target_language: 'rus',
			layout: 'connector'
		});
		native.save = async () => false;
		await click('#setting-translation-enabled');
		expect(getNormalizedAppSettings().translation.enabled).toBe(true);
		native.save = async (value, subscriberId) => {
			native.emit(value, subscriberId);
			return true;
		};
		await updateAppSettings({ chat: { message_limit: 900 } });
		await flushUi();
		await click('[data-open-translation-models]');
		await click('[aria-label="Reset settings"] > button');
		[...document.querySelectorAll<HTMLButtonElement>('[role="alertdialog"] button')]
			.find((button) => button.textContent === 'Reset to defaults')!
			.click();
		await flushUi();
		expect(getNormalizedAppSettings().translation).toEqual(DEFAULT_APP_SETTINGS.translation);
		expect(getNormalizedAppSettings().chat.message_limit).toBe(900);
		expect(f.client.removeModel).not.toHaveBeenCalled();
		expect(f.client.cancelInstall).not.toHaveBeenCalled();
		await unmount(component!);
		component = undefined;
		await session.dispose();
	});
	it('renders titled main-view sections, keeps More options flat, moves Background activity to App, and toggles technical info popovers', async () => {
		expect(
			Array.from(
				document.querySelectorAll('[data-settings-section]'),
				(node) => (node as HTMLElement).dataset.settingsSection
			)
		).toEqual(['Display', 'Mentions', 'Chat history', 'User-cards']);
		expect(document.querySelector('[data-open-background-activity]')).toBeNull();

		// Clicking a setting's info icon toggles its technical details popover.
		expect(document.querySelector('[data-setting-info-popover="chat.message_limit"]')).toBeNull();
		await click('[data-setting-info-trigger="chat.message_limit"]');
		expect(
			element('[data-setting-info-popover="chat.message_limit"][data-state="open"]').textContent
		).toContain('normal cleanup target');
		await click('[data-setting-info-trigger="chat.message_limit"]');
		expect(
			document.querySelector('[data-setting-info-popover="chat.message_limit"][data-state="open"]')
		).toBeNull();

		await click('[data-settings-category="app"]');
		expect(
			Array.from(
				document.querySelectorAll('[data-settings-section]'),
				(node) => (node as HTMLElement).dataset.settingsSection
			)
		).toEqual(['Appearance', 'Diagnostics & activity', 'Account & permissions']);
		expect(element('[data-open-background-activity]').textContent?.trim()).toBe('View activity');
		await click('[aria-controls="settings-more-app"]');
		expect(element('#settings-more-app').querySelector('h3')).toBeNull();
	});

	it('starts with Chat essentials and searches editable collapsed controls and choice labels', async () => {
		expect(document.querySelectorAll('[data-setting-row]')).toHaveLength(11);
		expect(element('#setting-chat-highlight_mentions').ariaChecked).toBe('true');
		expect(document.querySelector('#setting-notifications-mention_alert_mode')).toBeNull();
		await search('only when pepo is unfocused');
		const alertMode = element<HTMLSelectElement>('#setting-notifications-mention_alert_mode');
		expect(alertMode.value).toBe('every_joined_chat');
		alertMode.value = 'only_when_unfocused';
		alertMode.dispatchEvent(new Event('change', { bubbles: true }));
		await flushUi();
		expect(getNormalizedAppSettings().notifications.mention_alert_mode).toBe('only_when_unfocused');
		await search('visible mention alerts');
		const visibleMentionsSelect = element<HTMLSelectElement>(
			'#setting-notifications-visible_mention_alert_mode'
		);
		expect(visibleMentionsSelect.value).toBe('off');
		visibleMentionsSelect.value = 'sound_only';
		visibleMentionsSelect.dispatchEvent(new Event('change', { bubbles: true }));
		await flushUi();
		expect(getNormalizedAppSettings().notifications.visible_mention_alert_mode).toBe('sound_only');
		expect(document.querySelector('[data-setting-row="translation.layout"]')).toBeNull();
		await search('connector');
		const select = element<HTMLSelectElement>('#setting-translation-layout');
		select.value = 'connector';
		select.dispatchEvent(new Event('change', { bubbles: true }));
		await flushUi();
		expect(getNormalizedAppSettings().translation.layout).toBe('connector');
		await search('no such setting');
		expect(document.body.textContent).toContain('No settings match');
		await click('[aria-label="Settings categories"] button:last-child');
		expect(element<HTMLInputElement>('[aria-label="Search settings"]').value).toBe('');
		expect(document.querySelectorAll('[data-setting-row]')).toHaveLength(3);
	});

	it('commits numeric input on Enter once and retains invalid edits without a save', async () => {
		await search('message history limit');
		const input = await edit('#setting-chat-message_limit', '900');
		input.dispatchEvent(new FocusEvent('blur'));
		await flushUi();
		expect(native.writes).toHaveLength(1);
		expect(getNormalizedAppSettings().chat.message_limit).toBe(900);
		await edit('#setting-chat-message_limit', '0');
		expect(element('[role="alert"]').textContent).toContain('Enter a whole number');
		expect(native.writes).toHaveLength(1);
		expect(getNormalizedAppSettings().chat.message_limit).toBe(900);
		await search('timestamp locale');
		await edit('#setting-chat-timestamp_locale', 'en_XX');
		expect(element('[role="alert"]').textContent).toContain('valid locale');
		expect(native.writes).toHaveLength(1);
	});

	it('saves valid field input on blur and supports theme choices', async () => {
		await search('timestamp locale');
		const input = element<HTMLInputElement>('#setting-chat-timestamp_locale');
		input.value = 'en-GB';
		input.dispatchEvent(new Event('input', { bubbles: true }));
		await flushUi();
		expect(native.writes).toHaveLength(0);
		input.dispatchEvent(new FocusEvent('blur'));
		await flushUi();
		expect(getNormalizedAppSettings().chat.timestamp_locale).toBe('en-GB');
		await search('app theme');
		const light = Array.from(
			document.querySelectorAll<HTMLButtonElement>('[data-setting-row="appearance.theme"] button')
		).find((button) => button.textContent === 'Light')!;
		light.click();
		await flushUi();
		expect(getNormalizedAppSettings().appearance.theme).toBe('light');
	});

	it('reorders providers without re-enabling disabled entries', async () => {
		await click('[data-settings-category="emotes"]');
		await click('#setting-emotes-providers-twitch');
		await click('[aria-controls="settings-more-emotes"]');
		await click('[aria-label="Move BTTV up"]');
		expect(getNormalizedAppSettings().emotes.providers.slice(0, 2)).toEqual([
			{ id: 'bttv', enabled: true },
			{ id: 'twitch', enabled: false }
		]);
		expect(element<HTMLButtonElement>('[aria-label="Move BTTV up"]').disabled).toBe(true);
	});

	it('switches emote sort order, gates turning off usage tracking behind confirmation without pre-sync, and resets usage history independently', async () => {
		await click('[data-settings-category="emotes"]');
		const sortSelect = element<HTMLSelectElement>('#setting-emotes-search_sort_order');
		expect(sortSelect.value).toBe('most_used');
		expect(sortSelect.disabled).toBe(false);
		sortSelect.value = 'default';
		sortSelect.dispatchEvent(new Event('change', { bubbles: true }));
		await flushUi();
		expect(getNormalizedAppSettings().emotes.search_sort_order).toBe('default');

		// Open More options and test Track emote usage confirmation without triggering sync first
		await click('[aria-controls="settings-more-emotes"]');
		native.writes = [];
		const trackToggle = element<HTMLButtonElement>('#setting-emotes-track_usage');
		expect(trackToggle.getAttribute('aria-checked')).toBe('true');
		trackToggle.click();
		await flushUi();
		expect(element('[data-disable-emote-usage-dialog]').textContent).toContain(
			'Turn off emote usage tracking?'
		);
		expect(native.writes).toHaveLength(0);
		expect(trackToggle.getAttribute('aria-checked')).toBe('true');

		const cancelDisable = Array.from(
			document.querySelectorAll<HTMLButtonElement>('[data-disable-emote-usage-dialog] button')
		).find((button) => button.textContent?.trim() === 'Cancel')!;
		cancelDisable.click();
		await flushUi();
		expect(native.writes).toHaveLength(0);
		expect(getNormalizedAppSettings().emotes.track_usage).toBe(true);
		expect(trackToggle.getAttribute('aria-checked')).toBe('true');

		// Confirm turning off tracking -> single write, disables sort select and reset button
		trackToggle.click();
		await flushUi();
		const confirmDisable = Array.from(
			document.querySelectorAll<HTMLButtonElement>('[data-disable-emote-usage-dialog] button')
		).find((button) => button.textContent?.trim() === 'Turn off & delete')!;
		confirmDisable.click();
		await flushUi();
		expect(native.writes).toHaveLength(1);
		expect(getNormalizedAppSettings().emotes.track_usage).toBe(false);
		expect(element<HTMLSelectElement>('#setting-emotes-search_sort_order').disabled).toBe(true);
		expect(element('[data-emote-sort-tracking-note]').textContent).toContain('default order');
		expect(element<HTMLButtonElement>('[data-reset-emote-usage]').disabled).toBe(true);

		// Turning tracking back on applies immediately with no confirmation dialog
		trackToggle.click();
		await flushUi();
		expect(document.querySelector('[data-disable-emote-usage-dialog]')).toBeNull();
		expect(getNormalizedAppSettings().emotes.track_usage).toBe(true);
		expect(element<HTMLSelectElement>('#setting-emotes-search_sort_order').disabled).toBe(false);
		expect(element<HTMLButtonElement>('[data-reset-emote-usage]').disabled).toBe(false);

		// Reset usage history confirms before invoking reset_emote_usage
		await click('[data-reset-emote-usage]');
		expect(element('[data-reset-emote-usage-dialog]').textContent).toContain(
			'Reset emote usage history?'
		);
		const cancelReset = Array.from(
			document.querySelectorAll<HTMLButtonElement>('[data-reset-emote-usage-dialog] button')
		).find((button) => button.textContent?.trim() === 'Cancel')!;
		cancelReset.click();
		await flushUi();
		expect(native.resetEmoteUsage).not.toHaveBeenCalled();

		await click('[data-reset-emote-usage]');
		const confirmReset = Array.from(
			document.querySelectorAll<HTMLButtonElement>('[data-reset-emote-usage-dialog] button')
		).find((button) => button.textContent?.trim() === 'Reset usage history')!;
		confirmReset.click();
		await flushUi();
		expect(native.resetEmoteUsage).toHaveBeenCalledTimes(1);
		expect(element('[data-reset-emote-usage-status]').textContent).toContain(
			'Emote usage history cleared.'
		);

		// Reset Emotes header button resets preferences without invoking reset_emote_usage again
		await click('[aria-label="Reset settings"] > button');
		const confirmPrefsReset = Array.from(
			document.querySelectorAll<HTMLButtonElement>('[role="alertdialog"] button')
		).find((button) => button.textContent?.trim() === 'Reset to defaults')!;
		confirmPrefsReset.click();
		await flushUi();
		expect(getNormalizedAppSettings().emotes.search_sort_order).toBe('most_used');
		expect(native.resetEmoteUsage).toHaveBeenCalledTimes(1);

		// Discoverable via Settings search
		await search('reset usage history');
		expect(element('[data-setting-action="reset-emote-usage"]')).not.toBeNull();
	});

	it('confirms and cancels section reset, then resets all visible preferences without touching operational settings', async () => {
		await updateAppSettings({ appearance: { theme: 'light' }, chat: { message_limit: 900 } });
		await flushUi();
		const hidden = getNormalizedAppSettings().channel_cache.poll_interval_secs;
		await click('[aria-label="Reset settings"] > button');
		expect(element('[role="alertdialog"]').textContent).toContain('Reset Chat settings?');
		const cancel = Array.from(
			document.querySelectorAll<HTMLButtonElement>('[role="alertdialog"] button')
		).find((button) => button.textContent === 'Cancel')!;
		cancel.click();
		await flushUi();
		expect(getNormalizedAppSettings().chat.message_limit).toBe(900);
		await click('[aria-label="Reset settings"] > button');
		const confirm = () =>
			Array.from(document.querySelectorAll<HTMLButtonElement>('[role="alertdialog"] button')).find(
				(button) => button.textContent === 'Reset to defaults'
			)!;
		confirm().click();
		await flushUi();
		expect(getNormalizedAppSettings().chat.message_limit).toBe(500);
		expect(getNormalizedAppSettings().appearance.theme).toBe('light');
		await click('[aria-label="More reset actions"]');
		await click('[role="menuitem"]');
		expect(element('[role="alertdialog"]').textContent).toContain('Reset all settings?');
		confirm().click();
		await flushUi();
		expect(getNormalizedAppSettings().appearance.theme).toBe('dark');
		expect(getNormalizedAppSettings().channel_cache.poll_interval_secs).toBe(hidden);
		expect(element('[data-settings-status]').getAttribute('aria-label')).toBe('Defaults restored');
		expect(element('[data-settings-status-label]').textContent?.trim()).toBe('Defaults restored');
	});

	it('restores failed changes, exposes status tooltips, clears failure on later success, and auto-collapses', async () => {
		expect(element('[data-settings-status-slot]').getAttribute('data-open')).toBe('false');
		expect(element('[data-settings-status]').getAttribute('tabindex')).toBe('-1');

		native.save = async () => false;
		await click('#setting-chat-show_badges');
		expect(element('[data-settings-status-slot]').getAttribute('data-open')).toBe('true');
		expect(element('[data-settings-status]').getAttribute('aria-label')).toContain('Save failed');
		expect(element('[data-settings-status-label]').textContent?.trim()).toBe('Save failed');
		expect(element('#setting-chat-show_badges').getAttribute('aria-checked')).toBe('true');
		element('[data-settings-status]').focus();
		await flushUi();
		expect(element('[data-settings-status-tooltip]').textContent).toContain(
			'Previous value restored'
		);
		native.save = async (value, subscriberId) => {
			native.emit(value, subscriberId);
			return true;
		};
		await click('#setting-chat-show_badges');
		expect(element('[data-settings-status]').getAttribute('aria-label')).toBe('Settings saved');
		expect(element('[data-settings-status-label]').textContent?.trim()).toBe('Saved');

		await vi.advanceTimersByTimeAsync(2180);
		await flushUi();
		expect(element('[data-settings-status-slot]').getAttribute('data-open')).toBe('false');
		expect(element('[data-settings-status]').getAttribute('tabindex')).toBe('-1');
	});

	it('defers Saving indicator by 300ms, holds working beat, and exposes saved value on return', async () => {
		let finish!: (saved: boolean) => void;
		native.save = () =>
			new Promise<boolean>((resolve) => {
				finish = resolve;
			});
		await click('#setting-chat-show_timestamps');
		// Fast saves stay quiet until 300ms spinner delay passes.
		expect(element('[data-settings-status-slot]').getAttribute('data-open')).toBe('false');

		await vi.advanceTimersByTimeAsync(300);
		await flushUi();
		expect(element('[data-settings-status-slot]').getAttribute('data-open')).toBe('true');
		expect(element('[data-settings-status]').getAttribute('aria-label')).toContain('Saving');
		expect(element('[data-settings-status-label]').textContent?.trim()).toBe('Saving…');

		await unmount(component!);
		component = undefined;
		finish(true);
		await flushUi();

		// Working beat (850ms) keeps Saving visible briefly before morphing to Saved.
		expect(element('[data-settings-status]').getAttribute('aria-label')).toContain('Saving');
		await vi.advanceTimersByTimeAsync(850);
		await flushUi();

		const target = document.createElement('div');
		document.body.append(target);
		component = mount(SettingsPage, { target });
		await flushUi();
		expect(element('#setting-chat-show_timestamps').getAttribute('aria-checked')).toBe('false');
		expect(element('[data-settings-status]').getAttribute('aria-label')).toBe('Settings saved');
	});

	it('edits, toggles All, keeps Open required, and restores background chat collection', async () => {
		await click('[aria-controls="settings-more-chat"]');
		expect(element('[data-background-collection-summary]').textContent?.trim()).toBe('All');

		await click('#setting-chat-background_collection');
		expect(element('[data-background-collection-option="all"]').getAttribute('aria-checked')).toBe(
			'true'
		);
		expect(element('[data-background-collection-option="open"]').getAttribute('aria-checked')).toBe(
			'true'
		);
		expect(
			element('[data-background-collection-option="open"]').getAttribute('aria-disabled')
		).toBe('true');
		for (const category of ['recent', 'live', 'offline']) {
			expect(
				element(`[data-background-collection-option="${category}"]`).getAttribute('aria-checked')
			).toBe('true');
		}

		// Clicking All when everything is checked unchecks optional categories and leaves Open.
		await click('[data-background-collection-option="all"]');
		expect(native.writes.at(-1)?.chat.background_collection).toEqual([]);
		expect(element('[data-background-collection-summary]').textContent?.trim()).toBe('Open only');
		expect(element('[data-background-collection-option="all"]').getAttribute('aria-checked')).toBe(
			'false'
		);
		expect(element('[data-background-collection-option="open"]').getAttribute('aria-checked')).toBe(
			'true'
		);

		// Selecting individual categories updates summary, keeps canonical priority order, and marks All mixed.
		await click('[data-background-collection-option="offline"]');
		expect(native.writes.at(-1)?.chat.background_collection).toEqual(['offline']);
		expect(element('[data-background-collection-summary]').textContent?.trim()).toBe(
			'Open, Offline'
		);
		expect(element('[data-background-collection-option="all"]').getAttribute('aria-checked')).toBe(
			'mixed'
		);

		await click('[data-background-collection-option="recent"]');
		expect(native.writes.at(-1)?.chat.background_collection).toEqual(['recent', 'offline']);
		expect(element('[data-background-collection-summary]').textContent?.trim()).toBe(
			'Open, Recent, Offline'
		);

		// Clicking All from a partial selection selects every category again.
		await click('[data-background-collection-option="all"]');
		expect(native.writes.at(-1)?.chat.background_collection).toEqual(['recent', 'live', 'offline']);
		expect(element('[data-background-collection-summary]').textContent?.trim()).toBe('All');

		// Restoring a saved subset updates the rendered trigger and menu state.
		const saved = structuredClone(DEFAULT_APP_SETTINGS);
		saved.chat.background_collection = ['live'];
		native.emit(saved);
		await flushUi();
		expect(element('[data-background-collection-summary]').textContent?.trim()).toBe('Open, Live');
		expect(element('[data-background-collection-option="live"]').getAttribute('aria-checked')).toBe(
			'true'
		);
		expect(
			element('[data-background-collection-option="recent"]').getAttribute('aria-checked')
		).toBe('false');
		expect(
			element('[data-background-collection-option="offline"]').getAttribute('aria-checked')
		).toBe('false');
	});

	it('renders account permissions in App settings and finds it via Settings search', async () => {
		native.emitPermissions({
			account_user_id: '42',
			account_login: 'jerod',
			scope_status: 'update_available',
			desired_scopes: ['user:read:chat', 'moderator:manage:banned_users'],
			granted_scopes: ['user:read:chat'],
			missing_scopes: ['moderator:manage:banned_users'],
			extra_scopes: [],
			upgrade: { kind: 'idle' }
		});
		await flushUi();

		await click('[data-settings-category="app"]');
		expect(
			document.querySelector('[data-settings-section="Account & permissions"]')
		).not.toBeNull();
		expect(
			document.querySelector('[data-permissions-status="update_available"]')?.textContent?.trim()
		).toBe('Update available');

		await search('permissions');
		expect(document.querySelector('[data-setting-action="account-permissions"]')).not.toBeNull();
	});

	it('displays chat history stats, supports refresh/error retry, per-channel clear, clear all, persistence-off usability, and search', async () => {
		const initialStats: ChatHistoryStats = {
			db_bytes: 2 * 1024 * 1024,
			wal_bytes: 512 * 1024,
			total_bytes: 2_621_440,
			total_entries: 1500,
			channels: [
				{
					provider: 'twitch',
					broadcaster_id: '1',
					login: 'maya',
					display_name: 'Maya',
					entry_count: 900
				},
				{
					provider: 'twitch',
					broadcaster_id: '2',
					login: 'shaka',
					display_name: '釈迦',
					entry_count: 300
				},
				{
					provider: 'twitch',
					broadcaster_id: '3',
					login: 'alpha',
					display_name: 'Alpha',
					entry_count: 100
				},
				{
					provider: 'twitch',
					broadcaster_id: '4',
					login: 'beta',
					display_name: 'Beta',
					entry_count: 80
				},
				{
					provider: 'twitch',
					broadcaster_id: '5',
					login: 'gamma',
					display_name: 'Gamma',
					entry_count: 70
				},
				{
					provider: 'twitch',
					broadcaster_id: '6',
					login: 'delta',
					display_name: 'Delta',
					entry_count: 50
				}
			]
		};

		// Refresh loads populated stats.
		native.getChatHistoryStats.mockResolvedValueOnce(initialStats);
		await click('[data-chat-history-refresh]');
		expect(element('[data-chat-history-summary]').textContent?.trim()).toBe(
			'2.5 MB on disk · 1,500 messages across 6 channels'
		);
		expect(element<HTMLButtonElement>('[data-chat-history-clear-all]').disabled).toBe(false);
		expect(document.querySelector('[data-chat-history-channels-panel]')).toBeNull();

		// Expand channels breakdown and filter by localized login.
		await click('[data-chat-history-channels-toggle]');
		expect(document.querySelectorAll('[data-chat-history-channel-row]')).toHaveLength(6);
		const filter = element<HTMLInputElement>('[data-chat-history-channel-filter]');
		filter.value = 'shaka';
		filter.dispatchEvent(new Event('input', { bubbles: true }));
		await flushUi();
		expect(document.querySelectorAll('[data-chat-history-channel-row]')).toHaveLength(1);
		expect(element('[data-chat-history-channel-row="2"]').textContent).toContain('釈迦');
		expect(element('[data-chat-history-channel-row="2"]').textContent).toContain('shaka');

		// Toggle Save chat history off: shows Paused badge, refreshes stats, keeps clear controls enabled.
		native.getChatHistoryStats.mockResolvedValueOnce(initialStats);
		await click('#setting-chat-history_persistence_enabled');
		expect(getNormalizedAppSettings().chat.history_persistence_enabled).toBe(false);
		expect(element('[data-chat-history-paused]').textContent?.trim()).toBe('Paused');
		expect(element<HTMLButtonElement>('[data-chat-history-clear-all]').disabled).toBe(false);

		// Per-channel clear confirmation: cancel does nothing, confirm deletes channel and updates stats.
		await click('[data-chat-history-clear-channel="2"]');
		expect(element('[data-chat-history-confirm-dialog]').textContent).toContain(
			'Clear history for 釈迦?'
		);
		[...document.querySelectorAll<HTMLButtonElement>('[data-chat-history-confirm-dialog] button')]
			.find((button) => button.textContent?.trim() === 'Cancel')!
			.click();
		await flushUi();
		expect(native.clearChannelChatHistory).not.toHaveBeenCalled();

		const afterChannelClear: ChatHistoryStats = {
			db_bytes: 1_500_000,
			wal_bytes: 0,
			total_bytes: 1_500_000,
			total_entries: 1200,
			channels: initialStats.channels.filter((c) => c.broadcaster_id !== '2')
		};
		native.clearChannelChatHistory.mockResolvedValueOnce({
			deleted_entries: 300,
			stats: afterChannelClear
		});
		await click('[data-chat-history-clear-channel="2"]');
		await click('[data-chat-history-confirm-action]');
		expect(native.clearChannelChatHistory).toHaveBeenCalledWith('twitch', '2');
		expect(element('[data-chat-history-status]').textContent?.trim()).toBe(
			'Cleared 300 messages from 釈迦.'
		);
		expect(element('[data-chat-history-summary]').textContent?.trim()).toContain(
			'1,200 messages across 5 channels'
		);

		// Clear all confirmation empties stats and disables Clear all.
		native.clearAllChatHistory.mockResolvedValueOnce({
			deleted_entries: 1200,
			stats: {
				db_bytes: 0,
				wal_bytes: 0,
				total_bytes: 0,
				total_entries: 0,
				channels: []
			}
		});
		await click('[data-chat-history-clear-all]');
		expect(element('[data-chat-history-confirm-dialog]').textContent).toContain(
			'Clear all chat history?'
		);
		await click('[data-chat-history-confirm-action]');
		expect(native.clearAllChatHistory).toHaveBeenCalledTimes(1);
		expect(element('[data-chat-history-status]').textContent?.trim()).toBe(
			'Cleared 1,200 messages across all channels.'
		);
		expect(element('[data-chat-history-summary]').textContent?.trim()).toBe(
			'0 B on disk · No saved messages yet.'
		);
		expect(element<HTMLButtonElement>('[data-chat-history-clear-all]').disabled).toBe(true);
		expect(document.querySelector('[data-chat-history-channels-toggle]')).toBeNull();

		// Search surfaces the storage component in Settings search results.
		await search('sqlite');
		expect(
			document.querySelector('[data-setting-row="chat.history_persistence_enabled"]')
		).not.toBeNull();
		expect(document.querySelector('[data-setting-action="chat-history-storage"]')).not.toBeNull();

		// Error state on initial load offers Retry and recovers.
		await unmount(component!);
		native.getChatHistoryStats.mockRejectedValueOnce('Chat history database is unavailable.');
		const target = document.createElement('div');
		document.body.append(target);
		component = mount(SettingsPage, { target });
		await flushUi();
		expect(element('[data-chat-history-error]').textContent?.trim()).toBe(
			'Chat history database is unavailable.'
		);
		native.getChatHistoryStats.mockResolvedValueOnce({
			db_bytes: 4096,
			wal_bytes: 0,
			total_bytes: 4096,
			total_entries: 2,
			channels: [
				{
					provider: 'twitch',
					broadcaster_id: '1',
					login: 'maya',
					display_name: 'Maya',
					entry_count: 2
				}
			]
		});
		await click('[data-chat-history-retry]');
		expect(element('[data-chat-history-summary]').textContent?.trim()).toBe(
			'4 KB on disk · 2 messages across 1 channel'
		);
	});
});
