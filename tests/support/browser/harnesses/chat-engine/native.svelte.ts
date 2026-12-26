/* eslint-disable @typescript-eslint/no-explicit-any, svelte/prefer-svelte-reactivity */
import { mockNavigation } from '../../mock-navigation.svelte.ts';
export const page = $state({
	url: new URL(location.href),
	params: { provider: 'twitch', id: 'rooma' } as Record<string, string>,
	state: {} as App.PageState
});
export const resolve = (value: string) => (value.startsWith('/') ? value : '/' + value);
export const { goto, afterNavigate } = mockNavigation(page, (value) => {
	history.pushState({}, '', value);
	page.url = new URL(value, location.origin);
	page.params = value.includes('/chat/')
		? { provider: 'twitch', id: value.split('/').at(-1)! }
		: {};
	page.state = {};
});
export class Channel {
	onmessage: (message: any) => void;
	constructor(callback: (message: any) => void) {
		this.onmessage = callback;
	}
}
export const invoke = async (command: string) => {
	throw new Error('Unexpected native invoke in chat engine fixture: ' + command);
};
window.__TAURI_INTERNALS__ = {};

export const native: any = (window.chatNative = {
	feeds: new Map(),
	closed: [],
	acknowledgements: [],
	metadataRequests: 0,
	delays: {},
	holdSnapshot: {},
	pendingSnapshots: new Map(),
	releaseSnapshot(channel: string) {
		const release = this.pendingSnapshots.get(channel);
		if (!release) return;
		this.pendingSnapshots.delete(channel);
		release();
	},
	resolutionErrors: {},
	roomFailures: {},
	users: new Map(),
	visibilityCalls: [],
	currentVisibility: null,
	markReadCalls: [],
	clearNotificationsCalls: 0,
	setNotifications(next: any) {
		const store = this.notifications;
		if (!store) return;
		store.obj = structuredClone(next);
		store.revision = (store.revision ?? 0) + 1;
	}
});

let sequence = 0;
const histories = new Map<string, any[]>();
const channelSequences = new Map<string, number>();

const message = (channel: string, text: string) => {
	const channel_sequence = channelSequences.get(channel) ?? 0;
	channelSequences.set(channel, channel_sequence + 1);
	return {
		ts: '2026-10-25T00:00:00Z',
		formatted_time: '5:00 PM',
		broadcaster_user_id: channel,
		broadcaster_user_login: channel,
		broadcaster_user_name: channel,
		chatter_user_id: 'user',
		chatter_user_login: 'user',
		chatter_user_name: 'User',
		message_id: String(++sequence),
		index: sequence,
		channel_sequence,
		text,
		fragments: [{ Text: { index: 0, text } }],
		kind: 'chat',
		message_type: 'text',
		badges: [],
		color: '#ffffff',
		translation: null,
		deleted: false
	};
};

for (const channel of ['rooma', 'roomb']) histories.set(channel, []);
for (const i of [1, 2, 3]) {
	for (const channel of ['rooma', 'roomb']) {
		histories.get(channel)!.push(message(channel, channel + '-history-' + i));
	}
}

native.push = (channel: string, text: string) => {
	const msg = message(channel, text);
	const history = histories.get(channel) ?? [];
	history.push(msg);
	histories.set(channel, history.slice(-(native.settings?.obj.chat.message_limit ?? 500)));
	for (const feed of native.feeds.values()) {
		if (feed.channel === channel) {
			feed.onmessage({ cursor: sequence, event: { type: 'message', message: msg } });
		}
	}
};

native.custom = (channel: string, overrides: Record<string, any>) => {
	const msg = Object.assign(message(channel, ''), overrides);
	const history = histories.get(channel) ?? [];
	history.push(msg);
	histories.set(channel, history);
	for (const feed of native.feeds.values()) {
		if (feed.channel === channel) {
			feed.onmessage({
				cursor: sequence,
				event: { type: 'message', message: structuredClone(msg) }
			});
		}
	}
};

native.observe = (user: any, provider = 'twitch') => {
	const normalized = {
		user_id: user.user_id,
		login: user.login.toLowerCase(),
		display_name: user.display_name,
		color: user.color ?? null,
		profile_image_url: user.profile_image_url ?? null,
		profile_url: user.profile_url ?? `https://www.twitch.tv/${user.login.toLowerCase()}`,
		badges: user.badges ?? {}
	};
	native.users.set(normalized.user_id, normalized);
	if (native.userDirectory) {
		const key = `${provider}:${normalized.user_id}`;
		const existing = native.userDirectory.entries[key];
		if (existing) {
			const oldAlias = `${provider}:${existing.login}`;
			if (existing.login !== normalized.login && native.userDirectory.aliases[oldAlias] === key) {
				delete native.userDirectory.aliases[oldAlias];
			}
			Object.assign(existing, {
				user_id: normalized.user_id,
				login: normalized.login,
				display_name: normalized.display_name,
				color: normalized.color
			});
		} else {
			native.userDirectory.entries[key] = {
				user_id: normalized.user_id,
				login: normalized.login,
				display_name: normalized.display_name,
				color: normalized.color
			};
		}
		native.userDirectory.aliases[`${provider}:${normalized.login}`] = key;
		native.userDirectory.revision = (native.userDirectory.revision ?? 0) + 1;
	}
};

