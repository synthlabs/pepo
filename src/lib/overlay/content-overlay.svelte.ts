import type { SettingsCategory } from '#lib/settings/controls.ts';
import type { NotificationFilter } from '#lib/stores/notifications.svelte.ts';
import type { MorphRect } from './card-morph';
import type { OverlayHistoryBridge } from './history';

export type AppOverlayPanel = 'settings' | 'notifications';
export type ContentOverlayPhase = 'closed' | 'opening' | 'open' | 'closing';
export type ContentOverlayOpenTransition = 'expand' | 'reveal';
export type ExternalRestoreHandoff = 'morph' | 'immediate';

export interface OverlayExternalEntry {
	kind: 'external';
	id: string;
	backLabel: string;
	focusTarget: string | null;
	resolveReturnRect?: () => MorphRect | null;
	prepareReturn?: (options: { focusTarget: string | null }) => boolean;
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
	handoff: ExternalRestoreHandoff;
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
	openFocusSelector?: string | null;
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
export const EXTERNAL_RESTORE_READY_TIMEOUT_MS = 250;

function defaultBackLabelForPanel(panel: string): string {
	if (panel === 'notifications') return 'Back to Notifications';
	if (panel === 'settings') return 'Back to Settings';
	return `Back to ${panel}`;
}

export class ContentOverlayController<T extends string = AppOverlayPanel> {
	panel = $state<T | null>(null);
	phase = $state<ContentOverlayPhase>('closed');
	openTransition = $state<ContentOverlayOpenTransition>('expand');
	sourceRect = $state<MorphRect | null>(null);
	openSequence = $state(0);
	closeSequence = $state(0);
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
	private pendingOpenFocusSelector: string | null = null;
	private pendingPanelReturn: OverlayPanelEntry<T> | null = null;
	private pendingExternalReturn: OverlayExternalEntry | null = null;
	private externalReturnPrepared = false;
	private externalReturnCloseFinished = false;
	private externalReturnReady = false;
	private externalReturnAwaitingReady = false;
	private externalReturnReadyTimer: ReturnType<typeof setTimeout> | null = null;
	private restoreSequence = 0;

	get visible(): boolean {
		return this.phase !== 'closed' && this.panel !== null;
	}

	get isOpen(): boolean {
		return (this.phase === 'opening' || this.phase === 'open') && this.panel !== null;
	}

	get returningToPanel(): OverlayPanelEntry<T> | null {
		return this.pendingPanelReturn;
	}

	get returningToExternal(): OverlayExternalEntry | null {
		return this.pendingExternalReturn;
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

	peekPendingOpenFocusSelector(): string | null {
		return this.pendingOpenFocusSelector;
	}

	consumePendingOpenFocusSelector(): string | null {
		const selector = this.pendingOpenFocusSelector;
		this.pendingOpenFocusSelector = null;
		return selector;
	}

	resolveReturnTargetRect(): MorphRect | null {
		return this.pendingExternalReturn?.resolveReturnRect?.() ?? null;
	}

	requestExternalRestore(
		id: string,
		focusTarget: string | null,
		options: { openedMobileSheet?: boolean; handoff?: ExternalRestoreHandoff } = {}
	): void {
		this.restoreSequence += 1;
		this.pendingExternalRestore = {
			id,
			focusTarget,
			openedMobileSheet: options.openedMobileSheet ?? false,
			handoff: options.handoff ?? 'immediate',
			sequence: this.restoreSequence
		};
		if (this.pendingExternalReturn?.id === id) {
			this.externalReturnAwaitingReady = true;
		}
	}

	consumeExternalRestore(id: string): PendingExternalRestore | null {
		if (!this.pendingExternalRestore || this.pendingExternalRestore.id !== id) return null;
		const next = this.pendingExternalRestore;
		this.pendingExternalRestore = null;
		return next;
	}

	completeExternalRestore(id: string): void {
		if (this.pendingExternalReturn?.id !== id) return;
		this.externalReturnReady = true;
		this.clearExternalReturnReadyTimer();
		if (this.externalReturnCloseFinished) {
			this.clearExternalReturnState();
			if (this.phase !== 'closed') {
				this.clearPanelState();
			}
		}
	}

	openExternal(
		entry: Omit<OverlayExternalEntry, 'kind' | 'focusTarget'> & { focusTarget?: string | null }
	): void {
		this.clearExternalReturnState();
		this.pendingPanelReturn = null;
		this.openTransition = 'expand';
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
				resolveReturnRect: entry.resolveReturnRect,
				prepareReturn: entry.prepareReturn,
				reopen: entry.reopen,
				dismiss: entry.dismiss
			}
		];
		this.history?.arm();
	}

