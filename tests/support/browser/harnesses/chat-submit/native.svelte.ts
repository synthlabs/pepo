/* eslint-disable @typescript-eslint/no-explicit-any, svelte/prefer-svelte-reactivity */
import { commands as realCommands } from '../../../../../src/lib/bindings';

export const page = $state({
	url: new URL(location.href),
	params: { provider: 'twitch', id: 'maya' }
});
export const native: any = (window.chatNative = {
	calls: [],
	requests: [],
	logs: [],
	debug: [],
	diagnostics: [],
	reports: [],
	pauses: [],
	joins: [],
	searches: [],
	mentionSearches: [],
	mentionFixtures: null,
	captured: 0,
	captures: [],
	snapshotRequests: 0,
	failReport: false,
	failCapabilities: false,
	emote: {
		id: '25',
		name: 'Kappa',
		tier: '',
		emote_type: 'globals',
		emote_set_id: '0',
		format: ['static'],
		scale: ['1.0'],
		theme_mode: ['light', 'dark'],
		url: 'data:image/gif;base64,R0lGODlhAQABAAAAACw=',
		provider: 'Twitch',
		scope: 'Global'
	},
	logError(message: string) {
		return error(message);
	},
	roomError(message: string) {
		this.feed.onmessage({ cursor: 1, event: { type: 'unavailable', error: message } });
	},
	navigate(id: string) {
		page.params = { provider: 'twitch', id };
	},
	setAuth(next: Record<string, unknown>) {
		const store = sharedStores.get('auth_state');
		if (store) {
			store.obj = structuredClone(next);
			store.revision = (store.revision ?? 0) + 1;
		}
	},
	resolve(index: number, result: { status: string; error?: unknown; data?: unknown }) {
		if (result.status === 'error') this.requests[index].reject(result.error);
		else this.requests[index].resolve(result.data);
	},
	reject(index: number, message: string) {
		this.requests[index].reject(new Error(message));
	}
});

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
		this.obj = structuredClone(
			key === 'auth_state'
				? { phase: 'authorized', token: { user_id: '2', login: 'jerod', profile_image_url: '' } }
				: (fallback ?? {})
		);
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
	beginBackgroundRequest: async () => ({ status: 'ok', data: 'updates' }),
	endBackgroundRequest: async () => {},
	getChatFeedContext: async () => ({ status: 'ok', data: { epoch: 'submit-page' } }),
	subscribeChat: async (
		room: { provider: string; login: string },
		_request: unknown,
		sink: { onmessage: (msg: any) => void }
	) => {
		const channel = room.login;
		native.joins.push(channel);
		native.feed = sink;
		sink.onmessage({ cursor: 0, event: { type: 'snapshot', messages: [] } });
		return {
			status: 'ok',
			data: {
				broadcaster_id: channel + '-id',
				broadcaster_login: channel,
				broadcaster_name: channel
			}
		};
	},
	unsubscribeChat: async () => {},
	setLiveChatVisibility: async () => ({ status: 'ok', data: null }),
	acknowledgeChat: async () => {},
	searchEmotes: async (query: string, _broadcasterId: string, limit: number | null) => {
		native.searches.push(query);
		const normalized = String(query).toLowerCase();
		const cap = typeof limit === 'number' ? limit : Infinity;
		if (native.fixtures) {
			const prefix = native.fixtures.filter((emote: { name: string }) =>
				emote.name.toLowerCase().startsWith(normalized)
			);
			const substring =
				normalized.length === 0
					? []
					: native.fixtures.filter((emote: { name: string }) => {
							const lower = emote.name.toLowerCase();
							return !lower.startsWith(normalized) && lower.includes(normalized);
						});
			const emoteSettings = native.settings?.().emotes;
			const rankByUsage =
				native.usageCounts &&
				emoteSettings?.track_usage !== false &&
				emoteSettings?.search_sort_order !== 'default';
			if (rankByUsage) {
				const byUsage = (a: { name: string }, b: { name: string }) =>
					(native.usageCounts[b.name] ?? 0) - (native.usageCounts[a.name] ?? 0);
				prefix.sort(byUsage);
				substring.sort(byUsage);
			}
			return {
				status: 'ok',
				data: [...prefix, ...substring].slice(0, cap)
			};
		}
		return {
			status: 'ok',
			data: normalized.startsWith('ka') ? [native.emote] : []
		};
	},
	searchMentionUsers: async (
		provider: string,
		channelId: string,
		query: string,
		excludeUserId: string | null,
		excludeLogin: string | null,
		limit: number | null
	) => {
		native.mentionSearches.push({
			provider,
			channelId,
			query,
			excludeUserId,
			excludeLogin,
			limit
		});
		const items = native.mentionFixtures ?? [];
		const q = String(query).toLowerCase();
		const matched = items.filter(
			(item: { user: { user_id: string; login: string; display_name: string } }) =>
				item.user.user_id !== excludeUserId &&
				item.user.login.toLowerCase() !== (excludeLogin ?? '').toLowerCase() &&
				(item.user.login.toLowerCase().includes(q) ||
					item.user.display_name.toLowerCase().includes(q))
		);
		return {
			status: 'ok',
			data: typeof limit === 'number' ? matched.slice(0, limit) : matched
		};
	},
	sendChatMessage: realCommands.sendChatMessage
};

