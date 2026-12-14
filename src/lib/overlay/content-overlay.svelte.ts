import type { MorphRect } from './card-morph';

export type AppOverlayPanel = 'settings';
export type ContentOverlayPhase = 'closed' | 'opening' | 'open' | 'closing';

export interface ContentOverlayOpenOptions {
	sourceRect?: MorphRect | null;
	returnFocusEl?: HTMLElement | null;
	closeTargetEl?: HTMLElement | null;
	resolveCloseTargetRect?: (() => MorphRect | null) | null;
}

export interface ContentOverlayCloseOptions {
	immediate?: boolean;
	restoreFocus?: boolean;
}

export const CONTENT_OVERLAY_CONTEXT = Symbol('content-overlay');

export class ContentOverlayController<T extends string = AppOverlayPanel> {
	panel = $state<T | null>(null);
	phase = $state<ContentOverlayPhase>('closed');
	sourceRect = $state<MorphRect | null>(null);
	openSequence = $state(0);
	focusToken = $state(0);

	returnFocusEl: HTMLElement | null = null;
	closeTargetEl: HTMLElement | null = null;
	resolveCloseTargetRect: (() => MorphRect | null) | null = null;

	get visible(): boolean {
		return this.phase !== 'closed' && this.panel !== null;
	}

	get isOpen(): boolean {
		return (this.phase === 'opening' || this.phase === 'open') && this.panel !== null;
	}

	isPanelOpen(panel: T): boolean {
		return this.isOpen && this.panel === panel;
	}

	open(panel: T, options: ContentOverlayOpenOptions = {}): void {
		if (options.returnFocusEl !== undefined) {
			this.returnFocusEl = options.returnFocusEl;
		}
		if (options.closeTargetEl !== undefined) {
			this.closeTargetEl = options.closeTargetEl;
		} else if (options.returnFocusEl !== undefined) {
			this.closeTargetEl = options.returnFocusEl;
		}
		if (options.resolveCloseTargetRect !== undefined) {
			this.resolveCloseTargetRect = options.resolveCloseTargetRect;
		} else if (options.closeTargetEl !== undefined) {
			this.resolveCloseTargetRect = null;
		}

		if (this.isOpen && this.panel === panel) {
			this.focusToken += 1;
			return;
		}

		this.panel = panel;
		this.sourceRect = options.sourceRect ? { ...options.sourceRect } : null;
		this.openSequence += 1;
		this.phase = 'opening';
	}

	markOpen(): void {
		if (this.phase === 'opening') {
			this.phase = 'open';
		}
	}

	close(options: ContentOverlayCloseOptions = {}): void {
		if (this.phase === 'closed') return;
		if (options.restoreFocus === false) {
			this.returnFocusEl = null;
		}
		if (options.immediate) {
			this.finishClose();
			return;
		}
		if (this.phase !== 'closing') {
			this.phase = 'closing';
		}
	}

	finishClose(): void {
		if (this.phase === 'closed') return;
		const focusTarget = this.returnFocusEl;
		this.phase = 'closed';
		this.panel = null;
		this.sourceRect = null;
		this.returnFocusEl = null;
		this.closeTargetEl = null;
		this.resolveCloseTargetRect = null;
		if (focusTarget?.isConnected) {
			focusTarget.focus({ preventScroll: true });
		}
	}
}