native.clearUsers = () => {
	native.users.clear();
	if (native.userDirectory) {
		for (const key of Object.keys(native.userDirectory.entries)) {
			delete native.userDirectory.entries[key];
		}
		for (const alias of Object.keys(native.userDirectory.aliases)) {
			delete native.userDirectory.aliases[alias];
		}
		native.userDirectory.revision = (native.userDirectory.revision ?? 0) + 1;
	}
};

const system = (channel: string, input: any) => ({
	kind: 'system',
	index: ++sequence,
	ts: input.ts ?? '2026-11-14T19:00:00Z',
	formatted_time: '11:00 AM',
	message_id: input.message_id ?? 'system-' + sequence,
	broadcaster_user_id: channel,
	broadcaster_user_login: channel,
	broadcaster_user_name: channel,
	icon: input.icon ?? null,
	segments: input.segments
});

native.system = (channel: string, input: any) => {
	const msg = system(channel, input);
	const history = histories.get(channel) ?? [];
	history.push(msg);
	histories.set(channel, history.slice(-(native.settings?.obj.chat.message_limit ?? 500)));
	for (const feed of native.feeds.values()) {
		if (feed.channel === channel) {
			feed.onmessage({ cursor: sequence, event: { type: 'message', message: msg } });
		}
	}
};

native.seed = (channel: string, count: number, mixed = false) => {
	const rows: any[] = [];
	for (let i = 0; i < count; i++) {
		rows.push(message(channel, 'backlog-original-' + i));
		if (mixed && i % 125 === 0) {
			rows.push(
				system(channel, { segments: [{ type: 'text', text: 'Synthetic retained notice' }] })
			);
		}
	}
	histories.set(channel, rows);
};

native.translate = (channel: string, text: string, id?: string) => {
	const history = histories.get(channel) ?? [];
	const msg =
		id === undefined
			? history.findLast((item) => item.kind === 'chat')
			: history.find((item) => item.kind === 'chat' && item.message_id === id);
	const update = {
		message_id: msg.message_id,
		translation: { source_language: 'ru', target_language: 'en', translated_text: text }
	};
	msg.translation = update.translation;
	const cursor = ++sequence;
	for (const feed of native.feeds.values()) {
		if (feed.channel === channel) {
			feed.onmessage({ cursor, event: { type: 'translation', update } });
		}
	}
};

native.moderate = (channel: string, action: any) => {
	const history = histories.get(channel) ?? [];
	const clearOnChatCleared = Boolean(native.settings?.obj.chat.clear_chat_on_chat_cleared);
	if (action.type === 'message_deleted') {
		for (const item of history) {
			if (item.kind === 'chat' && item.message_id === action.message_id) {
				item.deleted = true;
			}
		}
	} else if (action.type === 'user_messages_cleared') {
		for (const item of history) {
			if (
				item.kind === 'chat' &&
				((action.target?.user_id && item.chatter_user_id === action.target.user_id) ||
					(action.target?.login &&
						(item.chatter_user_login ?? '').toLowerCase() === action.target.login.toLowerCase()))
			) {
				item.deleted = true;
			}
		}
	} else if (action.type === 'chat_cleared' && clearOnChatCleared) {
		histories.set(channel, []);
	}
	const cursor = ++sequence;
	const event = {
		notification_id: 'mod-' + cursor,
		ts: '2026-12-25T12:00:00Z',
		broadcaster_user_id: channel,
		broadcaster_user_login: channel,
		broadcaster_user_name: channel,
		action
	};
	for (const feed of native.feeds.values()) {
		if (feed.channel === channel) {
			feed.onmessage({ cursor, event: { type: 'moderation', event } });
		}
	}
};

