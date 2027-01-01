import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { DownloadEvent } from '@tauri-apps/plugin-updater';

const mocks = vi.hoisted(() => ({
	check: vi.fn(),
	openUrl: vi.fn(),
	prepareForUpdateExit: vi.fn(),
	relaunchAfterUpdate: vi.fn(),
	toastCustom: vi.fn(),
	toastDismiss: vi.fn(),
	logError: vi.fn(),
	logWarn: vi.fn(),
	logInfo: vi.fn()
}));

vi.mock('@tauri-apps/plugin-updater', () => ({
	check: mocks.check
}));

vi.mock('@tauri-apps/plugin-opener', () => ({
	openUrl: mocks.openUrl
}));

vi.mock('@tauri-apps/plugin-process', () => ({
	relaunch: vi.fn()
}));

vi.mock('#lib/bindings.ts', () => ({
	commands: {
		prepareForUpdateExit: mocks.prepareForUpdateExit,
		relaunchAfterUpdate: mocks.relaunchAfterUpdate
	}
}));

vi.mock('svelte-sonner', () => ({
	toast: {
		custom: mocks.toastCustom,
		dismiss: mocks.toastDismiss
	}
}));

vi.mock('$utils/log', () => ({
	default: {
		error: mocks.logError,
		warn: mocks.logWarn,
		info: mocks.logInfo
	}
}));

import { commands } from '#lib/bindings.ts';
import {
	checkForAppUpdates,
	DEFAULT_DOWNLOAD_BEAT_MS,
	DEFAULT_INSTALL_BEAT_MS,
	DEFAULT_RESTART_COUNTDOWN_MS,
	DEFAULT_RESTARTING_BEAT_MS,
	DEFAULT_TOAST_DURATION_MS,
	DEFERRED_TOAST_DURATION_MS,
	ERROR_TOAST_DURATION_MS,
	UPDATE_TOAST_ID,
	type UpdateHandle
} from '$utils/updater';

function createFakeUpdate(overrides: Partial<UpdateHandle> = {}) {
	return {
		version: '0.3.0',
		download: vi.fn<NonNullable<UpdateHandle['download']>>().mockResolvedValue(undefined),
		install: vi.fn<NonNullable<UpdateHandle['install']>>().mockResolvedValue(undefined),
		close: vi.fn<NonNullable<UpdateHandle['close']>>().mockResolvedValue(undefined),
		...overrides
	};
}