export class Channel {
	onmessage: (message: any) => void;
	constructor(callback: (message: any) => void) {
		this.onmessage = callback;
	}
}

const listeners = new Map<string, Set<(event: any) => void>>();
export const listen = async (event: string, callback: (event: any) => void) => {
	const callbacks = listeners.get(event) ?? new Set();
	callbacks.add(callback);
	listeners.set(event, callbacks);
	return () => callbacks.delete(callback);
};

function nativeCapture(message: string) {
	return {
		id: String(++native.captured),
		error: { kind: 'error', message, target: 'webview', timestamp: '0' }
	};
}

if (page.url.searchParams.has('replay-native')) {
	native.captures.push(nativeCapture('previous native failure'));
}

export async function error(message: string) {
	native.logs.push({ message, handled: false });
	const payload = nativeCapture(message);
	native.captures.push(payload);
	for (const callback of listeners.get('inbound://error-captured') ?? []) {
		callback({ payload });
	}
}

export async function invoke(command: string, args: any) {
	switch (command) {
		case 'send_chat_message':
			native.calls.push(args);
			return new Promise((resolve, reject) => native.requests.push({ resolve, reject }));
		case 'plugin:inbound|register_submission':
		case 'plugin:inbound|cancel_submission':
			return undefined;
		case 'plugin:inbound|capabilities':
			if (native.failCapabilities) throw new Error('capabilities failure');
			return { has_config: false };
		case 'plugin:inbound|preview_system':
			return { os: 'browser', arch: 'test', locale: 'en-US' };
		case 'plugin:inbound|preview_build':
			return { app_version: 'test', app_commit: 'test', build_time: 'test' };
		case 'plugin:inbound|preview_log_tail':
			return { exists: true, byte_count: 0, preview_text: 'test logs', gzipped_size: 0 };
		case 'plugin:inbound|preview_config':
			return null;
		case 'plugin:window|set_theme':
			return;
		case 'plugin:inbound|log_handled':
			native.logs.push({ message: args.message, handled: true });
			return;
		case 'plugin:inbound|captured_errors':
			native.snapshotRequests++;
			return native.captures;
		case 'plugin:inbound|preview_error':
			return {
				kind: 'error',
				message: 'wrong latest native error',
				target: 'other',
				timestamp: '0'
			};
		case 'plugin:inbound|submit':
			native.reports.push(args.input);
			if (native.failReport) throw new Error('report submission failure');
			return;
		default:
			throw new Error('Unexpected invoke: ' + command);
	}
}

export const PUBLIC_UPDATE_INSTALL_MODE = '';
export const checkForAppUpdates = async () => {};
export default {
	debug(...values: unknown[]) {
		native.debug.push(values);
	},
	info(event: string, record: string) {
		if (event.startsWith('chat.send.'))
			native.diagnostics.push({ level: 'info', event, record: JSON.parse(record) });
	},
	warn(event: string, record: string) {
		if (event.startsWith('chat.send.'))
			native.diagnostics.push({ level: 'warn', event, record: JSON.parse(record) });
	},
	error(...values: unknown[]) {
		void error(values.join(' '));
	}
};
