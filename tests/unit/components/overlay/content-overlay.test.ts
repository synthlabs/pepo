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
		const result = await native.mock.invoke(command, args);
		if (result === undefined) throw new Error(`Unexpected command ${command}`);
		return result;
	}
}));

import AppContentOverlay from '$lib/components/overlay/app-content-overlay.svelte';
import {
	captureElementRect,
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
	document.body.replaceChildren();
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

		expect(cardEl.style.position).toBe('fixed');
		expect(innerEl.style.width).toBe('920px');
		expect(innerEl.style.height).toBe('776px');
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
		handle.cancel();
		await Promise.resolve();

		expect(cancelled.length).toBeGreaterThan(0);
		expect(cardEl.style.position).toBe('');
		expect(innerEl.style.width).toBe('');
		expect(onCollapseDone).not.toHaveBeenCalled();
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

		// A tooltip calling preventDefault() on Escape does not trap Escape from closing the overlay.
		controller.open('settings', { returnFocusEl: trigger });
		await flushUi();
		const fakeTooltip = document.createElement('div');
		fakeTooltip.setAttribute('data-tooltip-content', '');
		fakeTooltip.setAttribute('data-state', 'instant-open');
		document.body.append(fakeTooltip);
		const escapeEvent = new KeyboardEvent('keydown', {
			key: 'Escape',
			bubbles: true,
			cancelable: true
		});
		escapeEvent.preventDefault();
		window.dispatchEvent(escapeEvent);
		await flushUi();
		expect(document.querySelector('[data-content-overlay]')).toBeNull();
		fakeTooltip.remove();
	});
});
