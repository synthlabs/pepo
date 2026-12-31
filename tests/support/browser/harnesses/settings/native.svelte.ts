/* eslint-disable @typescript-eslint/no-explicit-any, svelte/prefer-svelte-reactivity */
import { mockNavigation } from '../../mock-navigation.svelte.ts';
const params = new URLSearchParams(location.search);
if (!sessionStorage.getItem('sidebar-check-started')) {
	if (params.has('open')) {
		localStorage.setItem('sidebar:state', String(params.get('open') !== 'false'));
	} else {
		localStorage.removeItem('sidebar:state');
	}
	sessionStorage.setItem('sidebar-check-started', 'true');
}

export const page = $state({
	url: new URL(location.href),
	params: (location.pathname.includes('/chat/')
		? { provider: 'twitch', id: location.pathname.split('/').at(-1) || 'maya' }
		: {}) as Record<string, string>,
	state: {} as App.PageState
});
export const resolve = (value: string) => (value.startsWith('/') ? value : '/' + value);
export const { goto, afterNavigate } = mockNavigation(page, (value) => {
	history.pushState({}, '', value);
	page.url = new URL(value, location.origin);
	page.params = value.includes('/chat/')
		? { provider: 'twitch', id: value.split('?')[0].split('/').at(-1) || 'maya' }
		: {};
	page.state = {};
});

document.addEventListener('click', (event) => {
	const anchor = event.target instanceof Element ? event.target.closest('a[href]') : null;
	if (
		!anchor ||
		event.defaultPrevented ||
		event.button !== 0 ||
		event.ctrlKey ||
		event.metaKey ||
		event.shiftKey ||
		event.altKey
	) {
		return;
	}
	const href = new URL((anchor as HTMLAnchorElement).href, location.origin);
	if (
		href.origin !== location.origin ||
		(href.pathname !== '/app' && !href.pathname.startsWith('/app/'))
	) {
		return;
	}
	event.preventDefault();
	void goto(href.pathname + href.search);
});

window.addEventListener('popstate', () => {
	page.url = new URL(location.href);
	page.params = location.pathname.includes('/chat/')
		? { provider: 'twitch', id: location.pathname.split('/').at(-1) || 'maya' }
		: {};
});

const pendingReleases: (() => void)[] = [];
export const native: any = (window.settingsNative = {
	delay: 0,
	hold: false,
	release() {
		this.hold = false;
		while (pendingReleases.length > 0) pendingReleases.shift()?.();
	},
	fail: false,
	reject: false,
	writes: [],
	states: {},
	errors: [],
	permissionCalls: [],
	resolvedChannels: [],
	userCardOpens: [],
	markReadCalls: [],
	clearNotificationsCalls: 0,
	emoteUsageResets: 0,
	chatHistoryStatsCalls: 0,
	clearChannelHistoryCalls: [] as { provider: string; broadcaster_id: string }[],
	clearAllHistoryCalls: 0,
	chatHistoryStatsError: null as string | null,
	chatHistoryClearError: null as string | null,
	chatHistoryStats: {
		db_bytes: 0,
		wal_bytes: 0,
		total_bytes: 0,
		total_entries: 0,
		channels: [] as {
			provider: string;
			broadcaster_id: string;
			login: string;
			display_name: string;
			entry_count: number;
		}[]
	},
	pendingNotificationChannel: null as { provider: string; channel_login: string } | null,
	setNotifications(next: any) {
		const store = this.states.session_notifications;
		if (!store) return;
		store.obj = structuredClone(next);
		store.committed = structuredClone(next);
		store.revision = (store.revision ?? 0) + 1;
	},
	setAuthPermissions(next: any) {
		const store = this.states.auth_permissions;
		if (!store) return;
		const merged = { ...$state.snapshot(store.obj), ...structuredClone(next) };
		store.obj = merged;
		store.committed = structuredClone(merged);
		store.revision = (store.revision ?? 0) + 1;
	},
	clickDesktopNotification(target: { provider: string; channel_login: string }, sequence?: number) {
		if (typeof sequence === 'number') {
			const store = this.states.session_notifications;
			if (store?.obj && sequence > (store.obj.last_read_sequence ?? 0)) {
				const seen = new Set<number>(store.obj.seen_sequences ?? []);
				if (!seen.has(sequence)) {
					seen.add(sequence);
					store.obj = {
						...store.obj,
						seen_sequences: [...seen].sort((a, b) => a - b)
					};
					store.revision = (store.revision ?? 0) + 1;
				}
			}
		}
		this.pendingNotificationChannel = structuredClone(target);
		window.translationNative?.emitEvent?.('desktop_notification_action', null);
	}
});
export const appErrors = {
	capture: (...args: unknown[]) => native.errors.push(args)
};

