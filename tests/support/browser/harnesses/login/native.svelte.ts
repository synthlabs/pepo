/* eslint-disable @typescript-eslint/no-explicit-any */
export const resolve = (value: string) => (value.startsWith('/') ? value : '/' + value);

const HANDOFF_ENABLED =
	typeof window !== 'undefined' &&
	new URLSearchParams(window.location.search).get('handoff') === '1';

export const loginRoute = $state({ pathname: '/' });

export const loginNative: any = (window.loginNative = {
	ready: false,
	authStore: null as any,
	quickLoginCalls: 0,
	interactiveLoginCalls: 0,
	cancelCalls: 0,
	openedUrls: [] as string[],
	openUrlError: null as string | null,
	navigations: [] as string[],
	copiedTexts: [] as string[],
	pendingLogins: [] as Array<(result: any) => void>,
	setAuth(patch: Record<string, unknown>) {
		if (!loginNative.authStore) return;
		Object.assign(loginNative.authStore.obj, patch);
	},
	resolveNextLogin(result: any) {
		const resolver = loginNative.pendingLogins.shift();
		if (resolver) resolver(result);
	}
});

Object.defineProperty(navigator, 'clipboard', {
	configurable: true,
	value: {
		writeText: async (text: string) => {
			loginNative.copiedTexts.push(text);
		}
	}
});

export const goto = async (path: string) => {
	loginNative.navigations.push(path);
	if (HANDOFF_ENABLED) {
		loginRoute.pathname = path;
	}
};

export const openUrl = async (url: string) => {
	if (loginNative.openUrlError) {
		throw new Error(loginNative.openUrlError);
	}
	loginNative.openedUrls.push(url);
};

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
		if (key === 'auth_state') {
			loginNative.authStore = this;
			loginNative.ready = true;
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
	let store = sharedStores[key];
	if (!store) {
		store = new SyncedState(key, fallback);
		sharedStores[key] = store;
	}
	return store;
}

export const useSyncedState = acquireSyncedState;

export async function closeAllSyncedStates() {
	for (const key of Object.keys(sharedStores)) {
		delete sharedStores[key];
	}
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

const QUICK_AUTHORIZED =
	typeof window !== 'undefined' &&
	new URLSearchParams(window.location.search).get('quick') === 'authorized';
const QUICK_TOKEN = {
	access_token: 'access',
	client_id: 'client',
	login: 'jerod',
	user_id: '42',
	refresh_token: 'refresh',
	expires_in: 3600,
	profile_image_url: ''
};

export const commands = {
	login: (quick: boolean) => {
		if (quick) {
			loginNative.quickLoginCalls += 1;
			if (QUICK_AUTHORIZED) {
				loginNative.setAuth({
					phase: 'authorized',
					device_code: '',
					verification_uri: '',
					token: QUICK_TOKEN
				});
				return Promise.resolve({ status: 'ok', data: { kind: 'authorized', token: QUICK_TOKEN } });
			}
			return Promise.resolve({ status: 'error', error: 'no valid token' });
		}
		loginNative.interactiveLoginCalls += 1;
		return new Promise((resolveLogin) => {
			loginNative.pendingLogins.push(resolveLogin);
		});
	},
	cancelLogin: async () => {
		loginNative.cancelCalls += 1;
		if (loginNative.authStore) {
			const phase = loginNative.authStore.obj.phase;
			if (
				phase === 'waitingForDeviceCode' ||
				phase === 'showingDeviceCode' ||
				phase === 'waitingForAuth'
			) {
				loginNative.setAuth({
					phase: 'unauthorized',
					device_code: '',
					verification_uri: '',
					token: null
				});
			}
		}
		return { status: 'ok', data: null };
	},
	getNetworkStatus: async () => ({ revision: 0, issues: [] }),
	retryNetworkOperation: async () => {}
};

export async function listen() {
	return () => {};
}

export const appErrors = {
	capture() {},
	openReport() {}
};

const noop = () => {};
export const info = noop;
export const warn = noop;
export const error = noop;
export const debug = noop;
export const trace = noop;
export default { info, warn, error, debug, trace };
