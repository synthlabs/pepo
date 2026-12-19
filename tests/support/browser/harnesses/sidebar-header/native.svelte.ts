/* eslint-disable @typescript-eslint/no-explicit-any, svelte/prefer-svelte-reactivity */
import { mockNavigation } from '../../mock-navigation.svelte.ts';
const params = new URLSearchParams(location.search);

const defaultChannel = {
	broadcaster_id: '1',
	login: 'maya',
	display_name: 'Maya',
	profile_image_url: '',
	is_live: true,
	is_partner: true,
	is_followed: true,
	is_joined: true,
	is_watched: false,
	stream: null
};

const initialCache =
	params.get('cache') === 'loading'
		? { channels: {}, load_state: 'loading', last_refreshed_at: null }
		: params.get('cache') === 'error'
			? { channels: {}, load_state: 'error', last_refreshed_at: null }
			: params.get('cache') === 'empty'
				? { channels: {}, load_state: 'ready', last_refreshed_at: 1700000000000 }
				: {
						channels: { maya: defaultChannel },
						load_state: 'ready',
						last_refreshed_at: 1700000000000
					};

export const page = $state({
	url: new URL(params.get('path') ?? '/app/chat/twitch/maya', 'http://localhost'),
	state: {} as App.PageState
});

export const sidebarNative: any = ((window as any).sidebarNative = {
	navigations: [] as string[],
	networkOpens: 0,
	cache: null as any,
	setPath(pathname: string) {
		page.url = new URL(pathname, 'http://localhost');
	},
	setCache(next: any) {
		if (this.cache) this.cache.obj = { providers: { twitch: structuredClone(next) } };
	},
	setReady(ready: boolean) {
		if (this.cache) this.cache.ready = ready;
	}
});

export const commands = {
	logout: async () => ({ status: 'ok', data: null })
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
		if (key === 'auth_state') {
			this.obj = {
				phase: 'authorized',
				device_code: '',
				verification_uri: '',
				token: { user_id: '2', login: 'jerod', profile_image_url: '' }
			};
		} else if (key === 'channel_cache') {
			this.obj = { providers: { twitch: structuredClone(initialCache) } };
			sidebarNative.cache = this;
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

export const appErrors = {
	capture() {}
};
export const { goto, afterNavigate } = mockNavigation(page, (path) => {
	sidebarNative.navigations.push(path);
	page.url = new URL(path, 'http://localhost');
	page.state = {};
});
export const resolve = (value: string) => (value.startsWith('/') ? value : '/' + value);
export default { debug() {}, error() {} };
