import type { SettingsCategory } from '$lib/settings/controls';
import type { NotificationFilter } from '$lib/stores/notifications.svelte';
import type { MorphRect } from './card-morph';
import type { OverlayHistoryBridge } from './history';

export type AppOverlayPanel = 'settings' | 'notifications';
export type ContentOverlayPhase = 'closed' | 'opening' | 'open' | 'closing';

export interface OverlayExternalEntry {
	kind: 'external';
	id: string;
	backLabel: string;
	focusTarget: string | null;
	reopen: (options: { focusTarget: string | null }) => void;
	dismiss: (options?: { restoreFocus?: boolean }) => void;
}

export interface OverlayPanelEntry<T extends string = AppOverlayPanel> {
	kind: 'panel';
	panel: T;
	backLabel: string;
	settingsCategory: SettingsCategory | null;
	notificationsFilter: NotificationFilter | null;
	returnFocusSelector: string | null;
}

export interface OverlaySubviewEntry<T extends string = AppOverlayPanel> {
	kind: 'subview';
	id: string;
	panel: T;
	backLabel: string;
	onBack: () => void;
}

export type OverlayTrailEntry<T extends string = AppOverlayPanel> =
	OverlayExternalEntry | OverlayPanelEntry<T> | OverlaySubviewEntry<T>;

export interface PendingExternalRestore {
	id: string;
	focusTarget: string | null;
	openedMobileSheet: boolean;
	sequence: number;
}

export interface ContentOverlayOpenOptions {
	sourceRect?: MorphRect | null;
	returnFocusEl?: HTMLElement | null;
	resolveReturnFocusEl?: (() => HTMLElement | null) | null;
	closeTargetEl?: HTMLElement | null;
	resolveCloseTargetRect?: (() => MorphRect | null) | null;
	settingsCategory?: SettingsCategory | null;
	notificationsFilter?: NotificationFilter | null;
	preserveTrail?: boolean;
	backLabel?: string;
	predecessorFocusTarget?: string | null;
	predecessorReturnFocusSelector?: string | null;
}

export interface ContentOverlayCloseOptions {
	immediate?: boolean;
	restoreFocus?: boolean;
	syncHistory?: boolean;
}

export interface ContentOverlayNavigateOptions {
	immediate?: boolean;
	sameRoute?: boolean;
}

export const CONTENT_OVERLAY_CONTEXT = Symbol('content-overlay');

function defaultBackLabelForPanel(panel: string): string {
	if (panel === 'notifications') return 'Back to Notifications';
	if (panel === 'settings') return 'Back to Settings';
	return `Back to ${panel}`;
}

export class ContentOverlayController<T extends string = AppOverlayPanel> {
	panel = $state<T | null>(null);
	phase = $state<ContentOverlayPhase>('closed');
	sourceRect = $state<MorphRect | null>(null);
	openSequence = $state(0);
	focusToken = $state(0);
	settingsCategory = $state<SettingsCategory | null>(null);
	notificationsFilter = $state<NotificationFilter | null>(null);
	trail = $state<OverlayTrailEntry<T>[]>([]);
	pendingExternalRestore = $state<PendingExternalRestore | null>(null);

	returnFocusEl: HTMLElement | null = null;
	resolveReturnFocusEl: (() => HTMLElement | null) | null = null;
	closeTargetEl: HTMLElement | null = null;
	resolveCloseTargetRect: (() => MorphRect | null) | null = null;

	private history: OverlayHistoryBridge | null = null;
	private captureCardRect: (() => MorphRect | null) | null = null;
	private pendingOpenFocusSelector: string | null = null;
	private pendingExternalReturn: OverlayExternalEntry | null = null;
	private restoreSequence = 0;

	get visible(): boolean {
		return this.phase !== 'closed' && this.panel !== null;
	}

	get isOpen(): boolean {
		return (this.phase === 'opening' || this.phase === 'open') && this.panel !== null;
	}

	get hasActiveHistory(): boolean {
		return this.trail.length > 0 || Boolean(this.history?.armed);
	}

	get canGoBack(): boolean {
		return this.trail.length > 1;
	}