native.go = (channel: string | null) => goto(channel ? '/app/chat/twitch/' + channel : '/app');
native.reset = () => {
	for (const feed of native.feeds.values()) {
		feed.onmessage({
			cursor: sequence,
			event: { type: 'reset', messages: structuredClone(histories.get(feed.channel) ?? []) }
		});
	}
};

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
		this.obj = structuredClone(fallback ?? {});
		if (key === 'auth_state') {
			this.obj = {
				phase: 'authorized',
				token: { user_id: '2', login: 'jerod', profile_image_url: '' }
			};
		}
		if (key === 'channel_cache') {
			this.obj = {
				providers: {
					twitch: {
						channels: {
							rooma: {
								broadcaster_id: 'rooma',
								login: 'rooma',
								display_name: 'Room A',
								profile_image_url: '',
								is_live: false,
								is_partner: false,
								is_followed: true,
								is_joined: true,
								is_watched: false,
								stream: null
							},
							roomb: {
								broadcaster_id: 'roomb',
								login: 'roomb',
								display_name: 'Room B',
								profile_image_url: '',
								is_live: true,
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
			};
		}
		if (key === 'app_settings') native.settings = this;
		if (key === 'session_notifications') {
			this.obj = { latest_sequence: 0, last_read_sequence: 0, seen_sequences: [], items: [] };
			native.notifications = this;
		}
	}
	async sync() {
		this.obj = structuredClone($state.snapshot(this.obj));
		this.revision = (this.revision ?? 0) + 1;
		if (this === native.settings) {
			for (const [channel, history] of histories) {
				histories.set(channel, history.slice(-this.obj.chat.message_limit));
			}
		}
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

const sharedMaps = new Map<string, SyncedMap>();

export class SyncedMap {
	readonly name: string;
	readonly mode = 'onDemand' as const;
	entries: Record<string, any> = $state({});
	aliases: Record<string, string> = $state({});
	ready = $state(true);
	revision: number | undefined = $state(1);
	initialized = Promise.resolve();
	released = false;
	constructor(name: string) {
		this.name = name;
		if (name === 'user_directory') {
			native.userDirectory = this;
		}
	}
	get(key: string) {
		return this.entries[key];
	}
	resolveAlias(alias: string) {
		return this.aliases[alias] ?? null;
	}
	getByAlias(alias: string) {
		const target = this.aliases[alias];
		return target ? this.entries[target] : undefined;
	}
	prefetch() {}
	close() {
		return Promise.resolve();
	}
	release() {
		this.released = true;
		return Promise.resolve();
	}
}

export function acquireSyncedMap(key: string) {
	let map = sharedMaps.get(key);
	if (!map) {
		map = new SyncedMap(key);
		sharedMaps.set(key, map);
	}
	return map;
}

export const useSyncedMap = acquireSyncedMap;

export async function closeAllSyncedMaps() {
	sharedMaps.clear();
}

export const commands = {
	async openUserCard(target: unknown) {
		(native.cardRequests ??= []).push(target);
		return { status: 'ok', data: null };
	},
	async getChatFeedContext() {
		return { status: 'ok', data: { epoch: 'browser-page' } };
	},
	async subscribeChat(
		room: { provider: string; login: string },
		request: unknown,
		sink: { onmessage: (msg: any) => void }
	) {
		const channel = room.login;
		if (native.resolutionErrors[channel]) {
			return { status: 'error', error: native.resolutionErrors[channel] };
		}
		native.feeds.set(request, { channel, onmessage: sink.onmessage });
		const emitSnapshot = () => {
			sink.onmessage({
				cursor: sequence,
				event: { type: 'snapshot', messages: structuredClone(histories.get(channel) ?? []) }
			});
			if (native.roomFailures[channel]) {
				sink.onmessage({
					cursor: sequence,
					event: { type: 'unavailable', error: native.roomFailures[channel] }
				});
			}
		};
		if (native.holdSnapshot[channel]) {
			native.pendingSnapshots.set(channel, emitSnapshot);
		} else {
			emitSnapshot();
		}
		await new Promise((resolveDelay) => setTimeout(resolveDelay, native.delays[channel] ?? 0));
		return {
			status: 'ok',
			data: { broadcaster_id: channel, broadcaster_login: channel, broadcaster_name: channel }
		};
	},
	async unsubscribeChat(request: unknown) {
		const feed = native.feeds.get(request);
		if (feed) native.closed.push(feed);
		native.feeds.delete(request);
	},
	async setLiveChatVisibility(room: { provider: string; login: string } | null) {
		const normalized = room ? { provider: room.provider, login: room.login } : null;
		native.visibilityCalls.push(normalized);
		native.currentVisibility = normalized;
		return { status: 'ok', data: null };
	},
	async markSessionNotificationsRead(upToSequence: number) {
		native.markReadCalls.push(upToSequence);
		const store = native.notifications;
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
		return { status: 'ok', data: null };
	},
	async clearSessionNotifications() {
		native.clearNotificationsCalls += 1;
		const store = native.notifications;
		if (store?.obj) {
			store.obj = {
				...store.obj,
				last_read_sequence: store.obj.latest_sequence ?? 0,
				seen_sequences: [],
				items: []
			};
			store.revision = (store.revision ?? 0) + 1;
		}
		return { status: 'ok', data: null };
	},
	async takePendingNotificationChannel() {
		return null;
	},
	async acknowledgeChat(request: unknown, cursor: unknown) {
		native.acknowledgements.push({ request, cursor });
	},
	async getChatEngineStatus() {
		return {
			status: 'ok',
			data: {
				connected: true,
				joined: 2,
				eligible: 2,
				lingering: 1,
				pending: 0,
				limited: 0,
				failures: []
			}
		};
	},
	async searchEmotes() {
		return { status: 'ok', data: [] };
	},
	async searchMentionUsers() {
		return { status: 'ok', data: [] };
	},
	async logout() {
		return { status: 'ok' };
	}
};

export const listen = async () => () => {};
export default { debug() {}, info() {}, warn() {}, error() {} };