describe('checkForAppUpdates & UpdateToastController', () => {
	beforeEach(() => {
		vi.clearAllMocks();
		mocks.openUrl.mockResolvedValue(undefined);
		mocks.prepareForUpdateExit.mockResolvedValue(undefined);
		mocks.relaunchAfterUpdate.mockResolvedValue(null);
	});

	it('does not show a toast when no update is available', async () => {
		mocks.check.mockResolvedValue(null);

		const controller = await checkForAppUpdates('https://example.com/releases/latest');

		expect(controller).toBeNull();
		expect(mocks.toastCustom).not.toHaveBeenCalled();
		expect(mocks.logInfo).toHaveBeenCalledWith('No update available');
	});

	it('retries a failed background check quietly and clears status after recovery', async () => {
		vi.useFakeTimers();
		try {
			mocks.check.mockRejectedValueOnce(new Error('offline')).mockResolvedValueOnce(null);
			const onStatus = vi.fn();
			const completed = checkForAppUpdates('https://example.com/releases/latest', { onStatus });
			await vi.advanceTimersByTimeAsync(16000);
			await completed;

			expect(mocks.check).toHaveBeenCalledTimes(2);
			expect(mocks.check).toHaveBeenLastCalledWith({ timeout: 30000 });
			expect(onStatus).toHaveBeenLastCalledWith({ error: null });
			expect(mocks.logError).not.toHaveBeenCalled();
		} finally {
			vi.useRealTimers();
		}
	});

	it('cancels a pending retry without another update request', async () => {
		vi.useFakeTimers();
		try {
			mocks.check.mockRejectedValue(new Error('offline'));
			const abort = new AbortController();
			const completed = checkForAppUpdates('https://example.com/releases/latest', {
				signal: abort.signal
			});
			await vi.advanceTimersByTimeAsync(0);
			abort.abort();
			await completed;
			await vi.advanceTimersByTimeAsync(300000);
			expect(mocks.check).toHaveBeenCalledOnce();
		} finally {
			vi.useRealTimers();
		}
	});

	it('opens an external update URL without downloading or installing', async () => {
		const update = createFakeUpdate();
		mocks.check.mockResolvedValue(update);

		const controller = await checkForAppUpdates('https://example.com/releases/latest', {
			updateAction: {
				kind: 'external',
				label: 'Update via package manager',
				url: 'https://aur.archlinux.org/packages/pepo-bin'
			}
		});
		expect(controller).not.toBeNull();
		expect(controller!.primaryActionLabel).toBe('Update via package manager');

		await controller!.triggerPrimaryAction();

		expect(mocks.openUrl).toHaveBeenCalledWith('https://aur.archlinux.org/packages/pepo-bin');
		expect(update.download).not.toHaveBeenCalled();
		expect(update.install).not.toHaveBeenCalled();
		expect(mocks.relaunchAfterUpdate).not.toHaveBeenCalled();
	});

	it('dismisses the toast and closes the update resource', async () => {
		const update = createFakeUpdate();
		mocks.check.mockResolvedValue(update);

		const controller = await checkForAppUpdates('https://example.com/releases/latest');
		expect(controller).not.toBeNull();

		controller!.dismiss();

		expect(update.close).toHaveBeenCalledOnce();
		expect(mocks.toastDismiss).toHaveBeenCalledWith(UPDATE_TOAST_ID);
	});

	it('runs download -> install -> 5s countdown -> Restarting beat -> relaunchAfterUpdate on macOS/Linux while keeping Release notes available', async () => {
		vi.useFakeTimers();
		try {
			const order: string[] = [];
			let resolveDownload!: () => void;
			let emitDownloadEvent: ((event: DownloadEvent) => void) | undefined;
			let resolveInstall!: () => void;

			const update = createFakeUpdate({
				download: vi.fn((onEvent) => {
					order.push('download:start');
					emitDownloadEvent = onEvent;
					return new Promise<void>((resolve) => {
						resolveDownload = () => {
							order.push('download:done');
							resolve();
						};
					});
				}),
				install: vi.fn(() => {
					order.push('install:start');
					return new Promise<void>((resolve) => {
						resolveInstall = () => {
							order.push('install:done');
							resolve();
						};
					});
				})
			});
			mocks.relaunchAfterUpdate.mockImplementation(async () => {
				order.push('relaunch');
				return null;
			});
			mocks.check.mockResolvedValue(update);

			const controller = await checkForAppUpdates('https://example.com/releases/latest', {
				isWindows: false,
				relaunch: () => commands.relaunchAfterUpdate()
			});
			expect(controller).not.toBeNull();
			expect(controller!.phase).toBe('available');
			expect(controller!.showReleaseNotes).toBe(false);
			expect(DEFAULT_TOAST_DURATION_MS).toBe(30000);
			expect(mocks.toastCustom).toHaveBeenCalledWith(
				expect.anything(),
				expect.objectContaining({
					id: UPDATE_TOAST_ID,
					duration: 30000,
					dismissible: true
				})
			);

			const runPromise = controller!.triggerPrimaryAction();

			expect(controller!.phase).toBe('downloading');
			expect(controller!.showReleaseNotes).toBe(true);
			expect(controller!.statusText).toBe('Downloading update…');
			expect(mocks.toastCustom).toHaveBeenLastCalledWith(
				expect.anything(),
				expect.objectContaining({
					id: UPDATE_TOAST_ID,
					duration: Number.POSITIVE_INFINITY,
					dismissible: false
				})
			);

			emitDownloadEvent?.({ event: 'Started', data: { contentLength: 100 } });
			emitDownloadEvent?.({ event: 'Progress', data: { chunkLength: 42 } });
			expect(controller!.downloadPercent).toBe(42);
			expect(controller!.statusText).toBe('Downloading update… 42%');

			await controller!.openReleaseNotes();
			expect(mocks.openUrl).toHaveBeenCalledTimes(1);

			// Download finishes quickly after 100ms -> holds remaining 750ms download beat.
			await vi.advanceTimersByTimeAsync(100);
			emitDownloadEvent?.({ event: 'Finished' });
			resolveDownload();
			await vi.advanceTimersByTimeAsync(0);
			expect(controller!.phase).toBe('downloading');
			expect(controller!.downloadPercent).toBe(100);

			await vi.advanceTimersByTimeAsync(DEFAULT_DOWNLOAD_BEAT_MS - 100 - 1);
			expect(controller!.phase).toBe('downloading');

			await vi.advanceTimersByTimeAsync(1);
			expect(controller!.phase).toBe('installing');
			expect(controller!.showReleaseNotes).toBe(true);
			expect(controller!.statusText).toBe('Installing update…');

			await controller!.openReleaseNotes();
			expect(mocks.openUrl).toHaveBeenCalledTimes(2);

			// Install finishes quickly after 50ms -> holds remaining 650ms install beat.
			await vi.advanceTimersByTimeAsync(50);
			resolveInstall();
			await vi.advanceTimersByTimeAsync(0);
			expect(controller!.phase).toBe('installing');

			await vi.advanceTimersByTimeAsync(DEFAULT_INSTALL_BEAT_MS - 50 - 1);
			expect(controller!.phase).toBe('installing');

			await vi.advanceTimersByTimeAsync(1);
			expect(controller!.phase).toBe('restarting');
			expect(controller!.showReleaseNotes).toBe(true);
			expect(controller!.remainingMs).toBe(DEFAULT_RESTART_COUNTDOWN_MS);
			expect(controller!.statusText).toBe('Restarting in 5s…');
			expect(mocks.relaunchAfterUpdate).not.toHaveBeenCalled();

			await vi.advanceTimersByTimeAsync(2000);
			expect(controller!.remainingSeconds).toBe(3);
			expect(controller!.statusText).toBe('Restarting in 3s…');

			await controller!.openReleaseNotes();
			expect(mocks.openUrl).toHaveBeenCalledTimes(3);

			// At 0s, shows "Restarting…" for 300ms before calling relaunchAfterUpdate.
			await vi.advanceTimersByTimeAsync(3000);
			expect(controller!.relaunching).toBe(true);
			expect(controller!.statusText).toBe('Restarting…');
			expect(mocks.relaunchAfterUpdate).not.toHaveBeenCalled();

			await vi.advanceTimersByTimeAsync(DEFAULT_RESTARTING_BEAT_MS - 1);
			expect(mocks.relaunchAfterUpdate).not.toHaveBeenCalled();

			await vi.advanceTimersByTimeAsync(1);
			await runPromise;

			expect(order).toEqual([
				'download:start',
				'download:done',
				'install:start',
				'install:done',
				'relaunch'
			]);
			expect(mocks.relaunchAfterUpdate).toHaveBeenCalledOnce();
		} finally {
			vi.useRealTimers();
		}
	});

	it('does not add extra dwell padding when download and install already exceed their minimum beats', async () => {
		vi.useFakeTimers();
		try {
			let resolveDownload!: () => void;
			let resolveInstall!: () => void;
			const update = createFakeUpdate({
				download: vi.fn(
					() =>
						new Promise<void>((resolve) => {
							resolveDownload = resolve;
						})
				),
				install: vi.fn(
					() =>
						new Promise<void>((resolve) => {
							resolveInstall = resolve;
						})
				)
			});
			mocks.check.mockResolvedValue(update);

			const controller = await checkForAppUpdates('https://example.com/releases/latest', {
				isWindows: false,
				relaunch: () => commands.relaunchAfterUpdate(),
				countdownMs: 1000,
				restartingBeatMs: 300
			});

			const runPromise = controller!.triggerPrimaryAction();

			// Slow download (1200ms > 850ms) advances straight to installing.
			await vi.advanceTimersByTimeAsync(1200);
			resolveDownload();
			await vi.advanceTimersByTimeAsync(0);
			expect(controller!.phase).toBe('installing');

			// Slow install (900ms > 700ms) advances straight to restarting countdown.
			await vi.advanceTimersByTimeAsync(900);
			resolveInstall();
			await vi.advanceTimersByTimeAsync(0);
			expect(controller!.phase).toBe('restarting');
			expect(controller!.remainingMs).toBe(1000);

			await vi.advanceTimersByTimeAsync(1000 + 300);
			await runPromise;
			expect(mocks.relaunchAfterUpdate).toHaveBeenCalledOnce();
		} finally {
			vi.useRealTimers();
		}
	});

	it('runs download (with beat) -> 5s countdown -> install on Windows before NSIS exits', async () => {
		vi.useFakeTimers();
		try {
			const order: string[] = [];
			const update = createFakeUpdate({
				download: vi.fn(async () => {
					order.push('download');
				}),
				install: vi.fn(async () => {
					order.push('install');
				})
			});
			mocks.check.mockResolvedValue(update);

			const controller = await checkForAppUpdates('https://example.com/releases/latest', {
				isWindows: true,
				countdownMs: 5000
			});
			expect(controller).not.toBeNull();

			const runPromise = controller!.triggerPrimaryAction();
			await vi.advanceTimersByTimeAsync(0);
			expect(controller!.phase).toBe('downloading');

			await vi.advanceTimersByTimeAsync(DEFAULT_DOWNLOAD_BEAT_MS);
			expect(controller!.phase).toBe('restarting');
			expect(controller!.showReleaseNotes).toBe(true);
			expect(update.install).not.toHaveBeenCalled();

			await vi.advanceTimersByTimeAsync(4900);
			expect(update.install).not.toHaveBeenCalled();

			await vi.advanceTimersByTimeAsync(100);
			await runPromise;

			expect(order).toEqual(['download', 'install']);
			expect(mocks.relaunchAfterUpdate).not.toHaveBeenCalled();
		} finally {
			vi.useRealTimers();
		}
	});

	it('transitions to error state immediately without waiting for stage beats when install fails', async () => {
		vi.useFakeTimers();
		try {
			const update = createFakeUpdate({
				install: vi.fn().mockRejectedValue(new Error('permission denied'))
			});
			mocks.check.mockResolvedValue(update);

			const controller = await checkForAppUpdates('https://example.com/releases/latest', {
				isWindows: false,
				relaunch: () => commands.relaunchAfterUpdate()
			});

			const runPromise = controller!.triggerPrimaryAction();
			await vi.advanceTimersByTimeAsync(DEFAULT_DOWNLOAD_BEAT_MS);
			await runPromise;

			expect(controller!.phase).toBe('error');
			expect(controller!.showReleaseNotes).toBe(false);
			expect(controller!.statusText).toBe('Update failed: permission denied');
			expect(mocks.toastCustom).toHaveBeenLastCalledWith(
				expect.anything(),
				expect.objectContaining({
					id: UPDATE_TOAST_ID,
					duration: ERROR_TOAST_DURATION_MS,
					dismissible: true
				})
			);
		} finally {
			vi.useRealTimers();
		}
	});

	it('defers restart during countdown on macOS/Linux without calling relaunchAfterUpdate', async () => {
		vi.useFakeTimers();
		try {
			const update = createFakeUpdate();
			mocks.check.mockResolvedValue(update);

			const controller = await checkForAppUpdates('https://example.com/releases/latest', {
				isWindows: false,
				relaunch: () => commands.relaunchAfterUpdate(),
				beforeDeferredInstall: () => commands.prepareForUpdateExit()
			});

			const runPromise = controller!.triggerPrimaryAction();
			await vi.advanceTimersByTimeAsync(DEFAULT_DOWNLOAD_BEAT_MS + DEFAULT_INSTALL_BEAT_MS);
			expect(controller!.phase).toBe('restarting');
			expect(controller!.canDeferRestart).toBe(true);

			controller!.deferRestart();
			await runPromise;

			expect(controller!.phase).toBe('deferred');
			expect(controller!.showReleaseNotes).toBe(true);
			expect(controller!.statusText).toBe('Update will finish on exit');
			expect(mocks.toastCustom).toHaveBeenLastCalledWith(
				expect.anything(),
				expect.objectContaining({
					id: UPDATE_TOAST_ID,
					duration: DEFERRED_TOAST_DURATION_MS,
					dismissible: true
				})
			);
			expect(mocks.relaunchAfterUpdate).not.toHaveBeenCalled();
			expect(mocks.prepareForUpdateExit).not.toHaveBeenCalled();
			expect(update.install).toHaveBeenCalledOnce();
			expect(update.close).toHaveBeenCalledOnce();
		} finally {
			vi.useRealTimers();
		}
	});

	it('prepares runtime and runs Windows install with restartAfterInstall: false when closing after deferral', async () => {
		vi.useFakeTimers();
		try {
			const order: string[] = [];
			const update = createFakeUpdate({
				download: vi.fn().mockResolvedValue(undefined),
				install: vi.fn().mockImplementation(async () => {
					order.push('install');
				})
			});
			mocks.prepareForUpdateExit.mockImplementation(async () => {
				order.push('prepare');
			});
			mocks.check.mockResolvedValue(update);

			let onClose: (() => Promise<void>) | null = null;
			const unlisten = vi.fn();

			const controller = await checkForAppUpdates('https://example.com/releases/latest', {
				isWindows: true,
				beforeDeferredInstall: () => commands.prepareForUpdateExit(),
				registerDeferredCloseHook: (handler) => {
					onClose = handler;
					return unlisten;
				}
			});

			const runPromise = controller!.triggerPrimaryAction();
			await vi.advanceTimersByTimeAsync(DEFAULT_DOWNLOAD_BEAT_MS);
			expect(controller!.phase).toBe('restarting');

			controller!.deferRestart();
			await runPromise;

			expect(controller!.phase).toBe('deferred');
			expect(controller!.deferredInstallReady).toBe(true);
			expect(update.install).not.toHaveBeenCalled();
			expect(onClose).not.toBeNull();

			controller!.handleToastClosed();
			await onClose!();

			expect(order).toEqual(['prepare', 'install']);
			expect(update.install).toHaveBeenCalledWith({ restartAfterInstall: false });
			expect(unlisten).toHaveBeenCalledOnce();
			expect(mocks.relaunchAfterUpdate).not.toHaveBeenCalled();
		} finally {
			vi.useRealTimers();
		}
	});
});
