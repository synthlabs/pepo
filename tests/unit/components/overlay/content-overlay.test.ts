import { flushSync, mount, tick, unmount } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AppSettings, DesktopNotificationStatus } from '#lib/bindings.ts';
import { DEFAULT_APP_SETTINGS } from '#lib/settings.ts';
import type { DeliveryMode, StateUpdatePayload } from 'tauri-svelte-synced-store';
import { createSyncedStoreMock, MockChannel } from '../../../support/unit/synced-store-mock';

const native = vi.hoisted(() => ({
	mock: null as ReturnType<typeof createSyncedStoreMock> | null,
	emit(value: AppSettings) {
		this.mock!.emitSnapshot('app_settings', value);
	}
}));

vi.mock('$app/navigation', () => ({ goto: vi.fn() }));
vi.mock('$app/paths', () => ({
	resolve: (path: string) => (path.startsWith('/') ? path : '/' + path)
}));
vi.mock('$app/state', () => ({
	page: {
		url: new URL('http://localhost/app'),
		params: {},
		state: {}
	}
}));
vi.mock('@tauri-apps/api/core', () => ({
	Channel: MockChannel,
	invoke: async (
		command: string,
		args: {
			name?: string;
			subscriberId?: string;
			mode?: DeliveryMode;
			channel?: MockChannel;
			state?: StateUpdatePayload<AppSettings>;
		}
	) => {
		if (!native.mock) {
			native.mock = createSyncedStoreMock();
			native.mock.updateHandler = async (update, helpers) =>
				helpers.commit(structuredClone(update.value as AppSettings));
		}
		if (command === 'desktop_notification_permission') {
			return { permission: 'available', sound_disabled: false } satisfies DesktopNotificationStatus;
		}
		if (
			command === 'mark_session_notifications_read' ||
			command === 'clear_session_notifications'
		) {
			return null;
		}
		const result = await native.mock.invoke(command, args);
		if (result === undefined) throw new Error(`Unexpected command ${command}`);
		return result;
	}
}));

import AppContentOverlay from '#lib/components/overlay/app-content-overlay.svelte';
import { applyReduceMotionPreference, reducedMotion } from '#lib/motion.svelte.ts';
import {
	CARD_COLLAPSE_DURATION_MS,
	CARD_COLLAPSE_EASING,
	CARD_CONTENT_REVEAL_DURATION_MS,
	CARD_CONTENT_REVEAL_EASING,
	CARD_EXPAND_DURATION_MS,
	CARD_EXPAND_EASING,
	COMPACT_OVERLAY_HEIGHT_REM,
	COMPACT_OVERLAY_WIDTH_REM,
	OVERLAY_CLOSE_ANCHOR_SIZE_PX,
	OVERLAY_REVEAL_BASE_DELAY_MS,
	OVERLAY_REVEAL_DURATION_MS,
	OVERLAY_REVEAL_EASING,
	OVERLAY_REVEAL_STAGGER_MS,
	captureElementRect,
	createCornerAnchorRect,
	resolveOverlaySizeRect,
	runCardCollapseMorph,
	runCardContentReveal,
	runCardExpandMorph,
	type MorphRect
} from '#lib/overlay/card-morph.ts';
import {
	ContentOverlayController,
	EXTERNAL_RESTORE_READY_TIMEOUT_MS,
	type AppOverlayPanel
} from '#lib/overlay/content-overlay.svelte.ts';

let mounted: ReturnType<typeof mount> | undefined;

async function flushUi() {
	for (let pass = 0; pass < 3; pass++) {
		flushSync();
		await tick();
	}
}

beforeEach(async () => {
	vi.spyOn(console, 'log').mockImplementation(() => {});
	vi.spyOn(console, 'warn').mockImplementation((...args) => {
		throw new Error(args.map(String).join(' '));
	});
	if (native.mock) {
		native.emit(structuredClone(DEFAULT_APP_SETTINGS));
	}
	await flushUi();
});

afterEach(async () => {
	if (mounted) {
		await unmount(mounted);
		mounted = undefined;
	}
	delete document.documentElement.dataset.reduceMotion;
	reducedMotion.setOverride(null);
	document.body.replaceChildren();
	vi.unstubAllGlobals();
	vi.restoreAllMocks();
});

