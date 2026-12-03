import { check, type DownloadEvent } from '@tauri-apps/plugin-updater';
import { openUrl } from '@tauri-apps/plugin-opener';
import { toast } from 'svelte-sonner';
import { commands } from '$lib/bindings';
import UpdateToast from '$lib/components/update-toast.svelte';
import Logger from '$utils/log';

export type UpdatePhase = 'available' | 'downloading' | 'installing' | 'restarting' | 'error';
export type UpdateErrorStage = 'check' | 'install' | 'release_notes' | 'external_update';
export type UpdateErrorHandler = (error: unknown, stage: UpdateErrorStage) => void;
export type UpdateAction = { kind: 'install' } | { kind: 'external'; label: string; url: string };

export interface UpdateHandle {
	version: string;
	download: (onEvent?: (event: DownloadEvent) => void) => Promise<void>;
	install: () => Promise<void>;
	close?: () => Promise<void>;
}

export interface UpdateToastCopy {
	updateAvailable: (version: string) => string;
	releaseNotes: string;
	dismiss: string;
	update: string;
	downloading: string;
	downloadingProgress: (percent: number) => string;
	installing: string;
	restartingIn: (seconds: number) => string;
	restarting: string;
	installFailed: (error: string) => string;
}

export interface CheckForAppUpdatesOptions {
	withRequest?: <T>(request: () => Promise<T>) => Promise<T>;
	onStatus?: (status: { error: unknown | null; retryInMs?: number }) => void;
	signal?: AbortSignal;
	requestTimeoutMs?: number;
	onError?: UpdateErrorHandler;
	copy?: Partial<UpdateToastCopy>;
	durationMs?: number;
	countdownMs?: number;
	countdownTickMs?: number;
	downloadBeatMs?: number;
	installBeatMs?: number;
	restartingBeatMs?: number;
	openReleaseNotes?: (url: string) => Promise<void>;
	updateAction?: UpdateAction;
	relaunch?: () => Promise<void>;
	isWindows?: boolean;
	now?: () => number;
}

export const UPDATE_TOAST_ID = 'app-update-available';
export const DEFAULT_TOAST_DURATION_MS = 30000;
export const DEFAULT_DOWNLOAD_BEAT_MS = 850;
export const DEFAULT_INSTALL_BEAT_MS = 700;
export const DEFAULT_RESTARTING_BEAT_MS = 300;
export const DEFAULT_RESTART_COUNTDOWN_MS = 5000;
export const DEFAULT_COUNTDOWN_TICK_MS = 50;
export const ERROR_TOAST_DURATION_MS = 6000;

const DEFAULT_UPDATE_ACTION: UpdateAction = { kind: 'install' };

export const DEFAULT_UPDATE_COPY: UpdateToastCopy = {
	updateAvailable: (version) => `Update ${version} available`,
	releaseNotes: 'Release notes',
	dismiss: 'Dismiss',
	update: 'Update',
	downloading: 'Downloading update...',
	downloadingProgress: (percent) => `Downloading update... ${percent}%`,
	installing: 'Installing update...',
	restartingIn: (seconds) => `Restarting in ${seconds}s...`,
	restarting: 'Restarting...',
	installFailed: (error) => `Update failed: ${error}`
};

function resolveCopy(copy?: Partial<UpdateToastCopy>): UpdateToastCopy {
	return {
		updateAvailable: copy?.updateAvailable ?? DEFAULT_UPDATE_COPY.updateAvailable,
		releaseNotes: copy?.releaseNotes ?? DEFAULT_UPDATE_COPY.releaseNotes,
		dismiss: copy?.dismiss ?? DEFAULT_UPDATE_COPY.dismiss,
		update: copy?.update ?? DEFAULT_UPDATE_COPY.update,
		downloading: copy?.downloading ?? DEFAULT_UPDATE_COPY.downloading,
		downloadingProgress: copy?.downloadingProgress ?? DEFAULT_UPDATE_COPY.downloadingProgress,
		installing: copy?.installing ?? DEFAULT_UPDATE_COPY.installing,
		restartingIn: copy?.restartingIn ?? DEFAULT_UPDATE_COPY.restartingIn,
		restarting: copy?.restarting ?? DEFAULT_UPDATE_COPY.restarting,
		installFailed: copy?.installFailed ?? DEFAULT_UPDATE_COPY.installFailed
	};
}

export function detectWindowsDesktop(): boolean {
	if (typeof navigator === 'undefined') return false;
	const ua = navigator.userAgent ?? '';
	const platform = navigator.platform ?? '';
	return /\bWindows\b/i.test(ua) || /^Win/i.test(platform);
}

function formatError(error: unknown): string {
	return error instanceof Error ? error.message : String(error);
}