const sharedStores = new Map<string, SyncedState>();

export class SyncedState {
	readonly name: string;
	readonly mode = 'delta' as const;
	readonly conflictPolicy = 'backend-wins' as const;
	obj: any = $state({});
	ready = $state(false);
	revision: number | undefined = $state(undefined);
	initialized: Promise<void>;
	released = false;
	private committed: any;
	constructor(key: string, fallback: any) {
		this.name = key;
		let value = structuredClone(fallback ?? {});
		if (key === 'auth_state') {
			value = {
				phase: 'authorized',
				token: { user_id: '2', login: 'jerod', profile_image_url: '' }
			};
		}
		if (key === 'channel_cache') {
			value = {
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
			native.states[key] = this;
		}
		if (key === 'session_notifications') {
			native.states[key] = this;
		}
		if (key === 'auth_permissions') {
			value = {
				account_user_id: '2',
				account_login: 'jerod',
				scope_status: 'up_to_date',
				desired_scopes: ['user:read:chat'],
				granted_scopes: ['user:read:chat'],
				missing_scopes: [],
				extra_scopes: [],
				upgrade: { kind: 'idle' }
			};
			native.states[key] = this;
		}
		if (key === 'moderation_capabilities') {
			native.states[key] = this;
		}
		if (key === 'app_settings') {
			if (!sessionStorage.getItem('settings-check-started')) {
				localStorage.removeItem('settings-check');
				sessionStorage.setItem('settings-check-started', 'true');
			}
			value = JSON.parse(localStorage.getItem('settings-check') ?? 'null') ?? value;
			if (params.has('theme')) value.appearance.theme = params.get('theme');
			native.states[key] = this;
		}
		this.committed = structuredClone(value);
		this.obj = value;
		this.initialized = new Promise((resolveInit) =>
			setTimeout(
				() => {
					this.committed = structuredClone(value);
					this.obj = structuredClone(value);
					this.revision = 1;
					this.ready = true;
					resolveInit();
				},
				params.has('delayed') ? 500 : 0
			)
		);
	}
	async sync() {
		const value = $state.snapshot(this.obj);
		native.writes.push(value);
		const fail = native.fail;
		const reject = native.reject;
		if (native.hold) {
			await new Promise<void>((resolveHold) => {
				pendingReleases.push(resolveHold);
			});
		}
		if (native.delay > 0) {
			await new Promise((resolveDelay) => setTimeout(resolveDelay, native.delay));
		}
		if (reject) throw new Error('Simulated native failure');
		if (fail) {
			this.obj = structuredClone(this.committed);
			this.revision = (this.revision ?? 0) + 1;
			return { status: 'conflict' as const, revision: this.revision, paths: ['/'] };
		}
		localStorage.setItem('settings-check', JSON.stringify(value));
		this.committed = structuredClone(value);
		this.obj = structuredClone(value);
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
	logout: async () => ({ status: 'ok' }),
	markSessionNotificationsRead: async (upToSequence: number) => {
		native.markReadCalls.push(upToSequence);
		const store = native.states.session_notifications;
		if (store?.obj) {
			const clamped = Math.min(upToSequence, store.obj.latest_sequence ?? 0);
			if (clamped > (store.obj.last_read_sequence ?? 0)) {
				store.obj = {
					...store.obj,
					last_read_sequence: clamped,
					seen_sequences: (store.obj.seen_sequences ?? []).filter((seq: number) => seq > clamped)
				};
				store.revision = (store.revision ?? 0) + 1;
			}
		}
		return { status: 'ok' as const, data: null };
	},
	clearSessionNotifications: async () => {
		native.clearNotificationsCalls += 1;
		const store = native.states.session_notifications;
		if (store?.obj) {
			store.obj = {
				...store.obj,
				last_read_sequence: store.obj.latest_sequence ?? 0,
				seen_sequences: [],
				items: []
			};
			store.revision = (store.revision ?? 0) + 1;
		}
		return { status: 'ok' as const, data: null };
	},
	openUserCard: async (target: unknown) => {
		native.userCardOpens.push(target);
		return { status: 'ok' as const, data: null };
	},
	desktopNotificationPermission: async (sendConfirmation: boolean) => {
		native.permissionCalls.push(sendConfirmation);
		return {
			status: 'ok' as const,
			data: { permission: 'available' as const, sound_disabled: false }
		};
	},
	openDesktopNotificationSettings: async () => ({ status: 'ok' as const, data: null }),
	takePendingNotificationChannel: async () => {
		const next = native.pendingNotificationChannel;
		native.pendingNotificationChannel = null;
		return next;
	},
	resolveGoLiveChannel: async (provider: string, login: string) => {
		const normalized = login.trim().toLowerCase();
		native.resolvedChannels.push({ provider, login: normalized });
		if (normalized === 'missing' || normalized === 'ghost') {
			return {
				status: 'error' as const,
				error: `Channel "${normalized}" was not found on Twitch.`
			};
		}
		const status = {
			broadcaster_id: `id-${normalized}`,
			login: normalized,
			display_name: normalized[0].toUpperCase() + normalized.slice(1),
			profile_image_url: '',
			is_live: false,
			is_partner: false,
			is_followed: false,
			is_joined: false,
			is_watched: true,
			stream: null
		};
		const cacheStore = native.states.channel_cache;
		if (cacheStore?.obj?.providers?.[provider]?.channels) {
			cacheStore.obj.providers[provider].channels[normalized] = status;
		}
		return { status: 'ok' as const, data: status };
	},
	resetEmoteUsage: async () => {
		native.emoteUsageResets += 1;
		return { status: 'ok' as const, data: null };
	},
	getChatHistoryStats: async () => {
		native.chatHistoryStatsCalls += 1;
		if (native.chatHistoryStatsError) {
			return { status: 'error' as const, error: native.chatHistoryStatsError };
		}
		return { status: 'ok' as const, data: structuredClone(native.chatHistoryStats) };
	},
	clearChannelChatHistory: async (provider: string, broadcasterId: string) => {
		native.clearChannelHistoryCalls.push({ provider, broadcaster_id: broadcasterId });
		if (native.chatHistoryClearError) {
			return { status: 'error' as const, error: native.chatHistoryClearError };
		}
		const target = native.chatHistoryStats.channels.find(
			(item: { provider: string; broadcaster_id: string }) =>
				item.provider === provider && item.broadcaster_id === broadcasterId
		);
		const deleted = target?.entry_count ?? 0;
		native.chatHistoryStats.channels = native.chatHistoryStats.channels.filter(
			(item: { provider: string; broadcaster_id: string }) =>
				!(item.provider === provider && item.broadcaster_id === broadcasterId)
		);
		native.chatHistoryStats.total_entries = Math.max(
			0,
			native.chatHistoryStats.total_entries - deleted
		);
		if (native.chatHistoryStats.total_entries === 0) {
			native.chatHistoryStats.db_bytes = 0;
			native.chatHistoryStats.wal_bytes = 0;
			native.chatHistoryStats.total_bytes = 0;
		} else {
			native.chatHistoryStats.db_bytes = Math.max(
				4096,
				Math.round(native.chatHistoryStats.db_bytes * 0.7)
			);
			native.chatHistoryStats.wal_bytes = 0;
			native.chatHistoryStats.total_bytes = native.chatHistoryStats.db_bytes;
		}
		return {
			status: 'ok' as const,
			data: {
				deleted_entries: deleted,
				stats: structuredClone(native.chatHistoryStats)
			}
		};
	},
	clearAllChatHistory: async () => {
		native.clearAllHistoryCalls += 1;
		if (native.chatHistoryClearError) {
			return { status: 'error' as const, error: native.chatHistoryClearError };
		}
		const deleted = native.chatHistoryStats.total_entries;
		native.chatHistoryStats = {
			db_bytes: 0,
			wal_bytes: 0,
			total_bytes: 0,
			total_entries: 0,
			channels: []
		};
		return {
			status: 'ok' as const,
			data: {
				deleted_entries: deleted,
				stats: structuredClone(native.chatHistoryStats)
			}
		};
	},
	startTokenUpgrade: async () => ({ status: 'ok' as const, data: null }),
	cancelTokenUpgrade: async () => ({ status: 'ok' as const, data: null }),
	restartTokenUpgrade: async () => ({ status: 'ok' as const, data: null }),
	confirmTokenUpgradeAccountSwitch: async () => ({ status: 'ok' as const, data: null }),
	dismissTokenUpgrade: async () => ({ status: 'ok' as const, data: null })
};
export default { debug() {}, info() {}, error() {} };
