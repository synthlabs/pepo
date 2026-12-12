/* eslint-disable @typescript-eslint/no-explicit-any */
import type { DownloadEvent } from '@tauri-apps/plugin-updater';

let downloadCallback: ((event: DownloadEvent) => void) | null = null;
let resolveDownload: (() => void) | null = null;
let rejectDownload: ((error: Error) => void) | null = null;
let resolveInstall: (() => void) | null = null;
let rejectInstall: ((error: Error) => void) | null = null;

export const updateNative: any = (window.updateNative = {
	ready: false,
	version: '0.2.35',
	openedUrls: [] as string[],
	relaunchCalls: 0,
	closeCalls: 0,
	installCalls: 0,
	downloadCalls: 0,
	controller: null as any,
	triggerCheck: null as ((options?: Record<string, unknown>) => Promise<void>) | null,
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
	}
});

export async function check() {
	return {
		version: updateNative.version,
		download(onEvent?: (event: DownloadEvent) => void) {
			updateNative.downloadCalls += 1;
			downloadCallback = onEvent ?? null;
			return new Promise<void>((resolve, reject) => {
				resolveDownload = resolve;
				rejectDownload = reject;
			});
		},
		install() {
			updateNative.installCalls += 1;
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

export async function openUrl(url: string) {
	updateNative.openedUrls.push(url);
}

export async function relaunch() {
	updateNative.relaunchCalls += 1;
}

export const commands = {
	async relaunchAfterUpdate() {
		updateNative.relaunchCalls += 1;
		return null;
	}
};

export async function trace() {}
export async function debug() {}
export async function info() {}
export async function warn() {}
export async function error() {}

export default {
	debug() {},
	info() {},
	warn() {},
	error() {}
};
