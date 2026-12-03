/* eslint-disable @typescript-eslint/no-explicit-any */
export const resolve = (value: string) => value;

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
};

export const openUrl = async (url: string) => {
	if (loginNative.openUrlError) {
		throw new Error(loginNative.openUrlError);
	}
	loginNative.openedUrls.push(url);
};

export class SyncedState {
	obj: any = $state({});
	ready = $state(true);
	initialized = Promise.resolve();

	constructor(key: string, fallback: any) {
		this.obj = structuredClone(fallback ?? {});
		if (key === 'auth_state') {
			loginNative.authStore = this;
			loginNative.ready = true;
		}
	}

	async sync() {
		return true;
	}

	close() {
		return Promise.resolve();
	}
}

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
