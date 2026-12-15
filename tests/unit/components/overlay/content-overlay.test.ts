import { flushSync, mount, tick, unmount } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AppSettings, DesktopNotificationStatus } from '$lib/bindings';
import { DEFAULT_APP_SETTINGS } from '$lib/settings';
import type { DeliveryMode, StateUpdatePayload } from 'tauri-svelte-synced-store';
import { createSyncedStoreMock, MockChannel } from '../../../support/unit/synced-store-mock';

const native = vi.hoisted(() => ({
	mock: null as ReturnType<typeof createSyncedStoreMock> | null,
	emit(value: AppSettings) {
		this.mock!.emitSnapshot('app_settings', value);
	}
}));

vi.mock('$app/navigation', () => ({ goto: vi.fn() }));
vi.mock('$app/paths', () => ({ resolve: (path: string) => path }));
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

import AppContentOverlay from '$lib/components/overlay/app-content-overlay.svelte';
import { applyReduceMotionPreference, reducedMotion } from '$lib/motion.svelte';
import {
	CARD_COLLAPSE_DURATION_MS,
	CARD_COLLAPSE_EASING,
	CARD_EXPAND_DURATION_MS,
	CARD_EXPAND_EASING,
	OVERLAY_CLOSE_ANCHOR_SIZE_PX,
	OVERLAY_REVEAL_BASE_DELAY_MS,
	OVERLAY_REVEAL_DURATION_MS,
	OVERLAY_REVEAL_EASING,
	OVERLAY_REVEAL_STAGGER_MS,
	captureElementRect,
	createCornerAnchorRect,
	runCardCollapseMorph,
	runCardExpandMorph,
	type MorphRect
} from '$lib/overlay/card-morph';
import {
	ContentOverlayController,
	type AppOverlayPanel
} from '$lib/overlay/content-overlay.svelte';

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
		expect(CARD_EXPAND_EASING).toBe('cubic-bezier(0.55, 0, 0.18, 1)');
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

	it('staggers header, nav, and body reveal beats and animates the layout ghost during expand morphs', async () => {
		const cardEl = document.createElement('div');
		const skeletonEl = document.createElement('div');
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
		cardEl.append(skeletonEl, innerEl);
		document.body.append(cardEl);

		const makeAnimate = () =>
			vi.fn(() => ({ finished: Promise.resolve(), cancel() {} }) as unknown as Animation);

		for (const el of [
			cardEl,
			skeletonEl,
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
			skeletonEl,
			fromRect,
			targetRect,
			onComplete: vi.fn()
		});

		expect(skeletonEl.animate).toHaveBeenCalledWith(
			[
				{ opacity: 0, offset: 0 },
				{ opacity: 1, offset: 0.38 },
				{ opacity: 0, offset: 1 }
			],
			expect.objectContaining({
				duration: 220,
				delay: 40,
				fill: 'both'
			})
		);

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

		// Fallback fade (no fromRect) skips the layout ghost.
		const fallbackSkeleton = document.createElement('div');
		fallbackSkeleton.animate = makeAnimate();
		runCardExpandMorph({
			cardEl,
			innerEl,
			skeletonEl: fallbackSkeleton,
			fromRect: null,
			targetRect,
			onComplete: vi.fn()
		});
		expect(fallbackSkeleton.animate).not.toHaveBeenCalled();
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

	it('mounts the settings layout ghost only while opening and removes it once open', async () => {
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
			const skeletonHost = document.querySelector<HTMLElement>('[data-overlay-skeleton]');
			const settingsSkeleton = document.querySelector<HTMLElement>('[data-settings-skeleton]');
			expect(skeletonHost).not.toBeNull();
			expect(skeletonHost?.getAttribute('aria-hidden')).toBe('true');
			expect(settingsSkeleton?.getAttribute('data-skeleton-layout')).toBe('wide');

			for (const resolve of resolvers.splice(0)) resolve();
			await flushUi();

			expect(controller.phase).toBe('open');
			expect(document.querySelector('[data-overlay-skeleton]')).toBeNull();
		} finally {
			HTMLElement.prototype.animate = origProtoAnimate;
			HTMLElement.prototype.getBoundingClientRect = origProtoRect;
		}
	});

	it('renders notifications as a compact transparent-scrim panel with skeleton and morphs into Settings notifications', async () => {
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
			expect(document.querySelector('[data-notifications-skeleton]')).not.toBeNull();

			for (const resolve of resolvers.splice(0)) resolve();
			await flushUi();

			expect(controller.phase).toBe('open');
			expect(document.querySelector('[data-notifications-panel]')).not.toBeNull();

			// Clicking the header settings shortcut morphs directly into Settings -> Notifications.
			document.querySelector<HTMLButtonElement>('[data-notifications-settings]')!.click();
			await flushUi();

			expect(controller.panel).toBe('settings');
			expect(controller.settingsCategory).toBe('notifications');
			expect(controller.sourceRect).toEqual({ left: 268, top: 240, width: 376, height: 544 });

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
});