describe('ContentOverlayController', () => {
	it('tracks panel lifecycle, reopen focus tokens, panel switches, and focus restoration', () => {
		const trigger = document.createElement('button');
		document.body.append(trigger);
		const focusSpy = vi.spyOn(trigger, 'focus');

		const controller = new ContentOverlayController<'settings' | 'notifications'>();
		expect(controller.visible).toBe(false);
		expect(controller.isOpen).toBe(false);
		expect(controller.isPanelOpen('settings')).toBe(false);

		const sourceRect: MorphRect = { left: 260, top: 420, width: 272, height: 320 };
		controller.open('settings', { sourceRect, returnFocusEl: trigger });
		expect(controller.panel).toBe('settings');
		expect(controller.phase).toBe('opening');
		expect(controller.visible).toBe(true);
		expect(controller.isOpen).toBe(true);
		expect(controller.isPanelOpen('settings')).toBe(true);
		expect(controller.openSequence).toBe(1);
		expect(controller.sourceRect).toEqual(sourceRect);

		controller.markOpen();
		expect(controller.phase).toBe('open');

		// Re-opening the same panel re-focuses without resetting openSequence.
		controller.open('settings');
		expect(controller.openSequence).toBe(1);
		expect(controller.focusToken).toBe(1);
		expect(controller.phase).toBe('open');

		// Switching to a different panel reuses the slot and increments openSequence.
		controller.open('notifications', { sourceRect });
		expect(controller.panel).toBe('notifications');
		expect(controller.isPanelOpen('notifications')).toBe(true);
		expect(controller.isPanelOpen('settings')).toBe(false);
		expect(controller.openSequence).toBe(2);
		expect(controller.phase).toBe('opening');
		controller.markOpen();

		controller.close();
		expect(controller.phase).toBe('closing');
		expect(controller.visible).toBe(true);
		expect(controller.isOpen).toBe(false);

		controller.finishClose();
		expect(controller.phase).toBe('closed');
		expect(controller.panel).toBeNull();
		expect(controller.visible).toBe(false);
		expect(focusSpy).toHaveBeenCalledWith({ preventScroll: true });

		// Navigation dismissal skips focus restoration.
		focusSpy.mockClear();
		controller.open('settings', { returnFocusEl: trigger });
		controller.close({ immediate: true, restoreFocus: false });
		expect(controller.phase).toBe('closed');
		expect(focusSpy).not.toHaveBeenCalled();

		// Dynamic resolveReturnFocusEl resolves at finishClose, survives panel switches,
		// and is cleared on restoreFocus: false.
		const chatInput = document.createElement('input');
		document.body.append(chatInput);
		const chatFocusSpy = vi.spyOn(chatInput, 'focus');
		const resolveFocus = vi.fn(() => chatInput);

		controller.open('notifications', { resolveReturnFocusEl: resolveFocus });
		controller.markOpen();
		controller.open('settings');
		controller.markOpen();
		expect(resolveFocus).not.toHaveBeenCalled();

		controller.close();
		controller.finishClose();
		expect(resolveFocus).toHaveBeenCalledOnce();
		expect(chatFocusSpy).toHaveBeenCalledWith({ preventScroll: true });

		resolveFocus.mockClear();
		chatFocusSpy.mockClear();
		controller.open('settings', { resolveReturnFocusEl: resolveFocus });
		controller.close({ immediate: true, restoreFocus: false });
		expect(resolveFocus).not.toHaveBeenCalled();
		expect(chatFocusSpy).not.toHaveBeenCalled();
	});

	it('unwinds only the path taken across external menu, nested panels, subviews, and rapid Back', () => {
		const chatInput = document.createElement('input');
		document.body.append(chatInput);
		const chatFocusSpy = vi.spyOn(chatInput, 'focus');

		const reopenMenu = vi.fn();
		const dismissMenu = vi.fn();
		const leaveAdvanced = vi.fn();
		const controller = new ContentOverlayController<'settings' | 'notifications'>();

		// 1) Full nested path: Menu -> Notifications -> Settings -> Advanced translation.
		controller.openExternal({
			id: 'account-menu',
			backLabel: 'Back to account menu',
			reopen: reopenMenu,
			dismiss: dismissMenu
		});
		expect(controller.canGoBack).toBe(false);

		controller.open('notifications', {
			preserveTrail: true,
			predecessorFocusTarget: 'notifications',
			resolveReturnFocusEl: () => chatInput
		});
		controller.markOpen();
		expect(controller.canGoBack).toBe(true);
		expect(controller.backLabel).toBe('Back to account menu');

		controller.updateNotificationsFilter('go_live');
		controller.open('settings', {
			preserveTrail: true,
			settingsCategory: 'notifications',
			predecessorReturnFocusSelector: '[data-notifications-empty-settings]'
		});
		controller.markOpen();
		expect(controller.canGoBack).toBe(true);
		expect(controller.backLabel).toBe('Back to Notifications');

		controller.pushSubview({
			id: 'translation-advanced',
			panel: 'settings',
			backLabel: 'Back to Translation',
			onBack: leaveAdvanced
		});
		expect(controller.backLabel).toBe('Back to Translation');

		// Step 1: Advanced translation -> Settings.
		expect(controller.stepBack()).toBe(true);
		expect(leaveAdvanced).toHaveBeenCalledOnce();
		expect(controller.panel).toBe('settings');
		expect(controller.backLabel).toBe('Back to Notifications');

		// Step 2: Settings -> Notifications (collapses Settings first, then reveals Notifications on finishClose).
		expect(controller.stepBack()).toBe(true);
		expect(controller.panel).toBe('settings');
		expect(controller.phase).toBe('closing');
		expect(controller.returningToPanel?.panel).toBe('notifications');
		controller.finishClose();
		expect(controller.panel).toBe('notifications');
		expect(controller.phase).toBe('opening');
		expect(controller.openTransition).toBe('reveal');
		expect(controller.notificationsFilter).toBe('go_live');
		expect(controller.consumePendingOpenFocusSelector()).toBe(
			'[data-notifications-empty-settings]'
		);
		expect(controller.backLabel).toBe('Back to account menu');
		controller.markOpen();

		// Step 3: Notifications -> Account menu (deferred until finishClose).
		expect(controller.stepBack()).toBe(true);
		expect(controller.phase).toBe('closing');
		expect(reopenMenu).not.toHaveBeenCalled();
		controller.finishClose();
		expect(reopenMenu).toHaveBeenCalledWith({ focusTarget: 'notifications' });
		expect(chatFocusSpy).not.toHaveBeenCalled();

		// Step 4: Account menu -> underlying view.
		expect(controller.stepBack()).toBe(false);
		expect(dismissMenu).toHaveBeenCalledWith({ restoreFocus: true });
		expect(controller.trail).toHaveLength(0);

		// 2) Rapid Back mid-closing skips reopening the menu and dismisses straight to chat input.
		reopenMenu.mockClear();
		chatFocusSpy.mockClear();
		controller.openExternal({
			id: 'account-menu',
			backLabel: 'Back to account menu',
			reopen: reopenMenu,
			dismiss: dismissMenu
		});
		controller.open('settings', {
			preserveTrail: true,
			predecessorFocusTarget: 'settings',
			resolveReturnFocusEl: () => chatInput
		});
		controller.markOpen();
		expect(controller.stepBack()).toBe(true);
		expect(controller.phase).toBe('closing');
		expect(controller.stepBack()).toBe(false);
		expect(controller.phase).toBe('closed');
		expect(reopenMenu).not.toHaveBeenCalled();
		expect(chatFocusSpy).toHaveBeenCalledWith({ preventScroll: true });

		// 3) Panel opened without a predecessor dismisses directly without calling menu reopen.
		reopenMenu.mockClear();
		chatFocusSpy.mockClear();
		controller.open('settings', { resolveReturnFocusEl: () => chatInput });
		controller.markOpen();
		expect(controller.canGoBack).toBe(false);
		expect(controller.backLabel).toBeNull();
		expect(controller.stepBack()).toBe(false);
		controller.finishClose();
		expect(reopenMenu).not.toHaveBeenCalled();
		expect(chatFocusSpy).toHaveBeenCalledWith({ preventScroll: true });

		// 4) Rapid Back mid-panel-return skips Notifications and retargets straight to account menu,
		//    or dismisses directly to chat input when there is no external predecessor.
		reopenMenu.mockClear();
		chatFocusSpy.mockClear();
		controller.openExternal({
			id: 'account-menu',
			backLabel: 'Back to account menu',
			reopen: reopenMenu,
			dismiss: dismissMenu
		});
		controller.open('notifications', {
			preserveTrail: true,
			predecessorFocusTarget: 'notifications',
			resolveReturnFocusEl: () => chatInput
		});
		controller.markOpen();
		controller.open('settings', {
			preserveTrail: true,
			settingsCategory: 'notifications'
		});
		controller.markOpen();

		expect(controller.stepBack()).toBe(true);
		expect(controller.phase).toBe('closing');
		expect(controller.returningToPanel?.panel).toBe('notifications');
		const firstCloseSeq = controller.closeSequence;

		expect(controller.stepBack()).toBe(true);
		expect(controller.phase).toBe('closing');
		expect(controller.closeSequence).toBe(firstCloseSeq + 1);
		expect(controller.returningToPanel).toBeNull();
		expect(controller.returningToExternal?.id).toBe('account-menu');
		controller.finishClose();
		expect(reopenMenu).toHaveBeenCalledWith({ focusTarget: 'notifications' });
		expect(chatFocusSpy).not.toHaveBeenCalled();
		controller.close({ immediate: true, restoreFocus: false });

		reopenMenu.mockClear();
		chatFocusSpy.mockClear();
		controller.open('notifications', { resolveReturnFocusEl: () => chatInput });
		controller.markOpen();
		controller.open('settings', { preserveTrail: true, settingsCategory: 'notifications' });
		controller.markOpen();

		expect(controller.stepBack()).toBe(true);
		expect(controller.returningToPanel?.panel).toBe('notifications');
		expect(controller.stepBack()).toBe(false);
		expect(controller.phase).toBe('closed');
		expect(controller.returningToPanel).toBeNull();
		expect(reopenMenu).not.toHaveBeenCalled();
		expect(chatFocusSpy).toHaveBeenCalledWith({ preventScroll: true });
	});

	it('defers clearing panel state until external restore completes, handles prepareReturn overlap, updateExternal, and rapid Back abort', () => {
		vi.useFakeTimers();
		try {
			const chatInput = document.createElement('input');
			document.body.append(chatInput);
			const chatFocusSpy = vi.spyOn(chatInput, 'focus');

			const controller = new ContentOverlayController<'settings' | 'notifications'>();
			const returnRect: MorphRect = { left: 266, top: 440, width: 272, height: 320 };
			const dismissMenu = vi.fn();
			const updatedDismiss = vi.fn();

			// 1) Desktop handoff: finishClose triggers reopen -> requestExternalRestore -> stays mounted until completeExternalRestore.
			controller.openExternal({
				id: 'account-menu',
				backLabel: 'Back to account menu',
				resolveReturnRect: () => returnRect,
				reopen: ({ focusTarget }) => {
					controller.requestExternalRestore('account-menu', focusTarget, { handoff: 'morph' });
				},
				dismiss: dismissMenu
			});
			controller.open('settings', {
				preserveTrail: true,
				predecessorFocusTarget: 'settings',
				resolveReturnFocusEl: () => chatInput
			});
			controller.markOpen();

			expect(controller.stepBack()).toBe(true);
			expect(controller.phase).toBe('closing');
			expect(controller.returningToExternal?.id).toBe('account-menu');
			expect(controller.resolveReturnTargetRect()).toEqual(returnRect);

			controller.finishClose();
			expect(controller.phase).toBe('closing');
			expect(controller.visible).toBe(true);
			const consumed = controller.consumeExternalRestore('account-menu');
			expect(consumed).toEqual(
				expect.objectContaining({
					id: 'account-menu',
					focusTarget: 'settings',
					handoff: 'morph'
				})
			);

			// updateExternal updates callbacks without tearing down the mounted panel mid-handoff.
			controller.updateExternal('account-menu', { dismiss: updatedDismiss });
			expect(controller.visible).toBe(true);

			controller.completeExternalRestore('account-menu');
			expect(controller.phase).toBe('closed');
			expect(controller.visible).toBe(false);
			expect(chatFocusSpy).not.toHaveBeenCalled();

			// 2) Safety timeout clears panel state if completeExternalRestore never arrives.
			controller.open('notifications', {
				preserveTrail: true,
				predecessorFocusTarget: 'notifications',
				resolveReturnFocusEl: () => chatInput
			});
			controller.markOpen();
			controller.stepBack();
			controller.finishClose();
			expect(controller.visible).toBe(true);
			vi.advanceTimersByTime(EXTERNAL_RESTORE_READY_TIMEOUT_MS);
			expect(controller.phase).toBe('closed');
			expect(controller.visible).toBe(false);

			// 3) Mobile prepareReturn overlap: completeExternalRestore before finishClose waits for finishClose,
			//    and rapid Back mid-handoff dismisses the prepared external surface without stealing chat focus.
			const reopenSpy = vi.fn();
			const mobileDismiss = vi.fn();
			controller.openExternal({
				id: 'account-menu',
				backLabel: 'Back to account menu',
				prepareReturn: ({ focusTarget }) => {
					controller.requestExternalRestore('account-menu', focusTarget, {
						openedMobileSheet: true,
						handoff: 'immediate'
					});
					return true;
				},
				reopen: reopenSpy,
				dismiss: mobileDismiss
			});
			controller.open('settings', {
				preserveTrail: true,
				predecessorFocusTarget: 'settings',
				resolveReturnFocusEl: () => chatInput
			});
			controller.markOpen();

			expect(controller.stepBack()).toBe(true);
			expect(controller.pendingExternalRestore?.openedMobileSheet).toBe(true);
			controller.completeExternalRestore('account-menu');
			expect(controller.phase).toBe('closing');
			controller.finishClose();
			expect(reopenSpy).not.toHaveBeenCalled();
			expect(controller.phase).toBe('closed');

			// Rapid Back during prepared overlap dismisses the external surface and restores chat focus.
			chatFocusSpy.mockClear();
			mobileDismiss.mockClear();
			controller.open('settings', {
				preserveTrail: true,
				predecessorFocusTarget: 'settings',
				resolveReturnFocusEl: () => chatInput
			});
			controller.markOpen();
			expect(controller.stepBack()).toBe(true);
			expect(controller.stepBack()).toBe(false);
			expect(mobileDismiss).toHaveBeenCalledWith({ restoreFocus: false });
			expect(controller.phase).toBe('closed');
			expect(chatFocusSpy).toHaveBeenCalledWith({ preventScroll: true });
		} finally {
			vi.useRealTimers();
		}
	});
});