	updateExternal(
		id: string,
		patch: Partial<Omit<OverlayExternalEntry, 'kind' | 'id' | 'focusTarget'>>
	): void {
		const applyPatch = (entry: OverlayExternalEntry) => {
			if (patch.backLabel !== undefined) entry.backLabel = patch.backLabel;
			if (patch.resolveReturnRect !== undefined) entry.resolveReturnRect = patch.resolveReturnRect;
			if (patch.prepareReturn !== undefined) entry.prepareReturn = patch.prepareReturn;
			if (patch.reopen !== undefined) entry.reopen = patch.reopen;
			if (patch.dismiss !== undefined) entry.dismiss = patch.dismiss;
		};
		let updated: OverlayExternalEntry | null = null;
		for (let index = this.trail.length - 1; index >= 0; index--) {
			const entry = this.trail[index];
			if (entry.kind === 'external' && entry.id === id) {
				applyPatch(entry);
				updated = entry;
				break;
			}
		}
		if (this.pendingExternalReturn?.id === id && this.pendingExternalReturn !== updated) {
			applyPatch(this.pendingExternalReturn);
		}
	}

	dismissExternal(id: string): void {
		const top = this.trail.at(-1);
		if (!top || top.kind !== 'external' || top.id !== id) return;
		if (this.pendingExternalReturn?.id === id) {
			this.clearExternalReturnState();
		}
		this.trail = this.trail.slice(0, -1);
		if (this.trail.length === 0) {
			void this.history?.disarm();
		}
	}

