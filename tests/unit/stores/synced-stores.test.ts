import { flushSync, tick } from 'svelte';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { AppSettings, AuthState, ChannelCache } from '#lib/bindings.ts';
import { DEFAULT_APP_SETTINGS } from '#lib/settings.ts';
import { createSyncedStoreMock, MockChannel } from '../../support/unit/synced-store-mock';

const harness = vi.hoisted(() => ({
	mock: null as ReturnType<typeof createSyncedStoreMock> | null,
	capturedErrors: [] as { error: unknown; options?: { source?: string; title?: string } }[]
}));

vi.mock('@tauri-apps/api/core', () => ({
	Channel: MockChannel,
	invoke: async (command: string, args: Record<string, unknown>) => {
		const result = await harness.mock!.invoke(command, args);
		if (result === undefined) throw new Error(`Unexpected command ${command}`);
		return result;
	}
}));

vi.mock('#lib/errors/controller.ts', () => ({
	appErrors: {
		capture(error: unknown, options?: { source?: string; title?: string }) {
			harness.capturedErrors.push({ error, options });
		}
	}
}));

async function flushEffects() {
	flushSync();
	await tick();
	flushSync();
}

describe('shared synced stores', () => {
	beforeEach(async () => {
		if (harness.mock) {
			const { closeAllSyncedStates } = await import('tauri-svelte-synced-store');
			await closeAllSyncedStates();
		}
		vi.resetModules();
		harness.mock = createSyncedStoreMock();
		harness.capturedErrors = [];
	});

	it('subscribes authState and channelCache once in delta mode and unsubscribes on release', async () => {
		const { authState, DEFAULT_AUTH_STATE } = await import('#lib/stores/auth.svelte.ts');
		const { channelCache, DEFAULT_CHANNEL_CACHE } =
			await import('#lib/stores/channel-cache.svelte.ts');

		expect(harness.mock!.subscribeCalls.map((call) => [call.name, call.mode])).toEqual([
			['auth_state', 'delta'],
			['channel_cache', 'delta']
		]);
		expect(authState.ready).toBe(false);
		expect(authState.obj).toEqual(DEFAULT_AUTH_STATE);
		expect(channelCache.ready).toBe(false);
		expect(channelCache.obj).toEqual(DEFAULT_CHANNEL_CACHE);

		const nextAuth: AuthState = {
			phase: 'authorized',
			device_code: '',
			verification_uri: '',
			token: {
				access_token: 'access',
				client_id: 'client',
				login: 'viewer',
				user_id: '42',
				refresh_token: 'refresh',
				expires_in: 3600,
				profile_image_url: '',
				scopes: null
			}
		};
		const nextCache: ChannelCache = {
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
		};

		harness.mock!.emitSnapshot('auth_state', nextAuth);
		harness.mock!.emitSnapshot('channel_cache', nextCache);
		await Promise.all([authState.initialized, channelCache.initialized]);

		expect(authState.ready).toBe(true);
		expect(authState.obj).toEqual(nextAuth);
		expect(channelCache.ready).toBe(true);
		expect(channelCache.obj).toEqual(nextCache);

		// Delta updates mutate channelCache in-place.
		harness.mock!.emitDelta('channel_cache', [
			{ op: 'replace', path: '/providers/twitch/channels/maya/is_live', value: false }
		]);
		expect(channelCache.obj.providers.twitch.channels.maya.is_live).toBe(false);

		await Promise.all([authState.release(), channelCache.release()]);
		expect(harness.mock!.unsubscribeCalls).toEqual([
			{ name: 'auth_state', subscriberId: 'sub-1' },
			{ name: 'channel_cache', subscriberId: 'sub-2' }
		]);
		expect(harness.capturedErrors).toEqual([]);
	});

	it('captures initial subscription rejections via appErrors without unhandled rejections', async () => {
		const syncError = { code: 'unknownKey', message: 'missing store key' };
		harness.mock!.subscribeError = syncError;

		const { authState } = await import('#lib/stores/auth.svelte.ts');
		const { channelCache } = await import('#lib/stores/channel-cache.svelte.ts');
		const { appSettings } = await import('#lib/stores/settings.svelte.ts');

		await expect(authState.initialized).rejects.toEqual(syncError);
		await expect(channelCache.initialized).rejects.toEqual(syncError);
		await expect(appSettings.initialized).rejects.toEqual(syncError);
		await tick();

		expect(authState.ready).toBe(false);
		expect(channelCache.ready).toBe(false);
		expect(appSettings.ready).toBe(false);
		expect(harness.capturedErrors.map((entry) => entry.options?.source)).toEqual([
			'synced-store.auth_state',
			'synced-store.channel_cache',
			'synced-store.app_settings'
		]);
	});

	it('saves settings via delta, retries once on non-overlapping stale, adopts backend on conflict, and rolls back race-safely on error', async () => {
		const { appSettings, settingsState, updateAppSettings } =
			await import('#lib/stores/settings.svelte.ts');

		const initial = structuredClone(DEFAULT_APP_SETTINGS);
		harness.mock!.emitSnapshot('app_settings', initial);
		await appSettings.initialized;
		await flushEffects();

		expect(settingsState.ready).toBe(true);
		expect(await updateAppSettings({ appearance: { theme: 'light' } })).toBe(true);
		await flushEffects();

		expect(harness.mock!.updateCalls).toHaveLength(1);
		expect(harness.mock!.updateCalls[0].subscriberId).toBe('sub-1');
		expect(harness.mock!.updateCalls[0].payload.kind).toBe('delta');
		expect(settingsState).toMatchObject({ saving: false, result: 'saved' });
		expect(settingsState.value.appearance.theme).toBe('light');
		expect(appSettings.obj.appearance.theme).toBe('light');

		// Non-overlapping stale merges remote edit and succeeds on automatic single retry.
		const remoteNonOverlap: AppSettings = JSON.parse(JSON.stringify(settingsState.value));
		remoteNonOverlap.chat.message_limit = 650;
		let attempts = 0;
		harness.mock!.updateHandler = (_update, helpers) => {
			attempts += 1;
			if (attempts === 1) return helpers.stale(remoteNonOverlap);
			return helpers.commit();
		};
		expect(await updateAppSettings({ chat: { show_badges: false } })).toBe(true);
		await flushEffects();
		expect(attempts).toBe(2);
		expect(settingsState.value.chat.show_badges).toBe(false);
		expect(settingsState.value.chat.message_limit).toBe(650);
		expect(appSettings.obj.chat.message_limit).toBe(650);

		// Overlapping stale triggers backend-wins conflict and reports error without clobbering remote value.
		const remoteConflict: AppSettings = JSON.parse(JSON.stringify(settingsState.value));
		remoteConflict.appearance.theme = 'system';
		harness.mock!.updateHandler = (_update, helpers) => helpers.stale(remoteConflict);
		expect(await updateAppSettings({ appearance: { theme: 'dark' } })).toBe(false);
		await flushEffects();
		expect(settingsState).toMatchObject({ saving: false, result: 'error' });
		expect(settingsState.value.appearance.theme).toBe('system');
		expect(appSettings.obj.appearance.theme).toBe('system');

		// Hard SyncError rejection rolls back both settingsState.value and appSettings.obj when no external update intervened.
		harness.mock!.updateHandler = async () => {
			throw { code: 'persistenceFailed', message: 'disk full' };
		};
		expect(await updateAppSettings({ appearance: { theme: 'dark' } })).toBe(false);
		await flushEffects();
		expect(settingsState).toMatchObject({ saving: false, result: 'error' });
		expect(settingsState.value.appearance.theme).toBe('system');
		expect(appSettings.obj.appearance.theme).toBe('system');

		// A newer external snapshot arriving while a failing save is in flight is not overwritten on rollback.
		let rejectSave!: (error: unknown) => void;
		harness.mock!.updateHandler = () =>
			new Promise((_resolve, reject) => {
				rejectSave = reject;
			});
		const failing = updateAppSettings({ chat: { show_badges: true } });
		await flushEffects();

		const external: AppSettings = JSON.parse(JSON.stringify(settingsState.value));
		external.chat.show_badges = false;
		external.chat.message_limit = 777;
		harness.mock!.emitSnapshot('app_settings', external);
		await flushEffects();

		rejectSave({ code: 'persistenceFailed', message: 'disk full' });
		expect(await failing).toBe(false);
		await flushEffects();

		expect(appSettings.obj.chat.message_limit).toBe(777);
		expect(settingsState.value.chat.message_limit).toBe(777);
		expect(settingsState.value.chat.show_badges).toBe(false);

		await appSettings.release();
		expect(harness.mock!.unsubscribeCalls).toEqual([
			{ name: 'app_settings', subscriberId: 'sub-1' }
		]);
	});
});