describe('card-morph helpers', () => {
	it('captures positive connected rects and rejects hidden or disconnected elements', () => {
		const el = document.createElement('div');
		expect(captureElementRect(el)).toBeNull();

		document.body.append(el);
		vi.spyOn(el, 'getBoundingClientRect').mockReturnValue(new DOMRect(10, 20, 0, 100));
		expect(captureElementRect(el)).toBeNull();

		vi.spyOn(el, 'getBoundingClientRect').mockReturnValue(new DOMRect(10, 20, 272, 340));
		expect(captureElementRect(el)).toEqual({ left: 10, top: 20, width: 272, height: 340 });
	});

	it('creates bottom-left corner anchor rects with the shared 36px size', () => {
		expect(OVERLAY_CLOSE_ANCHOR_SIZE_PX).toBe(36);
		expect(createCornerAnchorRect({ left: 57, bottom: 788 })).toEqual({
			left: 57,
			top: 752,
			width: 36,
			height: 36
		});
		expect(createCornerAnchorRect({ left: 265, bottom: 784, size: 40 })).toEqual({
			left: 265,
			top: 744,
			width: 40,
			height: 40
		});
	});

	it('locks geometry during WAAPI expand/collapse morphs and restores inline styles on finish or cancel', async () => {
		const cardEl = document.createElement('div');
		const innerEl = document.createElement('div');
		const scrimEl = document.createElement('div');
		document.body.append(scrimEl, cardEl);
		cardEl.append(innerEl);

		const resolvers: (() => void)[] = [];
		const cancelled: Animation[] = [];
		const makeAnimate = () =>
			vi.fn(() => {
				let resolve!: () => void;
				const finished = new Promise<void>((r) => (resolve = r));
				resolvers.push(resolve);
				const anim = {
					finished,
					cancel() {
						cancelled.push(anim);
						resolve();
					}
				} as unknown as Animation;
				return anim;
			});

		cardEl.animate = makeAnimate();
		innerEl.animate = makeAnimate();
		scrimEl.animate = makeAnimate();

		const onExpandDone = vi.fn();
		runCardExpandMorph({
			cardEl,
			innerEl,
			scrimEl,
			fromRect: { left: 266, top: 440, width: 272, height: 320 },
			targetRect: { left: 268, top: 12, width: 920, height: 776 },
			onComplete: onExpandDone
		});

		expect(CARD_EXPAND_DURATION_MS).toBe(440);
		expect(CARD_EXPAND_EASING).toBe('cubic-bezier(0.2, 0, 0, 1)');
		expect(CARD_COLLAPSE_DURATION_MS).toBe(320);
		expect(CARD_COLLAPSE_EASING).toBe('cubic-bezier(0.55, 0, 0.18, 1)');

		expect(cardEl.style.position).toBe('fixed');
		expect(innerEl.style.width).toBe('920px');
		expect(innerEl.style.height).toBe('776px');
		expect(cardEl.animate).toHaveBeenCalledWith(
			expect.any(Array),
			expect.objectContaining({
				duration: CARD_EXPAND_DURATION_MS,
				easing: CARD_EXPAND_EASING
			})
		);
		expect(onExpandDone).not.toHaveBeenCalled();

		for (const resolve of resolvers.splice(0)) resolve();
		await Promise.resolve();
		await Promise.resolve();

		expect(cardEl.style.position).toBe('');
		expect(innerEl.style.width).toBe('');
		expect(onExpandDone).toHaveBeenCalledOnce();

		// Collapse cancel cleans up inline styles without calling onComplete.
		const onCollapseDone = vi.fn();
		const handle = runCardCollapseMorph({
			cardEl,
			innerEl,
			scrimEl,
			fromRect: { left: 268, top: 12, width: 920, height: 776 },
			targetRect: { left: 8, top: 740, width: 240, height: 40 },
			onComplete: onCollapseDone
		});

		expect(cardEl.style.position).toBe('fixed');
		expect(cardEl.animate).toHaveBeenLastCalledWith(
			expect.any(Array),
			expect.objectContaining({
				duration: CARD_COLLAPSE_DURATION_MS,
				easing: CARD_COLLAPSE_EASING
			})
		);
		handle.cancel();
		await Promise.resolve();

		expect(cancelled.length).toBeGreaterThan(0);
		expect(cardEl.style.position).toBe('');
		expect(innerEl.style.width).toBe('');
		expect(onCollapseDone).not.toHaveBeenCalled();
	});

	it('keeps card opaque and geometry-locked until cancel during handoff collapse morphs', async () => {
		const cardEl = document.createElement('div');
		const innerEl = document.createElement('div');
		const scrimEl = document.createElement('div');
		document.body.append(scrimEl, cardEl);
		cardEl.append(innerEl);

		const resolvers: (() => void)[] = [];
		const cardKeyframes: Keyframe[][] = [];
		const makeAnimate = (capture?: Keyframe[][]) =>
			vi.fn((keyframes?: Keyframe[] | PropertyIndexedKeyframes | null) => {
				if (capture && Array.isArray(keyframes)) {
					capture.push(keyframes);
				}
				let resolve!: () => void;
				const finished = new Promise<void>((r) => (resolve = r));
				resolvers.push(resolve);
				return {
					finished,
					cancel() {
						resolve();
					}
				} as unknown as Animation;
			});

		cardEl.animate = makeAnimate(cardKeyframes);
		innerEl.animate = makeAnimate();
		scrimEl.animate = makeAnimate();

		const onDone = vi.fn();
		const handle = runCardCollapseMorph({
			cardEl,
			innerEl,
			scrimEl,
			fromRect: { left: 268, top: 12, width: 920, height: 776 },
			targetRect: { left: 266, top: 440, width: 272, height: 320 },
			handoff: true,
			onComplete: onDone
		});

		expect(cardKeyframes).toHaveLength(1);
		expect(cardKeyframes[0]).toEqual([
			{ left: '268px', top: '12px', width: '920px', height: '776px', opacity: 1 },
			{ left: '266px', top: '440px', width: '272px', height: '320px', opacity: 1 }
		]);

		for (const resolve of resolvers.splice(0)) resolve();
		await Promise.resolve();
		await Promise.resolve();

		expect(onDone).toHaveBeenCalledOnce();
		// Geometry lock remains active after completion until the overlay unmounts/cancels.
		expect(cardEl.style.position).toBe('fixed');
		expect(innerEl.style.width).toBe('920px');

		handle.cancel();
		expect(cardEl.style.position).toBe('');
		expect(innerEl.style.width).toBe('');
	});

	it('honors the in-app Reduce motion preference over OS prefers-reduced-motion', () => {
		const cardEl = document.createElement('div');
		const innerEl = document.createElement('div');
		cardEl.append(innerEl);
		document.body.append(cardEl);
		const animate = vi.fn(
			() => ({ finished: Promise.resolve(), cancel() {} }) as unknown as Animation
		);
		cardEl.animate = animate;
		innerEl.animate = animate;

		const rect: MorphRect = { left: 10, top: 10, width: 400, height: 300 };

		// OS reduced motion off, in-app Reduce motion ON -> skips WAAPI animations immediately.
		vi.stubGlobal(
			'matchMedia',
			vi.fn(() => ({
				matches: false,
				media: '(prefers-reduced-motion: reduce)',
				addEventListener() {},
				removeEventListener() {}
			}))
		);
		const stopOn = applyReduceMotionPreference('on');
		expect(document.documentElement.dataset.reduceMotion).toBe('true');
		expect(reducedMotion.active).toBe(true);
		const onDone = vi.fn();
		runCardExpandMorph({
			cardEl,
			innerEl,
			fromRect: rect,
			targetRect: rect,
			onComplete: onDone
		});
		expect(animate).not.toHaveBeenCalled();
		expect(onDone).toHaveBeenCalledOnce();
		stopOn();

		// OS reduced motion ON, in-app Reduce motion OFF -> still animates.
		vi.stubGlobal(
			'matchMedia',
			vi.fn(() => ({
				matches: true,
				media: '(prefers-reduced-motion: reduce)',
				addEventListener() {},
				removeEventListener() {}
			}))
		);
		const stopOff = applyReduceMotionPreference('off');
		expect(document.documentElement.dataset.reduceMotion).toBe('false');
		expect(reducedMotion.active).toBe(false);
		runCardExpandMorph({
			cardEl,
			innerEl,
			fromRect: rect,
			targetRect: rect,
			onComplete: vi.fn()
		});
		expect(animate).toHaveBeenCalled();
		stopOff();
	});

	it('staggers header, nav, and body reveal beats during expand morphs', async () => {
		const cardEl = document.createElement('div');
		const innerEl = document.createElement('div');
		const headerChrome = document.createElement('header');
		headerChrome.dataset.overlayRevealChrome = 'header';
		const headerMotion = document.createElement('div');
		headerMotion.dataset.overlayRevealMotion = 'header';
		headerChrome.append(headerMotion);

		const navChrome = document.createElement('aside');
		navChrome.dataset.overlayRevealChrome = 'nav';
		const navMotion = document.createElement('div');
		navMotion.dataset.overlayRevealMotion = 'nav';
		navChrome.append(navMotion);

		const bodyChrome = document.createElement('section');
		bodyChrome.dataset.overlayRevealChrome = 'body';
		const bodyMotion = document.createElement('div');
		bodyMotion.dataset.overlayRevealMotion = 'body';
		bodyChrome.append(bodyMotion);

		innerEl.append(headerChrome, navChrome, bodyChrome);
		cardEl.append(innerEl);
		document.body.append(cardEl);

		const makeAnimate = () =>
			vi.fn(() => ({ finished: Promise.resolve(), cancel() {} }) as unknown as Animation);

		for (const el of [
			cardEl,
			innerEl,
			headerChrome,
			headerMotion,
			navChrome,
			navMotion,
			bodyChrome,
			bodyMotion
		]) {
			el.animate = makeAnimate();
		}

		const fromRect: MorphRect = { left: 266, top: 440, width: 272, height: 320 };
		const targetRect: MorphRect = { left: 268, top: 12, width: 920, height: 776 };

		runCardExpandMorph({
			cardEl,
			innerEl,
			fromRect,
			targetRect,
			onComplete: vi.fn()
		});

		expect(OVERLAY_REVEAL_BASE_DELAY_MS).toBe(90);
		expect(OVERLAY_REVEAL_STAGGER_MS).toBe(35);
		expect(OVERLAY_REVEAL_DURATION_MS).toBe(280);

		const expectedTiming = (beatIndex: number) =>
			expect.objectContaining({
				duration: OVERLAY_REVEAL_DURATION_MS,
				delay: OVERLAY_REVEAL_BASE_DELAY_MS + beatIndex * OVERLAY_REVEAL_STAGGER_MS,
				fill: 'backwards',
				easing: OVERLAY_REVEAL_EASING
			});

		expect(headerChrome.animate).toHaveBeenCalledWith(
			[{ opacity: 0 }, { opacity: 1 }],
			expectedTiming(0)
		);
		expect(headerMotion.animate).toHaveBeenCalledWith(
			[{ transform: 'translateY(5px)' }, { transform: 'translateY(0)' }],
			expectedTiming(0)
		);
		expect(navChrome.animate).toHaveBeenCalledWith(
			[{ opacity: 0 }, { opacity: 1 }],
			expectedTiming(1)
		);
		expect(navMotion.animate).toHaveBeenCalledWith(
			[{ transform: 'translateY(8px)' }, { transform: 'translateY(0)' }],
			expectedTiming(1)
		);
		expect(bodyChrome.animate).toHaveBeenCalledWith(
			[{ opacity: 0 }, { opacity: 1 }],
			expectedTiming(2)
		);
		expect(bodyMotion.animate).toHaveBeenCalledWith(
			[{ transform: 'translateY(10px) scale(0.992)' }, { transform: 'translateY(0) scale(1)' }],
			expectedTiming(2)
		);
		expect(innerEl.animate).not.toHaveBeenCalled();
	});

	it('resolves live full and compact overlay rects from backdrop padding and fallback bounds', () => {
		const backdropEl = document.createElement('div');
		backdropEl.style.padding = '12px';
		document.body.append(backdropEl);
		vi.spyOn(backdropEl, 'getBoundingClientRect').mockReturnValue(new DOMRect(256, 0, 944, 800));

		expect(COMPACT_OVERLAY_WIDTH_REM).toBe(23.5);
		expect(COMPACT_OVERLAY_HEIGHT_REM).toBe(34);

		expect(resolveOverlaySizeRect({ size: 'full', backdropEl })).toEqual({
			left: 268,
			top: 12,
			width: 920,
			height: 776
		});

		expect(resolveOverlaySizeRect({ size: 'compact', backdropEl })).toEqual({
			left: 268,
			top: 244,
			width: 376,
			height: 544
		});

		// Narrow mobile viewport clamps compact size to backdrop content box.
		backdropEl.style.padding = '8px';
		vi.spyOn(backdropEl, 'getBoundingClientRect').mockReturnValue(new DOMRect(0, 0, 360, 500));
		expect(resolveOverlaySizeRect({ size: 'compact', backdropEl })).toEqual({
			left: 8,
			top: 8,
			width: 344,
			height: 484
		});

		// Fallback box is used when backdrop has no layout rect (e.g. jsdom).
		vi.spyOn(backdropEl, 'getBoundingClientRect').mockReturnValue(new DOMRect(0, 0, 0, 0));
		expect(
			resolveOverlaySizeRect({
				size: 'compact',
				backdropEl,
				fallbackBox: { left: 268, top: 12, width: 920, height: 776 }
			})
		).toEqual({
			left: 268,
			top: 244,
			width: 376,
			height: 544
		});
	});

	it('reveals inner content with a 140ms upward fade and respects reduced motion and cancel', async () => {
		const innerEl = document.createElement('div');
		document.body.append(innerEl);

		let resolveReveal!: () => void;
		const animate = vi.fn(() => {
			const finished = new Promise<void>((resolve) => {
				resolveReveal = resolve;
			});
			return { finished, cancel: resolveReveal } as unknown as Animation;
		});
		innerEl.animate = animate;

		const onComplete = vi.fn();
		runCardContentReveal({ innerEl, onComplete });

		expect(CARD_CONTENT_REVEAL_DURATION_MS).toBe(140);
		expect(CARD_CONTENT_REVEAL_EASING).toBe('ease-out');
		expect(animate).toHaveBeenCalledWith(
			[
				{ opacity: 0, transform: 'translateY(4px)' },
				{ opacity: 1, transform: 'translateY(0)' }
			],
			{
				duration: CARD_CONTENT_REVEAL_DURATION_MS,
				easing: CARD_CONTENT_REVEAL_EASING,
				fill: 'backwards'
			}
		);
		expect(onComplete).not.toHaveBeenCalled();

		resolveReveal();
		await Promise.resolve();
		await Promise.resolve();
		expect(onComplete).toHaveBeenCalledOnce();

		// Cancel suppresses onComplete.
		const onCancelled = vi.fn();
		const handle = runCardContentReveal({ innerEl, onComplete: onCancelled });
		handle.cancel();
		await Promise.resolve();
		await Promise.resolve();
		expect(onCancelled).not.toHaveBeenCalled();

		// Reduced motion skips WAAPI and completes synchronously.
		animate.mockClear();
		const stopReduced = applyReduceMotionPreference('on');
		try {
			const onReduced = vi.fn();
			runCardContentReveal({ innerEl, onComplete: onReduced });
			expect(animate).not.toHaveBeenCalled();
			expect(onReduced).toHaveBeenCalledOnce();
		} finally {
			stopReduced();
		}
	});
});