function downloadProgressPercent(
	downloadedBytes: number,
	contentLength?: number
): number | undefined {
	if (!contentLength || contentLength <= 0) return undefined;
	return Math.min(100, Math.max(0, Math.floor((downloadedBytes / contentLength) * 100)));
}

async function defaultRelaunch(): Promise<void> {
	await commands.relaunchAfterUpdate();
}

export interface UpdateToastControllerOptions {
	update: UpdateHandle;
	releaseUrl: string;
	copy?: Partial<UpdateToastCopy>;
	updateAction?: UpdateAction;
	countdownMs?: number;
	countdownTickMs?: number;
	downloadBeatMs?: number;
	installBeatMs?: number;
	restartingBeatMs?: number;
	openReleaseNotes?: (url: string) => Promise<void>;
	relaunch?: () => Promise<void>;
	onError?: UpdateErrorHandler;
	isWindows?: boolean;
	now?: () => number;
	toastId?: string | number;
	onPersistToast?: () => void;
	onErrorToast?: () => void;
	onDismissToast?: () => void;
}

export class UpdateToastController {
	phase = $state<UpdatePhase>('available');
	version = $state('');
	downloadPercent = $state<number | null>(null);
	remainingMs = $state(DEFAULT_RESTART_COUNTDOWN_MS);
	countdownTotalMs = $state(DEFAULT_RESTART_COUNTDOWN_MS);
	relaunching = $state(false);
	errorMessage = $state<string | null>(null);

	readonly copy: UpdateToastCopy;
	readonly updateAction: UpdateAction;
	readonly primaryActionLabel: string;
	readonly releaseUrl: string;
	readonly toastId: string | number;

	private readonly update: UpdateHandle;
	private readonly openUrlFn: (url: string) => Promise<void>;
	private readonly relaunchFn: () => Promise<void>;
	private readonly onError?: UpdateErrorHandler;
	private readonly isWindows: boolean;
	private readonly nowFn: () => number;
	private readonly countdownTickMs: number;
	private readonly downloadBeatMs: number;
	private readonly installBeatMs: number;
	private readonly restartingBeatMs: number;
	private readonly onPersistToast?: () => void;
	private readonly onErrorToast?: () => void;
	private readonly onDismissToast?: () => void;

	private inFlight = false;
	private disposed = false;
	private resourceClosed = false;
	private beatTimer: ReturnType<typeof setTimeout> | null = null;
	private finishBeat: ((completed: boolean) => void) | null = null;
	private countdownTimer: ReturnType<typeof setInterval> | null = null;
	private lastTickAt = 0;
	private finishCountdown: ((completed: boolean) => void) | null = null;

	remainingSeconds = $derived(this.remainingMs > 0 ? Math.ceil(this.remainingMs / 1000) : 0);
	countdownProgress = $derived(
		this.countdownTotalMs > 0
			? Math.max(0, Math.min(1, this.remainingMs / this.countdownTotalMs))
			: 0
	);
	showReleaseNotes = $derived(
		this.phase === 'downloading' || this.phase === 'installing' || this.phase === 'restarting'
	);
	statusText = $derived.by(() => {
		switch (this.phase) {
			case 'available':
				return this.copy.updateAvailable(this.version);
			case 'downloading':
				return this.downloadPercent === null
					? this.copy.downloading
					: this.copy.downloadingProgress(this.downloadPercent);
			case 'installing':
				return this.copy.installing;
			case 'restarting':
				if (this.relaunching || this.remainingSeconds <= 0) return this.copy.restarting;
				return this.copy.restartingIn(this.remainingSeconds);
			case 'error':
				return this.copy.installFailed(this.errorMessage ?? 'Unknown error');
		}
	});

	constructor(options: UpdateToastControllerOptions) {
		this.update = options.update;
		this.version = options.update.version;
		this.releaseUrl = options.releaseUrl;
		this.copy = resolveCopy(options.copy);
		this.updateAction = options.updateAction ?? DEFAULT_UPDATE_ACTION;
		this.primaryActionLabel =
			this.updateAction.kind === 'external' ? this.updateAction.label : this.copy.update;
		this.countdownTotalMs = Math.max(0, options.countdownMs ?? DEFAULT_RESTART_COUNTDOWN_MS);
		this.remainingMs = this.countdownTotalMs;
		this.countdownTickMs = Math.max(10, options.countdownTickMs ?? DEFAULT_COUNTDOWN_TICK_MS);
		this.downloadBeatMs = Math.max(0, options.downloadBeatMs ?? DEFAULT_DOWNLOAD_BEAT_MS);
		this.installBeatMs = Math.max(0, options.installBeatMs ?? DEFAULT_INSTALL_BEAT_MS);
		this.restartingBeatMs = Math.max(0, options.restartingBeatMs ?? DEFAULT_RESTARTING_BEAT_MS);
		this.openUrlFn = options.openReleaseNotes ?? openUrl;
		this.relaunchFn = options.relaunch ?? defaultRelaunch;
		this.onError = options.onError;
		this.isWindows = options.isWindows ?? detectWindowsDesktop();
		this.nowFn = options.now ?? (() => Date.now());
		this.toastId = options.toastId ?? UPDATE_TOAST_ID;
		this.onPersistToast = options.onPersistToast;
		this.onErrorToast = options.onErrorToast;
		this.onDismissToast = options.onDismissToast;
	}