	get backLabel(): string | null {
		const top = this.trail.at(-1);
		if (!top) return null;
		if (top.kind === 'subview') return top.backLabel;
		if (this.trail.length > 1) {
			return this.trail[this.trail.length - 2].backLabel;
		}
		return null;
	}

	isPanelOpen(panel: T): boolean {
		return this.isOpen && this.panel === panel;
	}

	attachHistory(bridge: OverlayHistoryBridge): void {
		this.history = bridge;
		if (this.trail.length > 0) {
			this.history.arm();
		}
	}

	detachHistory(bridge?: OverlayHistoryBridge): void {
		if (bridge && this.history !== bridge) return;
		this.history = null;
	}

	registerCardRectCapturer(capturer: (() => MorphRect | null) | null): void {
		this.captureCardRect = capturer;
	}

	consumePendingOpenFocusSelector(): string | null {
		const selector = this.pendingOpenFocusSelector;
		this.pendingOpenFocusSelector = null;
		return selector;
	}

	requestExternalRestore(
		id: string,
		focusTarget: string | null,
		options: { openedMobileSheet?: boolean } = {}
	): void {
		this.restoreSequence += 1;
		this.pendingExternalRestore = {
			id,
			focusTarget,
			openedMobileSheet: options.openedMobileSheet ?? false,
			sequence: this.restoreSequence
		};
	}

	consumeExternalRestore(id: string): PendingExternalRestore | null {
		if (!this.pendingExternalRestore || this.pendingExternalRestore.id !== id) return null;
		const next = this.pendingExternalRestore;
		this.pendingExternalRestore = null;
		return next;
	}

	openExternal(
		entry: Omit<OverlayExternalEntry, 'kind' | 'focusTarget'> & { focusTarget?: string | null }
	): void {
		this.pendingExternalReturn = null;
		this.pendingOpenFocusSelector = null;
		if (this.phase !== 'closed') {
			this.clearPanelState();
		}
		this.trail = [
			{
				kind: 'external',
				id: entry.id,
				backLabel: entry.backLabel,
				focusTarget: entry.focusTarget ?? null,
				reopen: entry.reopen,
				dismiss: entry.dismiss
			}
		];
		this.history?.arm();
	}

	dismissExternal(id: string): void {
		const top = this.trail.at(-1);
		if (!top || top.kind !== 'external' || top.id !== id) return;
		if (this.pendingExternalReturn?.id === id) {
			this.pendingExternalReturn = null;
		}
		this.trail = this.trail.slice(0, -1);
		if (this.trail.length === 0) {
			void this.history?.disarm();
		}
	}

	open(panel: T, options: ContentOverlayOpenOptions = {}): void {
		this.pendingExternalReturn = null;
		this.pendingExternalRestore = null;
		this.pendingOpenFocusSelector = null;

		if (options.returnFocusEl !== undefined) {
			this.returnFocusEl = options.returnFocusEl;
		}
		if (options.resolveReturnFocusEl !== undefined) {
			this.resolveReturnFocusEl = options.resolveReturnFocusEl;
		} else if (options.returnFocusEl !== undefined) {
			this.resolveReturnFocusEl = null;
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
			if (options.settingsCategory !== undefined) {
				this.settingsCategory = options.settingsCategory;
				this.updateActivePanelEntry(panel, { settingsCategory: options.settingsCategory });
			}
			if (options.notificationsFilter !== undefined) {
				this.notificationsFilter = options.notificationsFilter;
				this.updateActivePanelEntry(panel, { notificationsFilter: options.notificationsFilter });
			}
			this.focusToken += 1;
			this.history?.arm();
			return;
		}

		const nextEntry: OverlayPanelEntry<T> = {
			kind: 'panel',
			panel,
			backLabel: options.backLabel ?? defaultBackLabelForPanel(panel),
			settingsCategory: options.settingsCategory ?? null,
			notificationsFilter: options.notificationsFilter ?? null,
			returnFocusSelector: null
		};

		if (options.preserveTrail) {
			const baseTrail = this.trail.filter((entry) => entry.kind !== 'subview');
			const predecessor = baseTrail.at(-1);
			if (predecessor?.kind === 'external' && options.predecessorFocusTarget !== undefined) {
				predecessor.focusTarget = options.predecessorFocusTarget;
			}
			if (predecessor?.kind === 'panel' && options.predecessorReturnFocusSelector !== undefined) {
				predecessor.returnFocusSelector = options.predecessorReturnFocusSelector;
			}
			this.trail = [...baseTrail, nextEntry];
		} else {
			this.trail = [nextEntry];
		}

		this.panel = panel;
		this.settingsCategory = nextEntry.settingsCategory;
		this.notificationsFilter = nextEntry.notificationsFilter;
		this.sourceRect = options.sourceRect ? { ...options.sourceRect } : null;
		this.openSequence += 1;
		this.phase = 'opening';
		this.history?.arm();
	}