describe('AppContentOverlay', () => {
	it('renders Settings, closes via X/scrim/Escape, respects nested AlertDialog Escape, and resets on reopen', async () => {
		const trigger = document.createElement('button');
		trigger.textContent = 'Account';
		document.body.append(trigger);

		const container = document.createElement('div');
		document.body.append(container);

		const controller = new ContentOverlayController<AppOverlayPanel>();
		mounted = mount(AppContentOverlay, { target: container, props: { controller } });
		await flushUi();

		expect(document.querySelector('[data-content-overlay]')).toBeNull();

		// Open Settings.
		controller.open('settings', { returnFocusEl: trigger });
		await flushUi();

		const dialog = document.querySelector<HTMLElement>('[data-content-overlay]');
		expect(dialog).not.toBeNull();
		expect(dialog?.getAttribute('role')).toBe('dialog');
		expect(dialog?.getAttribute('aria-modal')).toBe('false');
		expect(dialog?.getAttribute('data-overlay-panel')).toBe('settings');
		expect(dialog?.getAttribute('data-overlay-state')).toBe('open');
		expect(document.activeElement?.id).toBe('content-overlay-title');
		expect(document.querySelector('[data-overlay-close]')?.getAttribute('aria-label')).toBe(
			'Close settings'
		);

		// Navigate to Notifications and type a search query.
		document.querySelector<HTMLButtonElement>('[data-settings-category="notifications"]')?.click();
		await flushUi();
		const searchInput = document.querySelector<HTMLInputElement>('[aria-label="Search settings"]')!;
		searchInput.value = 'emote';
		searchInput.dispatchEvent(new Event('input', { bubbles: true }));
		await flushUi();
		expect(document.querySelector('#settings-category-title')?.textContent?.trim()).toBe(
			'Search results'
		);

		// Open nested Reset AlertDialog: Escape must NOT close the Settings overlay underneath.
		document.querySelector<HTMLButtonElement>('[aria-label="Reset settings"] > button')?.click();
		await flushUi();
		expect(document.querySelector('[role="alertdialog"][data-state="open"]')).not.toBeNull();

		document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
		await flushUi();
		expect(document.querySelector('[data-content-overlay]')).not.toBeNull();
		expect(document.querySelector('[role="alertdialog"][data-state="open"]')).toBeNull();

		// Now with no nested dialog open, Escape closes the Settings overlay and restores focus.
		window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
		await flushUi();
		expect(document.querySelector('[data-content-overlay]')).toBeNull();
		expect(document.activeElement).toBe(trigger);

		// Reopening resets to Chat category with cleared search.
		controller.open('settings', { returnFocusEl: trigger });
		await flushUi();
		expect(document.querySelector<HTMLInputElement>('[aria-label="Search settings"]')?.value).toBe(
			''
		);
		expect(document.querySelector('#settings-category-title')?.textContent?.trim()).toBe('Chat');

		// Closing via X button restores focus.
		document.querySelector<HTMLButtonElement>('[data-overlay-close]')?.click();
		await flushUi();
		expect(document.querySelector('[data-content-overlay]')).toBeNull();
		expect(document.activeElement).toBe(trigger);

		// Closing via scrim click restores focus.
		controller.open('settings', { returnFocusEl: trigger });
		await flushUi();
		document.querySelector<HTMLElement>('[data-content-overlay-scrim]')?.click();
		await flushUi();
		expect(document.querySelector('[data-content-overlay]')).toBeNull();
		expect(document.activeElement).toBe(trigger);

		// A tooltip calling preventDefault() and closing synchronously on document Escape
		// still does not trap Escape from closing the overlay.
		controller.open('settings', { returnFocusEl: trigger });
		await flushUi();
		const fakeTooltip = document.createElement('div');
		fakeTooltip.setAttribute('data-tooltip-content', '');
		fakeTooltip.setAttribute('data-state', 'instant-open');
		document.body.append(fakeTooltip);
		const closeTooltipOnDoc = (event: KeyboardEvent) => {
			if (event.key === 'Escape') {
				event.preventDefault();
				fakeTooltip.setAttribute('data-state', 'closed');
			}
		};
		document.addEventListener('keydown', closeTooltipOnDoc);
		try {
			document.dispatchEvent(
				new KeyboardEvent('keydown', {
					key: 'Escape',
					bubbles: true,
					cancelable: true
				})
			);
			await flushUi();
			expect(document.querySelector('[data-content-overlay]')).toBeNull();
		} finally {
			document.removeEventListener('keydown', closeTooltipOnDoc);
			fakeTooltip.remove();
		}
	});

	it('resolves dynamic close-target corner rects at close time while still restoring trigger focus', async () => {
		const trigger = document.createElement('button');
		trigger.textContent = 'Account';
		document.body.append(trigger);
		vi.spyOn(trigger, 'getBoundingClientRect').mockReturnValue(new DOMRect(8, 748, 32, 40));

		const container = document.createElement('div');
		document.body.append(container);

		const controller = new ContentOverlayController<AppOverlayPanel>();
		mounted = mount(AppContentOverlay, { target: container, props: { controller } });
		await flushUi();

		let sidebarRight = 48;
		const resolveCloseTargetRect = vi.fn(() =>
			createCornerAnchorRect({ left: sidebarRight + 9, bottom: 788 })
		);

		controller.open('settings', {
			returnFocusEl: trigger,
			resolveCloseTargetRect
		});
		await flushUi();
		expect(resolveCloseTargetRect).not.toHaveBeenCalled();

		const dialog = document.querySelector<HTMLElement>('[data-content-overlay]')!;
		vi.spyOn(dialog, 'getBoundingClientRect').mockReturnValue(new DOMRect(60, 12, 920, 776));
		const capturedKeyframes: Keyframe[][] = [];
		dialog.animate = vi.fn((keyframes) => {
			if (Array.isArray(keyframes)) {
				capturedKeyframes.push(keyframes);
			}
			return { finished: Promise.resolve(), cancel() {} } as unknown as Animation;
		});

		// Simulate sidebar expanding while Settings is open before closing.
		sidebarRight = 256;
		controller.close();
		await flushUi();

		expect(resolveCloseTargetRect).toHaveBeenCalledOnce();
		const finalFrame = capturedKeyframes.at(-1)?.at(-1);
		expect(finalFrame).toEqual(
			expect.objectContaining({
				left: '265px',
				top: '752px',
				width: '36px',
				height: '36px',
				opacity: 0
			})
		);
		expect(document.querySelector('[data-content-overlay]')).toBeNull();
		expect(document.activeElement).toBe(trigger);
	});

	it('does not render a skeleton placeholder while opening Settings', async () => {
		const container = document.createElement('div');
		document.body.append(container);

		const controller = new ContentOverlayController<AppOverlayPanel>();
		mounted = mount(AppContentOverlay, { target: container, props: { controller } });
		await flushUi();

		const resolvers: (() => void)[] = [];
		const origProtoAnimate = HTMLElement.prototype.animate;
		const origProtoRect = HTMLElement.prototype.getBoundingClientRect;
		HTMLElement.prototype.getBoundingClientRect = function () {
			if (this.hasAttribute('data-content-overlay')) {
				return new DOMRect(268, 12, 920, 776);
			}
			return origProtoRect.call(this);
		};
		HTMLElement.prototype.animate = function () {
			let resolve!: () => void;
			const finished = new Promise<void>((r) => (resolve = r));
			resolvers.push(resolve);
			return { finished, cancel: resolve } as unknown as Animation;
		};

		try {
			controller.open('settings', {
				sourceRect: { left: 266, top: 440, width: 272, height: 320 }
			});
			await flushUi();

			expect(controller.phase).toBe('opening');
			expect(document.querySelector('[data-overlay-skeleton]')).toBeNull();
			expect(document.querySelector('[data-settings-skeleton]')).toBeNull();

			for (const resolve of resolvers.splice(0)) resolve();
			await flushUi();

			expect(controller.phase).toBe('open');
			expect(document.querySelector('[data-settings-page]')).not.toBeNull();
			expect(document.querySelector('[data-overlay-skeleton]')).toBeNull();
		} finally {
			HTMLElement.prototype.animate = origProtoAnimate;
			HTMLElement.prototype.getBoundingClientRect = origProtoRect;
		}
	});

	it('renders notifications as a compact transparent-scrim panel without a skeleton and morphs into Settings notifications', async () => {
		const container = document.createElement('div');
		document.body.append(container);

		const controller = new ContentOverlayController<AppOverlayPanel>();
		mounted = mount(AppContentOverlay, { target: container, props: { controller } });
		await flushUi();

		const resolvers: (() => void)[] = [];
		const origProtoAnimate = HTMLElement.prototype.animate;
		const origProtoRect = HTMLElement.prototype.getBoundingClientRect;
		HTMLElement.prototype.getBoundingClientRect = function () {
			if (this.hasAttribute('data-content-overlay')) {
				return new DOMRect(268, 240, 376, 544);
			}
			return origProtoRect.call(this);
		};
		HTMLElement.prototype.animate = function () {
			let resolve!: () => void;
			const finished = new Promise<void>((r) => (resolve = r));
			resolvers.push(resolve);
			return { finished, cancel: resolve } as unknown as Animation;
		};

		try {
			controller.open('notifications', {
				sourceRect: { left: 266, top: 440, width: 272, height: 320 }
			});
			await flushUi();

			expect(controller.phase).toBe('opening');
			const dialog = document.querySelector<HTMLElement>('[data-content-overlay]')!;
			const scrim = document.querySelector<HTMLElement>('[data-content-overlay-scrim]')!;
			expect(dialog.dataset.overlayPanel).toBe('notifications');
			expect(dialog.dataset.overlaySize).toBe('compact');
			expect(scrim.dataset.overlayScrim).toBe('transparent');
			expect(document.querySelector('[data-overlay-skeleton]')).toBeNull();
			expect(document.querySelector('[data-notifications-skeleton]')).toBeNull();

			for (const resolve of resolvers.splice(0)) resolve();
			await flushUi();

			expect(controller.phase).toBe('open');
			expect(document.querySelector('[data-notifications-panel]')).not.toBeNull();

			// Clicking the header settings shortcut morphs directly into Settings -> Notifications.
			document.querySelector<HTMLButtonElement>('[data-notifications-settings]')!.click();
			await flushUi();

			expect(controller.panel).toBe('settings');
			expect(controller.phase).toBe('opening');
			expect(controller.settingsCategory).toBe('notifications');
			expect(controller.sourceRect).toEqual({ left: 268, top: 240, width: 376, height: 544 });
			expect(document.querySelector('[data-overlay-skeleton]')).toBeNull();
			expect(document.querySelector('[data-settings-skeleton]')).toBeNull();

			for (const resolve of resolvers.splice(0)) resolve();
			await flushUi();

			expect(controller.phase).toBe('open');
			const activeCategory = document.querySelector<HTMLElement>(
				'[data-settings-category="notifications"]'
			);
			expect(activeCategory?.getAttribute('aria-current')).toBe('page');
		} finally {
			HTMLElement.prototype.animate = origProtoAnimate;
			HTMLElement.prototype.getBoundingClientRect = origProtoRect;
		}
	});

	it('hides header Back without a predecessor, preserves Notifications tab and focuses triggering control or heading fallback on return', async () => {
		const container = document.createElement('div');
		document.body.append(container);

		const controller = new ContentOverlayController<AppOverlayPanel>();
		mounted = mount(AppContentOverlay, { target: container, props: { controller } });
		await flushUi();

		// Direct Notifications open without predecessor hides the header Back button.
		controller.open('notifications');
		await flushUi();
		expect(document.querySelector('[data-overlay-back]')).toBeNull();

		// Switch to Live tab -> click empty-state Settings CTA.
		document.querySelector<HTMLButtonElement>('[data-notifications-filter="go_live"]')!.click();
		await flushUi();
		document.querySelector<HTMLButtonElement>('[data-notifications-empty-settings]')!.click();
		await flushUi();

		expect(controller.panel).toBe('settings');
		const backBtn = document.querySelector<HTMLButtonElement>('[data-overlay-back]');
		expect(backBtn).not.toBeNull();
		expect(backBtn?.getAttribute('aria-label')).toBe('Back to Notifications');

		// Clicking header Back returns to Notifications on Live tab and focuses the empty-state CTA.
		backBtn!.click();
		await flushUi();
		expect(controller.panel).toBe('notifications');
		expect(document.querySelector('[data-overlay-back]')).toBeNull();
		expect(
			document.querySelector('[data-notifications-filter="go_live"]')?.getAttribute('aria-selected')
		).toBe('true');
		expect(document.activeElement?.hasAttribute('data-notifications-empty-settings')).toBe(true);

		// Open Settings via empty-state CTA again, enable live alerts + channel so CTA disappears,
		// then click Back and verify focus falls back to the overlay heading.
		document.querySelector<HTMLButtonElement>('[data-notifications-empty-settings]')!.click();
		await flushUi();
		const configured = structuredClone(DEFAULT_APP_SETTINGS);
		configured.notifications.go_live_enabled = true;
		configured.notifications.go_live_channels = [{ provider: 'twitch', login: 'maya' }];
		native.emit(configured);
		await flushUi();

		document.querySelector<HTMLButtonElement>('[data-overlay-back]')!.click();
		await flushUi();
		expect(controller.panel).toBe('notifications');
		expect(document.querySelector('[data-notifications-empty-settings]')).toBeNull();
		expect(document.activeElement?.id).toBe('content-overlay-title');

		// Clicking header Settings shortcut then Back restores focus to the header Settings button.
		document.querySelector<HTMLButtonElement>('[data-notifications-settings]')!.click();
		await flushUi();
		document.querySelector<HTMLButtonElement>('[data-overlay-back]')!.click();
		await flushUi();
		expect(document.activeElement?.hasAttribute('data-notifications-settings')).toBe(true);

		// One more Back dismisses directly because there was no account menu predecessor.
		controller.stepBack();
		await flushUi();
		expect(document.querySelector('[data-content-overlay]')).toBeNull();
	});

	it('collapses Settings into Notifications with scrim fade-out, opaque handoff, and content reveal', async () => {
		const container = document.createElement('div');
		document.body.append(container);

		const controller = new ContentOverlayController<AppOverlayPanel>();
		mounted = mount(AppContentOverlay, { target: container, props: { controller } });
		await flushUi();

		const resolvers: (() => void)[] = [];
		const recorded: {
			target: HTMLElement;
			keyframes: Keyframe[];
			options?: KeyframeAnimationOptions;
		}[] = [];
		const origProtoAnimate = HTMLElement.prototype.animate;
		const origProtoRect = HTMLElement.prototype.getBoundingClientRect;

		HTMLElement.prototype.getBoundingClientRect = function () {
			if (this.hasAttribute('data-content-overlay-backdrop')) {
				return new DOMRect(256, 0, 944, 800);
			}
			if (this.hasAttribute('data-content-overlay')) {
				return this.dataset.overlaySize === 'compact'
					? new DOMRect(268, 244, 376, 544)
					: new DOMRect(268, 12, 920, 776);
			}
			return origProtoRect.call(this);
		};
		HTMLElement.prototype.animate = function (keyframes, options) {
			let resolve!: () => void;
			const finished = new Promise<void>((r) => (resolve = r));
			resolvers.push(resolve);
			if (Array.isArray(keyframes)) {
				recorded.push({
					target: this,
					keyframes: keyframes as Keyframe[],
					options: typeof options === 'number' ? { duration: options } : options
				});
			}
			return { finished, cancel: resolve } as unknown as Animation;
		};

		try {
			// Open Notifications, switch to Live tab, and enter Settings via empty-state CTA.
			controller.open('notifications', {
				sourceRect: { left: 266, top: 440, width: 272, height: 320 }
			});
			await flushUi();
			for (const resolve of resolvers.splice(0)) resolve();
			await flushUi();

			document.querySelector<HTMLButtonElement>('[data-notifications-filter="go_live"]')!.click();
			await flushUi();
			document.querySelector<HTMLButtonElement>('[data-notifications-empty-settings]')!.click();
			await flushUi();
			for (const resolve of resolvers.splice(0)) resolve();
			await flushUi();

			expect(controller.panel).toBe('settings');
			expect(controller.phase).toBe('open');

			const backdrop = document.querySelector<HTMLElement>('[data-content-overlay-backdrop]')!;
			backdrop.style.padding = '12px';
			const dialog = document.querySelector<HTMLElement>('[data-content-overlay]')!;
			const scrim = document.querySelector<HTMLElement>('[data-content-overlay-scrim]')!;
			const inner = dialog.firstElementChild as HTMLElement;

			recorded.length = 0;

			// Trigger Back from Settings -> Notifications.
			document.querySelector<HTMLButtonElement>('[data-overlay-back]')!.click();
			await flushUi();

			// Phase 1: Settings stays mounted while collapsing opaque into compact Notifications bounds.
			expect(controller.panel).toBe('settings');
			expect(controller.phase).toBe('closing');
			expect(scrim.dataset.overlayScrim).toBe('dimmed');

			const scrimFade = recorded.find((entry) => entry.target === scrim);
			expect(scrimFade?.keyframes).toEqual([{ opacity: 1 }, { opacity: 0 }]);

			const innerFade = recorded.find((entry) => entry.target === inner);
			expect(innerFade?.keyframes).toEqual([{ opacity: 1 }, { opacity: 0 }]);

			const cardCollapse = recorded.find((entry) => entry.target === dialog);
			expect(cardCollapse?.keyframes).toEqual([
				{ left: '268px', top: '12px', width: '920px', height: '776px', opacity: 1 },
				{ left: '268px', top: '244px', width: '376px', height: '544px', opacity: 1 }
			]);
			expect(cardCollapse?.options).toEqual(
				expect.objectContaining({
					duration: CARD_COLLAPSE_DURATION_MS,
					easing: CARD_COLLAPSE_EASING,
					fill: 'forwards'
				})
			);

			// Phase 2: Collapse finishes -> swaps to Notifications and reveals inner content synchronously.
			recorded.length = 0;
			for (const resolve of resolvers.splice(0)) resolve();
			await flushUi();

			expect(controller.panel).toBe('notifications');
			expect(controller.phase).toBe('opening');
			expect(controller.openTransition).toBe('reveal');
			expect(dialog.dataset.overlaySize).toBe('compact');
			expect(scrim.dataset.overlayScrim).toBe('transparent');
			expect(dialog.style.position).toBe('');

			const reveal = recorded.find((entry) => entry.target === inner);
			expect(reveal?.keyframes).toEqual([
				{ opacity: 0, transform: 'translateY(4px)' },
				{ opacity: 1, transform: 'translateY(0)' }
			]);
			expect(reveal?.options).toEqual(
				expect.objectContaining({
					duration: CARD_CONTENT_REVEAL_DURATION_MS,
					easing: CARD_CONTENT_REVEAL_EASING,
					fill: 'backwards'
				})
			);
			expect(recorded.some((entry) => entry.target === dialog)).toBe(false);

			// Phase 3: Reveal completes -> open, filter preserved, and triggering CTA focused.
			for (const resolve of resolvers.splice(0)) resolve();
			await flushUi();

			expect(controller.phase).toBe('open');
			expect(
				document
					.querySelector('[data-notifications-filter="go_live"]')
					?.getAttribute('aria-selected')
			).toBe('true');
			expect(document.activeElement?.hasAttribute('data-notifications-empty-settings')).toBe(true);
		} finally {
			HTMLElement.prototype.animate = origProtoAnimate;
			HTMLElement.prototype.getBoundingClientRect = origProtoRect;
		}
	});

	it('applies openFocusSelector on fresh open and when switching Settings category while already open', async () => {
		const container = document.createElement('div');
		document.body.append(container);

		const controller = new ContentOverlayController<AppOverlayPanel>();
		mounted = mount(AppContentOverlay, { target: container, props: { controller } });
		await flushUi();

		native.mock!.emitSnapshot('auth_permissions', {
			account_user_id: '2',
			account_login: 'jerod',
			scope_status: 'update_available',
			desired_scopes: ['user:read:chat', 'user:read:moderated_channels'],
			granted_scopes: ['user:read:chat'],
			missing_scopes: ['user:read:moderated_channels'],
			extra_scopes: [],
			upgrade: { kind: 'idle' }
		});
		await flushUi();

		// Fresh open directly into Settings -> App focuses the Update permissions button.
		controller.open('settings', {
			settingsCategory: 'app',
			openFocusSelector: '[data-update-permissions-button]'
		});
		await flushUi();

		expect(controller.phase).toBe('open');
		expect(
			document.querySelector('[data-settings-category="app"]')?.getAttribute('aria-current')
		).toBe('page');
		expect(document.activeElement?.hasAttribute('data-update-permissions-button')).toBe(true);

		// Switch to Chat inside Settings, then re-open Settings targeting App -> Account & permissions.
		document.querySelector<HTMLButtonElement>('[data-settings-category="chat"]')!.click();
		await flushUi();
		expect(
			document.querySelector('[data-settings-category="chat"]')?.getAttribute('aria-current')
		).toBe('page');

		controller.open('settings', {
			settingsCategory: 'app',
			openFocusSelector: '[data-update-permissions-button]'
		});
		await flushUi();

		expect(
			document.querySelector('[data-settings-category="app"]')?.getAttribute('aria-current')
		).toBe('page');
		expect(document.activeElement?.hasAttribute('data-update-permissions-button')).toBe(true);
	});
});
