/* eslint-disable @typescript-eslint/no-explicit-any, svelte/prefer-svelte-reactivity */
import { mockNavigation } from '../../mock-navigation.svelte.ts';
export const params = new URLSearchParams(location.search);
export const page = $state({
	url: new URL('/app/chat/twitch/maya', location.origin),
	params: { provider: 'twitch', id: 'maya' } as Record<string, string>,
	state: {} as App.PageState
});
export const resolve = (value: string) => (value.startsWith('/') ? value : '/' + value);
export const { goto, afterNavigate } = mockNavigation(page, (value) => {
	page.url = new URL(value, location.origin);
	page.params = value.includes('/chat/') ? { provider: 'twitch', id: 'maya' } : {};
	page.state = {};
});
export const native: any = (window.networkFixture = {
	listeners: new Map(),
	retries: [],
	logs: [],
	snapshot: { revision: 0, issues: [] },
	networkListeners: 0,
	snapshots: 0
});
window.__TAURI_INTERNALS__ = {};
const sharedStores = new Map<string, SyncedState>();

export class SyncedState {
	readonly name: string;
	readonly mode = 'delta' as const;
	readonly conflictPolicy = 'backend-wins' as const;
	obj: any = $state({});
	ready = $state(true);
	revision: number | undefined = $state(1);
	initialized = Promise.resolve();
	released = false;
	constructor(key: string, fallback: any) {
		this.name = key;
		this.obj =
			key === 'auth_state'
				? {
						phase: 'authorized',
						device_code: '',
						verification_uri: '',
						token: { user_id: '2', login: 'jerod', profile_image_url: '' }
					}
				: key === 'channel_cache'
					? {
							providers: {
								twitch: {
									channels: {
										maya: {
											broadcaster_id: '1',
											login: 'maya',
											display_name: 'Maya',
											profile_image_url: '',
											is_live: false,
											is_partner: false,
											is_followed: true,
											is_joined: true,
											is_watched: false,
											stream: null
										}
									},
									load_state: 'ready',
									last_refreshed_at: 1700000000000
								}
							}
						}
					: structuredClone(fallback ?? {});
	}
	async sync() {
		this.revision = (this.revision ?? 0) + 1;
		return { status: 'synced' as const, revision: this.revision };
	}
	resync() {
		return Promise.resolve();
	}
	close() {
		return Promise.resolve();
	}
	release() {
		this.released = true;
		return Promise.resolve();
	}
}

export function acquireSyncedState(key: string, fallback?: any) {
	let store = sharedStores.get(key);
	if (!store) {
		store = new SyncedState(key, fallback);
		sharedStores.set(key, store);
	}
	return store;
}

export const useSyncedState = acquireSyncedState;

export async function closeAllSyncedStates() {
	sharedStores.clear();
}

export function acquireSyncedMap(key: string) {
	return {
		name: key,
		mode: 'onDemand' as const,
		ready: true,
		revision: 1,
		initialized: Promise.resolve(),
		released: false,
		get: () => undefined,
		resolveAlias: () => null,
		getByAlias: () => undefined,
		prefetch: () => {},
		release: () => Promise.resolve()
	};
}

export const useSyncedMap = acquireSyncedMap;
export async function closeAllSyncedMaps() {}
export const commands = {
	getNetworkStatus: () => {
		native.snapshots++;
		return native.snapshots === 1
			? new Promise((resolveStatus) => {
					native.initial = resolveStatus;
				})
			: Promise.resolve(native.snapshot);
	},
	retryNetworkOperation: async (id: string) => {
		native.retries.push(id);
	},
	getChatEngineStatus: async () => ({
		status: 'ok',
		data: {
			connected: true,
			joined: 1,
			eligible: 1,
			lingering: 0,
			pending: 0,
			limited: 0,
			failures: []
		}
	}),
	logout: async () => ({ status: 'ok' }),
	markSessionNotificationsRead: async () => ({ status: 'ok', data: null }),
	clearSessionNotifications: async () => ({ status: 'ok', data: null }),
	takePendingNotificationChannel: async () => null,
	openUserCard: async () => ({ status: 'ok', data: null }),
	startTokenUpgrade: async () => ({ status: 'ok', data: null }),
	cancelTokenUpgrade: async () => ({ status: 'ok', data: null }),
	restartTokenUpgrade: async () => ({ status: 'ok', data: null }),
	confirmTokenUpgradeAccountSwitch: async () => ({ status: 'ok', data: null }),
	dismissTokenUpgrade: async () => ({ status: 'ok', data: null })
};
export async function listen(name: string, callback: (event: any) => void) {
	native.listeners.set(name, callback);
	if (name === 'network_status') native.networkListeners++;
	return () => {
		native.listeners.delete(name);
		if (name === 'network_status') native.networkListeners--;
	};
}
export async function invoke(command: string) {
	if (command === 'plugin:inbound|captured_errors') return [];
	if (command === 'plugin:inbound|capabilities') return { has_config: false };
	return null;
}
export const error = async (message: string, options?: unknown) => {
	native.logs.push({ message, options });
};
export const warn = async () => {};
export const info = async () => {};
export const debug = async () => {};
export const trace = async () => {};
export default { info, warn, error, debug, trace };