	async openReleaseNotes(): Promise<void> {
		try {
			await this.openUrlFn(this.releaseUrl);
		} catch (error) {
			if (this.onError) this.onError(error, 'release_notes');
			else Logger.error('Failed to open release notes', error);
		}
	}

	dismiss(): void {
		this.closeResource();
		this.dispose();
		this.onDismissToast?.();
	}

	handleToastClosed(): void {
		if (this.phase === 'available') {
			this.closeResource();
		}
		this.dispose();
	}

	dispose(): void {
		this.disposed = true;
		this.clearBeat(false);
		this.clearCountdown(false);
	}

	async triggerPrimaryAction(): Promise<void> {
		if (this.disposed || this.phase !== 'available') return;

		if (this.updateAction.kind === 'external') {
			try {
				await this.openUrlFn(this.updateAction.url);
			} catch (error) {
				if (this.onError) this.onError(error, 'external_update');
				else Logger.error('Failed to open external update URL', error);
			}
			return;
		}

		if (this.inFlight) return;
		this.inFlight = true;
		this.phase = 'downloading';
		this.downloadPercent = null;
		this.errorMessage = null;
		this.onPersistToast?.();

		let contentLength: number | undefined;
		let downloadedBytes = 0;
		let lastPercent: number | undefined;
		const downloadStartedAt = this.nowFn();

		try {
			await this.update.download((event) => {
				if (this.disposed) return;
				if (event.event === 'Started') {
					contentLength = event.data.contentLength;
					downloadedBytes = 0;
					lastPercent = undefined;
					this.downloadPercent = null;
					return;
				}
				if (event.event === 'Progress') {
					downloadedBytes += event.data.chunkLength;
					const percent = downloadProgressPercent(downloadedBytes, contentLength);
					if (percent !== undefined && percent !== lastPercent) {
						lastPercent = percent;
						this.downloadPercent = percent;
					}
					return;
				}
				this.downloadPercent = 100;
			});

			if (this.disposed) return;

			if (!(await this.waitRemainingBeat(downloadStartedAt, this.downloadBeatMs))) return;

			if (this.isWindows) {
				// On Windows, install() launches NSIS and exits immediately, so run the
				// countdown before install() to preserve the Release notes window.
				const completed = await this.runCountdown();
				if (!completed || this.disposed) return;
				this.phase = 'installing';
				await this.update.install();
				return;
			}

			this.phase = 'installing';
			const installStartedAt = this.nowFn();
			await this.update.install();
			if (this.disposed) return;

			if (!(await this.waitRemainingBeat(installStartedAt, this.installBeatMs))) return;

			const completed = await this.runCountdown();
			if (!completed || this.disposed) return;

			this.relaunching = true;
			if (!(await this.waitBeat(this.restartingBeatMs))) return;
			await this.relaunchFn();
		} catch (error) {
			if (this.disposed) return;
			this.clearBeat(false);
			this.clearCountdown(false);
			if (this.onError) {
				this.onDismissToast?.();
				this.onError(error, 'install');
				return;
			}
			Logger.error('Update install failed', error);
			this.phase = 'error';
			this.errorMessage = formatError(error);
			this.onErrorToast?.();
		} finally {
			this.inFlight = false;
		}
	}

	private closeResource(): void {
		if (this.resourceClosed) return;
		this.resourceClosed = true;
		void this.update.close?.().catch(() => {});
	}

	private flushCountdownElapsed(): void {
		const current = this.nowFn();
		const elapsed = Math.max(0, current - this.lastTickAt);
		this.lastTickAt = current;
		this.remainingMs = Math.max(0, this.remainingMs - elapsed);
	}

	private clearCountdown(completed: boolean): void {
		if (this.countdownTimer !== null) {
			clearInterval(this.countdownTimer);
			this.countdownTimer = null;
		}
		const resolve = this.finishCountdown;
		this.finishCountdown = null;
		resolve?.(completed);
	}

	private clearBeat(completed: boolean): void {
		if (this.beatTimer !== null) {
			clearTimeout(this.beatTimer);
			this.beatTimer = null;
		}
		const resolve = this.finishBeat;
		this.finishBeat = null;
		resolve?.(completed);
	}

