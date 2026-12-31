/* eslint-disable @typescript-eslint/no-explicit-any, svelte/prefer-svelte-reactivity */
import { DEFAULT_APP_SETTINGS } from '#lib/settings.ts';

const params = new URL(location.href).searchParams;
const callbacks = new Set<(event: { payload: any }) => void>();
const preferences = $state(structuredClone(DEFAULT_APP_SETTINGS));

let standby = params.get('standby') === '1';
let holdHistory = params.get('holdHistory') === '1';
let pendingHistorySnapshots: (() => void)[] = [];
const channelBadges = new Map<string, any[]>();
const subscribedStores: string[] = [];

let current: any = {
	provider: 'twitch',
	user_id: '1',
	login: 'maya',
	display_name: '마야',
	color: '#9146ff',
	profile_image_url: null,
	profile_url: 'https://www.twitch.tv/maya',
	badges: null,
	channel_id: 'room',
	channel_login: 'room',
	profile_status: 'ready',
	error: null,
	pinned: false,
	chrome: params.get('chrome') ?? 'compact',
	native_frame: (params.get('chrome') ?? 'compact') === 'native',
	revision: 1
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
		if (key === 'user_directory') {
			this.obj = {
				providers: {
					twitch: {
						users: {
							'1': {
								user_id: '1',
								login: 'maya',
								display_name: '마야',
								color: '#9146ff',
								profile_image_url: null,
								profile_url: 'https://www.twitch.tv/maya',
								badges: {}
							},
							'2': {
								user_id: '2',
								login: 'bob',
								display_name: 'Bob',
								color: '#1e90ff',
								profile_image_url: null,
								profile_url: 'https://www.twitch.tv/bob',
								badges: {}
							}
						},
						logins: { maya: '1', bob: '2' }
					}
				}
			};
			native.userDirectory = this;
		} else {
			this.obj = structuredClone(fallback ?? {});
		}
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
	if (!subscribedStores.includes(key)) subscribedStores.push(key);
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
	if (!subscribedStores.includes(key)) subscribedStores.push(key);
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

function makeChatMessage(index: number, id: string, text: string, extra: Record<string, any> = {}) {
	return {
		kind: 'chat',
		ts: '2026-11-25T12:00:00Z',
		broadcaster_user_id: current.channel_id,
		broadcaster_user_name: current.channel_login,
		broadcaster_user_login: current.channel_login,
		chatter_user_id: current.user_id || '1',
		chatter_user_login: current.login,
		chatter_user_name: current.display_name,
		message_id: id,
		text,
		fragments: [{ Text: { index: 0, text } }],
		message_type: 'text',
		badges: [],
		color: '#9146ff',
		translation: null,
		index,
		channel_sequence: index,
		...extra
	};
}

function seedMessages(): any[] {
	if (params.get('seed') !== 'populated') return [];
	const items: any[] = [];
	for (let i = 1; i <= 14; i++) {
		if (i === 12) {
			items.push({
				kind: 'system',
				index: i,
				ts: '2026-11-25T12:01:00Z',
				message_id: `sys-${i}`,
				broadcaster_user_id: 'room',
				broadcaster_user_login: 'room',
				broadcaster_user_name: 'room',
				segments: [
					{ type: 'user', user_id: '1', login: 'maya', display_name: '마야' },
					{ type: 'text', text: ' was timed out for 10m.' }
				],
				icon: 'clock'
			});
		} else if (i === 13) {
			items.push(
				makeChatMessage(i, `msg-${i}`, 'hello @bob how are you', {
					fragments: [
						{ Text: { index: 0, text: 'hello ' } },
						{
							Mention: {
								index: 1,
								text: '@bob',
								login: 'bob',
								user_id: '2',
								display_name: 'Bob'
							}
						},
						{ Text: { index: 2, text: ' how are you' } }
					]
				})
			);
		} else {
			items.push(makeChatMessage(i, `msg-${i}`, `Seeded history message ${i}`));
		}
	}
	return items;
}

function makePersistedArchive(): Array<{ entry_id: number; entry: any }> {
	if (params.get('seed') !== 'paginated') return [];
	const deletedEntryIds = new Set([110, 150, 200, 240, 280]);
	const items: Array<{ entry_id: number; entry: any }> = [];
	for (let entryId = 101; entryId <= 325; entryId++) {
		const offset = entryId - 100;
		const ts = new Date(Date.UTC(2026, 10, 25, 10, 0, offset)).toISOString();
		if (entryId === 112) {
			items.push({
				entry_id: entryId,
				entry: {
					kind: 'system',
					index: offset,
					ts,
					message_id: `sys-${entryId}`,
					broadcaster_user_id: 'room',
					broadcaster_user_login: 'room',
					broadcaster_user_name: 'room',
					segments: [
						{ type: 'user', user_id: '1', login: 'maya', display_name: '마야' },
						{ type: 'text', text: ' was timed out in history.' }
					],
					icon: 'clock'
				}
			});
		} else {
			items.push({
				entry_id: entryId,
				entry: makeChatMessage(offset, `persisted-${entryId}`, `Persisted history ${entryId}`, {
					ts,
					deleted: deletedEntryIds.has(entryId)
				})
			});
		}
	}
	return items;
}

const persistedArchive = makePersistedArchive();
if (params.get('seed') === 'paginated') {
	preferences.chat.message_limit = 105;
	preferences.chat.batch_live_messages = false;
	preferences.chat.message_gc_interval_ms = 20;
}

let activeChannel: Channel<any> | null = null;
let cursor = 500;
let manualResized = false;
let holdResize = false;
let failNextOlderLoad = false;
let olderLoadDelayMs = 0;
let pendingResizeResolvers: (() => void)[] = [];
const maxAutoHeight = 420;
const channelHistories = new Map<string, any[]>([['room', seedMessages()]]);

export class Channel<T = unknown> {
	onmessage?: (message: T) => void;
	constructor(onmessage?: (message: T) => void) {
		this.onmessage = onmessage;
	}
}

const native: any = (window.cardNative = {
	ready: false,
	heights: [] as number[],
	resizeHeights: [] as number[],
	titles: [] as string[],
	closes: 0,
	retries: 0,
	urls: [] as string[],
	errors: [] as string[],
	openedCards: [] as any[],
	subscriptions: [] as { scope: any; target: any; request: any }[],
	olderLoads: [] as Array<{ request: any; returned: number; error?: boolean }>,
	acks: [] as number[],
	unsubscribes: 0,
	subscribedStores,
	userDirectory: null as SyncedState | null,
	activateStandby(patch: Record<string, any> = {}) {
		standby = false;
		this.update(patch);
	},
	releaseHistory() {
		holdHistory = false;
		const pending = pendingHistorySnapshots;
		pendingHistorySnapshots = [];
		for (const flush of pending) flush();
	},
	update(patch: Record<string, any>) {
		const next = { ...current, ...patch, revision: current.revision + 1 };
		if (patch.channel_id !== undefined && patch.badges === undefined && next.user_id) {
			next.badges = channelBadges.get(`${next.user_id}:${next.channel_id}`) ?? null;
		}
		current = next;
		for (const callback of callbacks) callback({ payload: current });
	},
	updateUser(userId: string, patch: Record<string, any>, provider = 'twitch') {
		if (current.user_id === userId && current.provider === provider) {
			const cardPatch: Record<string, any> = {};
			for (const field of ['login', 'display_name', 'color', 'profile_image_url', 'profile_url']) {
				if (field in patch) cardPatch[field] = patch[field];
			}
			if (Object.keys(cardPatch).length > 0) this.update(cardPatch);
		}
		const dir = this.userDirectory?.obj.providers[provider];
		if (!dir) return;
		const existing = dir.users[userId];
		if (existing) {
			if (patch.login && existing.login !== patch.login && dir.logins[existing.login] === userId) {
				delete dir.logins[existing.login];
			}
			Object.assign(existing, patch);
			if (patch.login) {
				dir.logins[patch.login.toLowerCase()] = userId;
			}
		} else {
			dir.users[userId] = {
				user_id: userId,
				login: patch.login ?? userId,
				display_name: patch.display_name ?? patch.login ?? userId,
				color: null,
				profile_image_url: null,
				profile_url: patch.login ? `https://www.twitch.tv/${patch.login}` : null,
				badges: {},
				...patch
			};
			dir.logins[dir.users[userId].login.toLowerCase()] = userId;
		}
		this.userDirectory!.revision = (this.userDirectory!.revision ?? 0) + 1;
	},
	setBadges(userId: string, channelId: string, badges: any[], provider = 'twitch') {
		channelBadges.set(`${userId}:${channelId}`, badges);
		if (
			current.user_id === userId &&
			current.channel_id === channelId &&
			current.provider === provider
		) {
			this.update({ badges });
		}
		const user = this.userDirectory?.obj.providers[provider]?.users[userId];
		if (!user) return;
		user.badges[channelId] = badges;
		this.userDirectory!.revision = (this.userDirectory!.revision ?? 0) + 1;
	},
	policy(value: boolean) {
		preferences.chat.user_card_close_on_unfocus = value;
	},
	updateChatSettings(patch: Record<string, any>) {
		Object.assign(preferences.chat, patch);
	},
	setFailNextOlderLoad(value: boolean) {
		failNextOlderLoad = value;
	},
	setOlderLoadDelay(ms: number) {
		olderLoadDelayMs = ms;
	},
	pushModeration(event: any) {
		cursor += 1;
		activeChannel?.onmessage?.({
			cursor,
			event: { type: 'moderation', event }
		});
	},
	setChannelHistory(channelLogin: string, messages: any[]) {
		channelHistories.set(channelLogin, messages);
	},
	setManualResized(value: boolean) {
		manualResized = value;
	},
	setHoldResize(value: boolean) {
		holdResize = value;
		if (!value) {
			const resolvers = pendingResizeResolvers;
			pendingResizeResolvers = [];
			for (const resolve of resolvers) resolve();
		}
	},
	pushMessage(text: string, extra: Record<string, any> = {}) {
		cursor += 1;
		const message = makeChatMessage(cursor, `live-${cursor}`, text, extra);
		activeChannel?.onmessage?.({
			cursor,
			event: { type: 'message', message }
		});
		return message;
	},
	pushSystem(segments: any[], icon = 'clock') {
		cursor += 1;
		const message = {
			kind: 'system',
			index: cursor,
			ts: '2026-11-25T12:05:00Z',
			message_id: `sys-${cursor}`,
			broadcaster_user_id: current.channel_id,
			broadcaster_user_login: current.channel_login,
			broadcaster_user_name: current.channel_login,
			segments,
			icon
		};
		activeChannel?.onmessage?.({
			cursor,
			event: { type: 'message', message }
		});
		return message;
	},
	pushTranslation(messageId: string, translatedText: string, source = 'es', target = 'en') {
		cursor += 1;
		activeChannel?.onmessage?.({
			cursor,
			event: {
				type: 'translation',
				update: {
					message_id: messageId,
					translation: {
						source_language: source,
						target_language: target,
						translated_text: translatedText
					}
				}
			}
		});
	}
});

const ok = <T>(data: T) => ({ status: 'ok' as const, data });
export const commands = {
	async getUserCardState() {
		return ok(standby ? null : current);
	},
	async readyUserCard(height: number) {
		native.heights.push(height);
		native.ready = true;
		return ok(Math.ceil(height) < maxAutoHeight);
	},
	async resizeUserCard(height: number) {
		native.resizeHeights.push(height);
		if (holdResize) {
			await new Promise<void>((resolve) => pendingResizeResolvers.push(resolve));
		}
		if (manualResized) return ok(false);
		return ok(Math.ceil(height) < maxAutoHeight);
	},
	async setUserCardPinned(pinned: boolean) {
		native.update({ pinned });
		return ok(null);
	},
	async refreshUserCard() {
		native.retries++;
		native.update({ profile_status: 'loading', error: null });
		return ok(null);
	},
	async openUserCard(target: any) {
		native.openedCards.push(target);
		return ok(null);
	},
	async getChatFeedContext() {
		return ok({ epoch: 'card-epoch' });
	},
	async subscribeUserHistory(scope: any, target: any, request: any, onEvent: Channel<any>) {
		activeChannel = onEvent;
		native.subscriptions.push({ scope, target, request });
		const key = scope.type === 'channel' ? scope.channel_login : 'room';
		const seed = params.get('seed');
		let messages = channelHistories.get(key) ?? [];
		let pagination: any = undefined;
		if (seed === 'paginated' && key === 'room') {
			const limit = Math.min(100, preferences.chat.message_limit);
			const slice = persistedArchive.slice(-limit);
			messages = slice.map((item) => item.entry);
			const deletedCount = persistedArchive.filter(
				(item) => item.entry.kind === 'chat' && item.entry.deleted
			).length;
			pagination = {
				oldest_cursor: slice[0]?.entry_id ?? null,
				has_more: persistedArchive.length > slice.length,
				total_count: persistedArchive.length,
				deleted_count: deletedCount
			};
		} else if (seed === 'persisted-empty') {
			messages = [];
			pagination = {
				oldest_cursor: null,
				has_more: false,
				total_count: 0,
				deleted_count: 0
			};
		}
		const emitSnapshot = () => {
			cursor += 1;
			onEvent.onmessage?.({
				cursor,
				event: { type: 'snapshot', messages, pagination }
			});
		};
		if (holdHistory) {
			pendingHistorySnapshots.push(emitSnapshot);
		} else {
			emitSnapshot();
		}
		return ok(null);
	},
	async loadOlderUserHistory(request: any) {
		if (olderLoadDelayMs > 0) {
			await new Promise<void>((resolve) => setTimeout(resolve, olderLoadDelayMs));
		}
		if (failNextOlderLoad) {
			failNextOlderLoad = false;
			native.olderLoads.push({ request, returned: 0, error: true });
			return { status: 'error' as const, error: 'sqlite busy' };
		}
		const limit = Math.max(1, request.limit ?? 100);
		let endIndex = persistedArchive.length;
		if (request.before_cursor?.type === 'entry_id') {
			endIndex = persistedArchive.findIndex(
				(item) => item.entry_id >= request.before_cursor.entry_id
			);
			if (endIndex < 0) endIndex = persistedArchive.length;
		} else if (request.before_cursor?.type === 'message') {
			const idx = persistedArchive.findIndex(
				(item) =>
					item.entry.kind === request.before_cursor.kind &&
					item.entry.message_id === request.before_cursor.message_id
			);
			endIndex = idx >= 0 ? idx : 0;
		}
		const startIndex = Math.max(0, endIndex - limit);
		const slice = persistedArchive.slice(startIndex, endIndex);
		const page = {
			entries: slice.map((item) => ({ ...item.entry, index: 0, channel_sequence: 0 })),
			next_cursor: slice[0]?.entry_id ?? null,
			has_more: startIndex > 0,
			timestamp_format: { locale: 'en', style: 'short', time_zone_revision: 0 }
		};
		native.olderLoads.push({ request, returned: page.entries.length });
		return ok(page);
	},
	async acknowledgeChat(_request: any, acknowledgedCursor: number) {
		native.acks.push(acknowledgedCursor);
		return ok(null);
	},
	async unsubscribeChat() {
		native.unsubscribes += 1;
		return ok(null);
	}
};
export const getCurrentWindow = () => ({
	label: 'user-card-1',
	async listen(_event: string, callback: (event: { payload: any }) => void) {
		callbacks.add(callback);
		return () => callbacks.delete(callback);
	},
	async close() {
		native.closes++;
	},
	async setTitle(title: string) {
		native.titles.push(title);
	}
});
export const appSettings = { ready: true, initialized: Promise.resolve() };
export const getNormalizedAppSettings = () => preferences;
export const openUrl = async (url: string) => {
	native.urls.push(url);
};
export const appErrors = {
	capture(error: unknown) {
		native.errors.push(String(error));
	}
};
export default {
	debug() {},
	info() {},
	warn() {},
	error() {}
};
