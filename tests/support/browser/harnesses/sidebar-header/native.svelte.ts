/* eslint-disable @typescript-eslint/no-explicit-any, svelte/prefer-svelte-reactivity */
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
	url: new URL(params.get('path') ?? '/app/chat/twitch/maya', 'http://localhost')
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

export class SyncedState {
	obj: any = $state({});
	ready = $state(true);
	initialized = Promise.resolve();
	constructor(key: string, fallback: any) {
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
	close() {
		return Promise.resolve();
	}
}

export const appErrors = {
	capture() {}
};
export const goto = (path: string) => {
	sidebarNative.navigations.push(path);
	page.url = new URL(path, 'http://localhost');
};
export const resolve = (value: string) => value;
export default { debug() {}, error() {} };