	updateNotificationsFilter(filter: NotificationFilter): void {
		this.notificationsFilter = filter;
		for (let index = this.trail.length - 1; index >= 0; index--) {
			const entry = this.trail[index];
			if (entry.kind === 'panel' && entry.panel === 'notifications') {
				entry.notificationsFilter = filter;
				break;
			}
		}
	}

	pushSubview(entry: Omit<OverlaySubviewEntry<T>, 'kind'>): void {
		const top = this.trail.at(-1);
		if (top?.kind === 'subview' && top.id === entry.id) {
			top.backLabel = entry.backLabel;
			top.onBack = entry.onBack;
			return;
		}
		const withoutDuplicate = this.trail.filter(
			(item) => !(item.kind === 'subview' && item.id === entry.id)
		);
		this.trail = [...withoutDuplicate, { kind: 'subview', ...entry }];
		this.history?.arm();
	}

	popSubview(id: string): void {
		const index = this.trail.findIndex((item) => item.kind === 'subview' && item.id === id);
		if (index === -1) return;
		this.trail = [...this.trail.slice(0, index), ...this.trail.slice(index + 1)];
	}

	goBack(): void {
		if (this.trail.length === 0) return;
		if (this.history?.requestBack()) {
			return;
		}
		this.stepBack();
	}

	stepBack(): boolean {
		if (this.pendingExternalReturn) {
			const external = this.pendingExternalReturn;
			this.pendingExternalReturn = null;
			this.pendingExternalRestore = null;
			const top = this.trail.at(-1);
			if (top?.kind === 'external' && top.id === external.id) {
				this.trail = this.trail.slice(0, -1);
			}
			this.finishClose();
			return this.trail.length > 0;
		}

		const top = this.trail.at(-1);
		if (!top) {
			if (this.phase !== 'closed') {
				this.close({ syncHistory: false });
			}
			return false;
		}

		if (top.kind === 'subview') {
			this.trail = this.trail.slice(0, -1);
			top.onBack();
			return this.trail.length > 0;
		}

		if (top.kind === 'external') {
			this.trail = this.trail.slice(0, -1);
			this.pendingExternalRestore = null;
			top.dismiss({ restoreFocus: true });
			return this.trail.length > 0;
		}

		// Top entry is an active panel: pop it and return to its predecessor (if any).
		const remaining = this.trail.slice(0, -1);
		this.trail = remaining;
		const predecessor = remaining.at(-1);

		if (!predecessor) {
			this.closePanelOnly({ immediate: false, restoreFocus: true });
			return false;
		}

		if (predecessor.kind === 'panel') {
			const fromRect = this.captureCardRect ? this.captureCardRect() : null;
			this.panel = predecessor.panel;
			this.settingsCategory = predecessor.settingsCategory;
			this.notificationsFilter = predecessor.notificationsFilter;
			this.pendingOpenFocusSelector = predecessor.returnFocusSelector;
			this.sourceRect = fromRect ? { ...fromRect } : null;
			this.openSequence += 1;
			this.phase = 'opening';
			return true;
		}

		if (predecessor.kind === 'external') {
			this.pendingExternalReturn = predecessor;
			if (this.phase === 'closed') {
				this.finishClose();
			} else if (this.phase !== 'closing') {
				this.phase = 'closing';
			}
			return true;
		}

		return remaining.length > 0;
	}

	markOpen(): void {
		if (this.phase === 'opening') {
			this.phase = 'open';
		}
	}

