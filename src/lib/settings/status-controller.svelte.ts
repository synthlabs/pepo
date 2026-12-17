import type { SettingsSaveKind, SettingsSnapshot } from '#lib/settings/autosave.ts';
import {
	DEFAULT_CHECK_DRAW_MS,
	DEFAULT_SAVED_DWELL_MS,
	DEFAULT_SAVED_HOLD_MS,
	DEFAULT_SPINNER_DELAY_MS,
	DEFAULT_WORKING_BEAT_MS,
	remainingBeatMs
} from '$utils/motion';

export {
	DEFAULT_CHECK_DRAW_MS,
	DEFAULT_SAVED_DWELL_MS,
	DEFAULT_SAVED_HOLD_MS,
	DEFAULT_SPINNER_DELAY_MS,
	DEFAULT_WORKING_BEAT_MS
};

export type SettingsStatusPhase = 'idle' | 'loading' | 'saving' | 'saved' | 'error';

export type SettingsStatusInput = Pick<
	SettingsSnapshot,
	'ready' | 'saving' | 'result' | 'saveKind' | 'saveSequence'
>;

export interface SettingsStatusControllerOptions {
	spinnerDelayMs?: number;
	workingBeatMs?: number;
	savedDwellMs?: number;
	now?: () => number;
}

export class SettingsStatusController {
	phase = $state<SettingsStatusPhase>('idle');
	savedKind = $state<SettingsSaveKind>('edit');
	confirmCycle = $state(0);
	errorCycle = $state(0);

	private readonly spinnerDelayMs: number;
	private readonly workingBeatMs: number;
	private readonly savedDwellMs: number;
	private readonly now: () => number;

	private initialized = false;
	private disposed = false;
	private lastSeenSequence = 0;
	private transitionId = 0;
	private busyShownAt: number | null = null;
	private pendingBusyKind: 'loading' | 'saving' | null = null;

	private spinnerDelayTimer: ReturnType<typeof setTimeout> | undefined;
	private workingBeatTimer: ReturnType<typeof setTimeout> | undefined;
	private savedDismissTimer: ReturnType<typeof setTimeout> | undefined;

	constructor(options: SettingsStatusControllerOptions = {}) {
		this.spinnerDelayMs = options.spinnerDelayMs ?? DEFAULT_SPINNER_DELAY_MS;
		this.workingBeatMs = options.workingBeatMs ?? DEFAULT_WORKING_BEAT_MS;
		this.savedDwellMs = options.savedDwellMs ?? DEFAULT_SAVED_DWELL_MS;
		this.now = options.now ?? (() => Date.now());
	}

	get open(): boolean {
		return this.phase !== 'idle';
	}

	get inlineLabel(): string {
		switch (this.phase) {
			case 'loading':
				return 'Loading…';
			case 'saving':
				return 'Saving…';
			case 'saved':
				return this.savedKind === 'reset' ? 'Defaults restored' : 'Saved';
			case 'error':
				return 'Save failed';
			default:
				return '';
		}
	}

	get detailLabel(): string {
		switch (this.phase) {
			case 'loading':
				return 'Loading settings…';
			case 'saving':
				return 'Saving settings…';
			case 'saved':
				return this.savedKind === 'reset' ? 'Defaults restored' : 'Settings saved';
			case 'error':
				return 'Save failed. Previous value restored.';
			default:
				return '';
		}
	}

