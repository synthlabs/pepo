/* eslint-disable @typescript-eslint/no-explicit-any */
import type { DownloadEvent } from '@tauri-apps/plugin-updater';

const searchParams =
	typeof window !== 'undefined'
		? new URLSearchParams(window.location.search)
		: new URLSearchParams();

export const startupMode = searchParams.get('mode') === 'startup';
const windowLabel = searchParams.get('window') || 'main';
const availableParam = searchParams.get('available');
const deferCheck = searchParams.get('deferCheck') === '1';

if (startupMode && typeof window !== 'undefined') {
	window.__TAURI_INTERNALS__ = {};
}

export const startupRoute = $state({ pathname: '/' });

let downloadCallback: ((event: DownloadEvent) => void) | null = null;
let resolveDownload: (() => void) | null = null;
let rejectDownload: ((error: Error) => void) | null = null;
let resolveInstall: (() => void) | null = null;
let rejectInstall: ((error: Error) => void) | null = null;
let resolveDeferredCheck: ((version: string | null) => void) | null = null;
let leaseSeq = 0;
let closeRequestedHandlers: Array<
	(event: { preventDefault(): void; isPreventDefault(): boolean }) => void | Promise<void>
> = [];

function createUpdateHandle(version: string) {
	return {
		version,
		download(onEvent?: (event: DownloadEvent) => void) {
			updateNative.downloadCalls += 1;
			downloadCallback = onEvent ?? null;
			return new Promise<void>((resolve, reject) => {
				resolveDownload = resolve;
				rejectDownload = reject;
			});
		},
		install(options?: unknown) {
			updateNative.installCalls += 1;
			updateNative.installOptions.push(options ?? null);
			return new Promise<void>((resolve, reject) => {
				resolveInstall = resolve;
				rejectInstall = reject;
			});
		},
		async close() {
			updateNative.closeCalls += 1;
		}
	};
}

export const updateNative: any = (window.updateNative = {
	ready: false,
	version:
		availableParam && availableParam !== 'none'
			? availableParam
			: startupMode
				? '0.2.38'
				: '0.2.35',
	windowLabel,
	startupMode,
	checkCalls: 0,
	checkCompleted: false,
	backgroundLeasesStarted: 0,
	backgroundLeasesEnded: 0,
	openedUrls: [] as string[],
	logs: [] as string[],
	relaunchCalls: 0,
	prepareExitCalls: 0,
	closeCalls: 0,
	installCalls: 0,
	installOptions: [] as Array<unknown>,
	downloadCalls: 0,
	closeHookRegisterCalls: 0,
	closeHookUnlistenCalls: 0,
	windowDestroyCalls: 0,
	controller: null as any,
	triggerCheck: null as ((options?: Record<string, unknown>) => Promise<void>) | null,
	navigate(pathname: string) {
		startupRoute.pathname = pathname;
	},
	resolveCheck(version: string | null) {
		const resolver = resolveDeferredCheck;
		resolveDeferredCheck = null;
		resolver?.(version);
	},
	emitDownload(event: DownloadEvent) {
		downloadCallback?.(event);
	},
	completeDownload() {
		resolveDownload?.();
		resolveDownload = null;
		rejectDownload = null;
	},
	failDownload(message: string) {
		rejectDownload?.(new Error(message));
		resolveDownload = null;
		rejectDownload = null;
	},
	completeInstall() {
		resolveInstall?.();
		resolveInstall = null;
		rejectInstall = null;
	},
	failInstall(message: string) {
		rejectInstall?.(new Error(message));
		resolveInstall = null;
		rejectInstall = null;
	},
	async requestClose() {
		let prevented = false;
		const evt = {
			preventDefault() {
				prevented = true;
			},
			isPreventDefault() {
				return prevented;
			}
		};
		for (const handler of [...closeRequestedHandlers]) {
			await handler(evt);
		}
		if (!prevented) {
			updateNative.windowDestroyCalls += 1;
		}
	}
});

export async function check() {
	updateNative.checkCalls += 1;
	if (deferCheck) {
		const version = await new Promise<string | null>((resolve) => {
			resolveDeferredCheck = resolve;
		});
		updateNative.checkCompleted = true;
		return version ? createUpdateHandle(version) : null;
	}
	updateNative.checkCompleted = true;
	if (availableParam === 'none') {
		return null;
	}
	return createUpdateHandle(updateNative.version);
}

export async function openUrl(url: string) {
	updateNative.openedUrls.push(url);
}

export async function relaunch() {
	updateNative.relaunchCalls += 1;
}

export function getCurrentWindow() {
	return {
		label: windowLabel,
		async setTheme() {},
		async onCloseRequested(
			handler: (event: {
				preventDefault(): void;
				isPreventDefault(): boolean;
			}) => void | Promise<void>
		) {
			updateNative.closeHookRegisterCalls += 1;
			closeRequestedHandlers.push(handler);
			return () => {
				updateNative.closeHookUnlistenCalls += 1;
				closeRequestedHandlers = closeRequestedHandlers.filter((item) => item !== handler);
			};
		}
	};
}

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

export const commands = {
	async prepareForUpdateExit() {
		updateNative.prepareExitCalls += 1;
		return { status: 'ok' as const, data: null };
	},
	async relaunchAfterUpdate() {
		updateNative.relaunchCalls += 1;
		return { status: 'ok' as const, data: null };
	},
	async beginBackgroundRequest() {
		updateNative.backgroundLeasesStarted += 1;
		return { status: 'ok' as const, data: ++leaseSeq };
	},
	async endBackgroundRequest() {
		updateNative.backgroundLeasesEnded += 1;
		return { status: 'ok' as const, data: null };
	}
};

export async function invoke() {
	return null;
}

export async function listen() {
	return () => {};
}

export async function emit() {}

export async function trace() {}
export async function debug() {}
export async function info(message?: unknown) {
	if (typeof message === 'string') updateNative.logs.push(message);
}
export async function warn() {}
export async function error() {}

export default {
	debug() {},
	info(message?: unknown) {
		if (typeof message === 'string') updateNative.logs.push(message);
	},
	warn() {},
	error() {}
};
