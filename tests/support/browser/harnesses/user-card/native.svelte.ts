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

let activeChannel: Channel<any> | null = null;
let cursor = 100;
let manualResized = false;
let holdResize = false;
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
		const messages = channelHistories.get(key) ?? [];
		const emitSnapshot = () => {
			cursor += 1;
			onEvent.onmessage?.({
				cursor,
				event: { type: 'snapshot', messages }
			});
		};
		if (holdHistory) {
			pendingHistorySnapshots.push(emitSnapshot);
		} else {
			emitSnapshot();
		}
		return ok(null);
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