	sync(input: SettingsStatusInput): void {
		if (this.disposed) return;

		if (!this.initialized) {
			this.initialized = true;
			this.lastSeenSequence = input.saveSequence;
			this.savedKind = input.saveKind;

			if (!input.ready) {
				this.armSpinnerDelay('loading');
				return;
			}
			if (input.result === 'error') {
				this.phase = 'error';
				this.errorCycle = 1;
				if (input.saving) this.armSpinnerDelay('saving');
				return;
			}
			if (input.saving) {
				this.armSpinnerDelay('saving');
			}
			return;
		}

		const hasNewSettlement = input.saveSequence > this.lastSeenSequence;
		if (hasNewSettlement) this.lastSeenSequence = input.saveSequence;

		if (!input.ready) {
			if (this.phase !== 'loading' && this.pendingBusyKind !== 'loading') {
				this.clearAllTimers();
				this.armSpinnerDelay('loading');
			}
			return;
		}

		if (hasNewSettlement && input.result === 'error') {
			this.clearAllTimers();
			this.busyShownAt = null;
			this.phase = 'error';
			this.errorCycle += 1;
			if (input.saving) this.armSpinnerDelay('saving');
			return;
		}

		if (input.saving) {
			if (this.phase === 'saving') {
				this.clearWorkingBeat();
				return;
			}
			if (this.phase === 'loading') {
				this.clearWorkingBeat();
				this.clearSpinnerDelay();
				this.phase = 'saving';
				if (this.busyShownAt === null) this.busyShownAt = this.now();
				return;
			}
			if (this.phase === 'saved') {
				this.clearSavedDismiss();
			}
			if (this.pendingBusyKind !== 'saving') {
				this.armSpinnerDelay('saving');
			}
			return;
		}

		if (hasNewSettlement && input.result === 'saved') {
			this.clearSpinnerDelay();
			if (this.phase === 'saving') {
				const remaining = this.remainingWorkingBeat();
				if (remaining === 0) {
					this.enterSaved(input.saveKind);
				} else {
					this.scheduleWorkingBeat(remaining, () => this.enterSaved(input.saveKind));
				}
			} else {
				this.enterSaved(input.saveKind);
			}
			return;
		}

		this.clearSpinnerDelay();

		if (this.phase === 'loading') {
			if (input.result === 'error') {
				this.clearAllTimers();
				this.busyShownAt = null;
				this.phase = 'error';
				this.errorCycle += 1;
				return;
			}
			if (!this.workingBeatTimer) {
				const remaining = this.remainingWorkingBeat();
				if (remaining === 0) {
					this.busyShownAt = null;
					this.phase = 'idle';
				} else {
					this.scheduleWorkingBeat(remaining, () => {
						this.busyShownAt = null;
						this.phase = 'idle';
					});
				}
			}
			return;
		}

		if (this.phase === 'saved' && !this.savedDismissTimer) {
			this.scheduleSavedDismiss();
		}
	}

	dispose(): void {
		this.disposed = true;
		this.clearAllTimers();
	}

	private remainingWorkingBeat(): number {
		if (this.busyShownAt === null) return 0;
		return remainingBeatMs(this.busyShownAt, this.workingBeatMs, this.now());
	}

	private enterSaved(kind: SettingsSaveKind): void {
		this.clearAllTimers();
		this.busyShownAt = null;
		this.savedKind = kind;
		this.phase = 'saved';
		this.confirmCycle += 1;
		this.scheduleSavedDismiss();
	}

	private armSpinnerDelay(kind: 'loading' | 'saving'): void {
		this.clearSpinnerDelay();
		this.pendingBusyKind = kind;
		const id = ++this.transitionId;
		this.spinnerDelayTimer = setTimeout(() => {
			if (this.disposed || id !== this.transitionId) return;
			this.spinnerDelayTimer = undefined;
			this.pendingBusyKind = null;
			this.clearSavedDismiss();
			this.clearWorkingBeat();
			this.busyShownAt = this.now();
			this.phase = kind;
		}, this.spinnerDelayMs);
	}

	private scheduleWorkingBeat(delayMs: number, onComplete: () => void): void {
		this.clearWorkingBeat();
		const id = ++this.transitionId;
		this.workingBeatTimer = setTimeout(() => {
			if (this.disposed || id !== this.transitionId) return;
			this.workingBeatTimer = undefined;
			onComplete();
		}, delayMs);
	}

	private scheduleSavedDismiss(): void {
		this.clearSavedDismiss();
		const id = ++this.transitionId;
		this.savedDismissTimer = setTimeout(() => {
			if (this.disposed || id !== this.transitionId) return;
			this.savedDismissTimer = undefined;
			this.phase = 'idle';
		}, this.savedDwellMs);
	}

	private clearSpinnerDelay(): void {
		if (this.spinnerDelayTimer !== undefined) {
			clearTimeout(this.spinnerDelayTimer);
			this.spinnerDelayTimer = undefined;
		}
		this.pendingBusyKind = null;
	}

	private clearWorkingBeat(): void {
		if (this.workingBeatTimer !== undefined) {
			clearTimeout(this.workingBeatTimer);
			this.workingBeatTimer = undefined;
		}
	}

	private clearSavedDismiss(): void {
		if (this.savedDismissTimer !== undefined) {
			clearTimeout(this.savedDismissTimer);
			this.savedDismissTimer = undefined;
		}
	}

	private clearAllTimers(): void {
		this.transitionId += 1;
		this.clearSpinnerDelay();
		this.clearWorkingBeat();
		this.clearSavedDismiss();
	}
}