	close(options: ContentOverlayCloseOptions = {}): void {
		const hadTrail = this.trail.length > 0;
		this.pendingExternalReturn = null;
		this.pendingExternalRestore = null;
		this.pendingOpenFocusSelector = null;

		const topExternal = this.phase === 'closed' ? this.trail.at(-1) : null;
		this.trail = [];

		if (topExternal?.kind === 'external') {
			topExternal.dismiss({ restoreFocus: options.restoreFocus !== false });
		}

		if (this.phase !== 'closed') {
			this.closePanelOnly({
				immediate: options.immediate ?? false,
				restoreFocus: options.restoreFocus !== false
			});
		}

		if (options.syncHistory !== false && (hadTrail || this.history?.armed)) {
			void this.history?.disarm();
		}
	}

	handleRouteChange(): void {
		const top = this.trail.at(-1);
		this.pendingExternalReturn = null;
		this.pendingExternalRestore = null;
		this.pendingOpenFocusSelector = null;
		this.trail = [];
		if (top?.kind === 'external') {
			top.dismiss({ restoreFocus: false });
		}
		if (this.phase !== 'closed') {
			this.closePanelOnly({ immediate: false, restoreFocus: false });
		}
		this.history?.invalidate();
	}

	navigateAfterDismiss(navigate: () => void, options: ContentOverlayNavigateOptions = {}): void {
		const top = this.trail.at(-1);
		this.pendingExternalReturn = null;
		this.pendingExternalRestore = null;
		this.pendingOpenFocusSelector = null;
		this.trail = [];

		if (top?.kind === 'external') {
			top.dismiss({ restoreFocus: false });
		}
		if (this.phase !== 'closed') {
			this.closePanelOnly({
				immediate: options.immediate ?? false,
				restoreFocus: false
			});
		}

		if (options.sameRoute) {
			void this.history?.disarm();
			return;
		}

		if (this.history) {
			this.history.afterDisarm(navigate);
			return;
		}
		navigate();
	}

	finishClose(): void {
		const externalReturn = this.pendingExternalReturn;
		this.pendingExternalReturn = null;

		if (this.phase === 'closed') {
			if (externalReturn) {
				externalReturn.reopen({ focusTarget: externalReturn.focusTarget });
			}
			return;
		}

		const focusTarget = externalReturn
			? null
			: this.resolveReturnFocusEl
				? this.resolveReturnFocusEl()
				: this.returnFocusEl;

		this.clearPanelState();

		if (externalReturn) {
			externalReturn.reopen({ focusTarget: externalReturn.focusTarget });
			return;
		}

		if (focusTarget?.isConnected) {
			focusTarget.focus({ preventScroll: true });
		}
	}

	private closePanelOnly(options: { immediate: boolean; restoreFocus: boolean }): void {
		if (this.phase === 'closed') return;
		if (!options.restoreFocus) {
			this.returnFocusEl = null;
			this.resolveReturnFocusEl = null;
		}
		if (options.immediate) {
			this.finishClose();
			return;
		}
		if (this.phase !== 'closing') {
			this.phase = 'closing';
		}
	}

	private clearPanelState(): void {
		this.phase = 'closed';
		this.panel = null;
		this.sourceRect = null;
		this.settingsCategory = null;
		this.notificationsFilter = null;
		this.pendingOpenFocusSelector = null;
		this.returnFocusEl = null;
		this.resolveReturnFocusEl = null;
		this.closeTargetEl = null;
		this.resolveCloseTargetRect = null;
	}

	private updateActivePanelEntry(
		panel: T,
		patch: Partial<Pick<OverlayPanelEntry<T>, 'settingsCategory' | 'notificationsFilter'>>
	): void {
		for (let index = this.trail.length - 1; index >= 0; index--) {
			const entry = this.trail[index];
			if (entry.kind === 'panel' && entry.panel === panel) {
				if (patch.settingsCategory !== undefined) {
					entry.settingsCategory = patch.settingsCategory;
				}
				if (patch.notificationsFilter !== undefined) {
					entry.notificationsFilter = patch.notificationsFilter;
				}
				break;
			}
		}
	}
}
