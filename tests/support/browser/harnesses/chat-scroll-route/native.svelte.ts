/* eslint-disable @typescript-eslint/no-explicit-any */
import { DEFAULT_APP_SETTINGS } from '#lib/settings.ts';

const initialSettings = structuredClone(DEFAULT_APP_SETTINGS);
initialSettings.chat.batch_live_messages = false;
export const settings = $state(initialSettings);
export const page = { params: { provider: 'twitch', id: 'fixture' } };
export const authState = {
	obj: { phase: 'authorized', token: { login: 'fixture', user_id: '1' } }
};
export const getNormalizedAppSettings = () => settings;
export const native: { settings: typeof settings; feed: any } = { settings, feed: null };
export const listen = async () => () => {};
const sharedStores: Record<string, SyncedState> = {};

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
	let store = sharedStores[key];
	if (!store) {
		store = new SyncedState(key, fallback);
		sharedStores[key] = store;
	}
	return store;
}

export const useSyncedState = acquireSyncedState;

export async function closeAllSyncedStates() {
	for (const key of Object.keys(sharedStores)) delete sharedStores[key];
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
export class Channel {
	onmessage: (message: any) => void;
	constructor(callback: (message: any) => void) {
		this.onmessage = callback;
	}
}
export const invoke = async (command: string) => {
	throw new Error('Unexpected native invoke in scroll fixture: ' + command);
};
export const commands = {
	getChatFeedContext: async () => ({ status: 'ok', data: { epoch: 'scroll-page' } }),
	subscribeChat: async (
		channel: string,
		request: unknown,
		sink: { onmessage: (msg: any) => void }
	) => {
		native.feed = { request, onmessage: sink.onmessage };
		sink.onmessage({ cursor: 0, event: { type: 'snapshot', messages: [] } });
		return {
			status: 'ok',
			data: { broadcaster_id: '1', broadcaster_login: channel, broadcaster_name: 'Fixture' }
		};
	},
	unsubscribeChat: async (request: unknown) => {
		if (native.feed?.request === request) native.feed = null;
	},
	setLiveChatVisibility: async () => ({ status: 'ok', data: null }),
	acknowledgeChat: async () => {},
	loadOlderChannelHistory: async () => ({
		status: 'ok',
		data: {
			entries: [],
			next_cursor: null,
			has_more: false,
			timestamp_format: { locale: 'en', style: 'short', time_zone_revision: 0 }
		}
	}),
	searchEmotes: async () => ({ status: 'ok', data: [] }),
	searchMentionUsers: async () => ({ status: 'ok', data: [] })
};
export default { debug() {}, info() {}, error() {} };