	private waitBeat(ms: number): Promise<boolean> {
		if (this.disposed) return Promise.resolve(false);
		if (ms <= 0) return Promise.resolve(true);

		this.clearBeat(false);
		return new Promise<boolean>((resolve) => {
			this.finishBeat = resolve;
			this.beatTimer = setTimeout(() => {
				this.clearBeat(!this.disposed);
			}, ms);
		});
	}

	private waitRemainingBeat(startedAt: number, minimumMs: number): Promise<boolean> {
		const elapsed = Math.max(0, this.nowFn() - startedAt);
		return this.waitBeat(Math.max(0, minimumMs - elapsed));
	}

	private runCountdown(): Promise<boolean> {
		this.phase = 'restarting';
		this.relaunching = false;
		this.remainingMs = this.countdownTotalMs;

		if (this.countdownTotalMs <= 0) {
			return Promise.resolve(true);
		}

		this.lastTickAt = this.nowFn();

		return new Promise<boolean>((resolve) => {
			this.finishCountdown = resolve;
			this.countdownTimer = setInterval(() => {
				if (this.disposed) {
					this.clearCountdown(false);
					return;
				}
				this.flushCountdownElapsed();
				if (this.remainingMs <= 0) {
					this.clearCountdown(true);
				}
			}, this.countdownTickMs);
		});
	}
}

export async function checkForAppUpdates(
	releaseUrl: string,
	options: CheckForAppUpdatesOptions = {}
): Promise<UpdateToastController | null> {
	const duration = options.durationMs ?? DEFAULT_TOAST_DURATION_MS;
	let update: UpdateHandle | null | undefined;
	let attempt = 0;
	let lastLog = Number.NEGATIVE_INFINITY;

	while (!options.signal?.aborted) {
		try {
			const request = () =>
				options.signal?.aborted
					? Promise.resolve(null)
					: check({ timeout: options.requestTimeoutMs ?? 30000 });
			update = await (options.withRequest ? options.withRequest(request) : request());
			if (options.signal?.aborted) {
				await update?.close?.();
				return null;
			}
			options.onStatus?.({ error: null });
			break;
		} catch (error) {
			if (options.signal?.aborted) return null;
			const retryInMs =
				Math.min(15000 * 2 ** Math.min(attempt++, 5), 300000) + Math.floor(Math.random() * 1000);
			options.onStatus?.({ error, retryInMs });
			if (Date.now() - lastLog >= 300000) {
				Logger.warn(
					'Update check unavailable; retrying in the background.',
					{ attempts: attempt },
					formatError(error)
				);
				lastLog = Date.now();
			}
			if (options.onError) {
				options.onError(error, 'check');
				return null;
			}
			await new Promise<void>((resolve) => {
				const finish = () => {
					clearTimeout(timer);
					options.signal?.removeEventListener('abort', finish);
					resolve();
				};
				const timer = setTimeout(finish, retryInMs);
				options.signal?.addEventListener('abort', finish, { once: true });
				if (options.signal?.aborted) finish();
			});
		}
	}

	if (options.signal?.aborted) return null;

	if (!update) {
		Logger.info('No update available');
		return null;
	}

	Logger.info('Update available!', update);

	const toastId = UPDATE_TOAST_ID;

	const renderToast = (
		ctrl: UpdateToastController,
		toastDuration: number,
		dismissible: boolean
	) => {
		toast.custom(UpdateToast, {
			id: toastId,
			duration: toastDuration,
			dismissible,
			dismissable: dismissible,
			onDismiss: () => ctrl.handleToastClosed(),
			onAutoClose: () => ctrl.handleToastClosed(),
			componentProps: { controller: ctrl }
		});
	};

	const controller = new UpdateToastController({
		update,
		releaseUrl,
		copy: options.copy,
		updateAction: options.updateAction,
		countdownMs: options.countdownMs,
		countdownTickMs: options.countdownTickMs,
		downloadBeatMs: options.downloadBeatMs,
		installBeatMs: options.installBeatMs,
		restartingBeatMs: options.restartingBeatMs,
		openReleaseNotes: options.openReleaseNotes,
		relaunch: options.relaunch,
		onError: options.onError,
		isWindows: options.isWindows,
		now: options.now,
		toastId,
		onPersistToast: () => renderToast(controller, Number.POSITIVE_INFINITY, false),
		onErrorToast: () => renderToast(controller, ERROR_TOAST_DURATION_MS, true),
		onDismissToast: () => toast.dismiss(toastId)
	});

	renderToast(controller, duration, true);

	options.signal?.addEventListener(
		'abort',
		() => {
			if (controller.phase === 'available') {
				controller.dismiss();
			} else {
				controller.dispose();
			}
		},
		{ once: true }
	);

	return controller;
}
