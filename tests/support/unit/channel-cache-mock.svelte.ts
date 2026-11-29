/* eslint-disable svelte/prefer-svelte-reactivity */
import type { ChannelCache } from '$lib/bindings';

export function createChannelCacheMock() {
	let ready = $state(true);
	let obj = $state<ChannelCache>({
		channels: {},
		load_state: 'idle',
		last_refreshed_at: null
	});

	return {
		get ready() {
			return ready;
		},
		set ready(value: boolean) {
			ready = value;
		},
		get obj() {
			return obj;
		},
		set obj(value: ChannelCache) {
			obj = value;
		},
		initialized: Promise.resolve(),
		close: () => Promise.resolve()
	};
}

export function createPageMock() {
	let url = $state(new URL('http://localhost/app'));
	return {
		get url() {
			return url;
		},
		set url(value: URL) {
			url = value;
		}
	};
}