	open(panel: T, options: ContentOverlayOpenOptions = {}): void {
		this.clearExternalReturnState();
		this.pendingPanelReturn = null;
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
			if (options.openFocusSelector !== undefined) {
				this.pendingOpenFocusSelector = options.openFocusSelector;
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
		this.pendingOpenFocusSelector = options.openFocusSelector ?? null;
		this.sourceRect = options.sourceRect ? { ...options.sourceRect } : null;
		this.openTransition = 'expand';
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
			const shouldDismissExternal = this.externalReturnPrepared || this.externalReturnCloseFinished;
			this.clearExternalReturnState();
			this.pendingExternalRestore = null;
			const top = this.trail.at(-1);
			if (top?.kind === 'external' && top.id === external.id) {
				this.trail = this.trail.slice(0, -1);
			}
			if (shouldDismissExternal) {
				external.dismiss({ restoreFocus: false });
			}
			this.finishClose();
			return this.trail.length > 0;
		}

		if (this.pendingPanelReturn) {
			const pendingPanel = this.pendingPanelReturn;
			this.pendingPanelReturn = null;
			const top = this.trail.at(-1);
			if (top?.kind === 'panel' && top.panel === pendingPanel.panel) {
				this.trail = this.trail.slice(0, -1);
			}
			const predecessor = this.trail.at(-1);
			if (!predecessor) {
				this.finishClose();
				return false;
			}
			if (predecessor.kind === 'panel') {
				this.pendingPanelReturn = predecessor;
				if (this.phase === 'closed') {
					this.finishClose();
				} else {
					this.closeSequence += 1;
					this.phase = 'closing';
				}
				return true;
			}
			if (predecessor.kind === 'external') {
				this.clearExternalReturnState();
				this.pendingExternalReturn = predecessor;
				if (predecessor.prepareReturn?.({ focusTarget: predecessor.focusTarget })) {
					this.externalReturnPrepared = true;
					this.externalReturnAwaitingReady = true;
				}
				if (this.phase === 'closed') {
					this.finishClose();
				} else {
					this.closeSequence += 1;
					this.phase = 'closing';
				}
				return true;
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
			this.pendingPanelReturn = predecessor;
			if (this.phase === 'closed') {
				this.finishClose();
			} else {
				this.closeSequence += 1;
				this.phase = 'closing';
			}
			return true;
		}

		if (predecessor.kind === 'external') {
			this.clearExternalReturnState();
			this.pendingExternalReturn = predecessor;
			if (predecessor.prepareReturn?.({ focusTarget: predecessor.focusTarget })) {
				this.externalReturnPrepared = true;
				this.externalReturnAwaitingReady = true;
			}
			if (this.phase === 'closed') {
				this.finishClose();
			} else {
				this.closeSequence += 1;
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
		this.clearExternalReturnState();
		this.pendingPanelReturn = null;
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
		this.clearExternalReturnState();
		this.pendingPanelReturn = null;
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
		this.clearExternalReturnState();
		this.pendingPanelReturn = null;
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
		const panelReturn = this.pendingPanelReturn;
		if (panelReturn) {
			this.pendingPanelReturn = null;
			this.panel = panelReturn.panel;
			this.settingsCategory = panelReturn.settingsCategory;
			this.notificationsFilter = panelReturn.notificationsFilter;
			this.pendingOpenFocusSelector = panelReturn.returnFocusSelector;
			this.sourceRect = null;
			this.openTransition = 'reveal';
			this.openSequence += 1;
			this.phase = 'opening';
			return;
		}

		const externalReturn = this.pendingExternalReturn;

		if (this.phase === 'closed') {
			const alreadyPrepared = this.externalReturnPrepared;
			this.clearExternalReturnState();
			if (externalReturn && !alreadyPrepared) {
				externalReturn.reopen({ focusTarget: externalReturn.focusTarget });
			}
			return;
		}

		if (externalReturn) {
			this.externalReturnCloseFinished = true;
			if (!this.externalReturnPrepared) {
				this.externalReturnPrepared = true;
				externalReturn.reopen({ focusTarget: externalReturn.focusTarget });
			}
			if (this.externalReturnAwaitingReady && !this.externalReturnReady) {
				this.armExternalReturnReadyTimer(externalReturn.id);
				return;
			}
			this.clearExternalReturnState();
			this.clearPanelState();
			return;
		}

		const focusTarget = this.resolveReturnFocusEl
			? this.resolveReturnFocusEl()
			: this.returnFocusEl;

		this.clearPanelState();

		if (focusTarget?.isConnected) {
			focusTarget.focus({ preventScroll: true });
		}
	}

	private armExternalReturnReadyTimer(id: string): void {
		this.clearExternalReturnReadyTimer();
		this.externalReturnReadyTimer = setTimeout(() => {
			this.externalReturnReadyTimer = null;
			this.completeExternalRestore(id);
		}, EXTERNAL_RESTORE_READY_TIMEOUT_MS);
	}

	private clearExternalReturnReadyTimer(): void {
		if (this.externalReturnReadyTimer !== null) {
			clearTimeout(this.externalReturnReadyTimer);
			this.externalReturnReadyTimer = null;
		}
	}

	private clearExternalReturnState(): void {
		this.pendingExternalReturn = null;
		this.externalReturnPrepared = false;
		this.externalReturnCloseFinished = false;
		this.externalReturnReady = false;
		this.externalReturnAwaitingReady = false;
		this.clearExternalReturnReadyTimer();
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
			this.closeSequence += 1;
			this.phase = 'closing';
		}
	}

	private clearPanelState(): void {
		this.phase = 'closed';
		this.panel = null;
		this.openTransition = 'expand';
		this.sourceRect = null;
		this.settingsCategory = null;
		this.notificationsFilter = null;
		this.pendingPanelReturn = null;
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
