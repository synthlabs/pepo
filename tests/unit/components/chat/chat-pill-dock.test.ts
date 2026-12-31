import { afterEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { reducedMotion } from '#lib/motion.svelte.ts';
import ChatPillDockFixture, {
	type FixturePillSpec
} from '../../../support/unit/fixtures/chat-pill-dock.svelte';

let mounted: ReturnType<typeof mount> | undefined;
let originalResizeObserver: typeof ResizeObserver | undefined;
let originalRequestAnimationFrame: typeof requestAnimationFrame | undefined;
let originalCancelAnimationFrame: typeof cancelAnimationFrame | undefined;
let originalAnimate: typeof Element.prototype.animate | undefined;

afterEach(() => {
	if (mounted) {
		unmount(mounted);
		mounted = undefined;
	}
	if (originalResizeObserver !== undefined) {
		globalThis.ResizeObserver = originalResizeObserver;
		originalResizeObserver = undefined;
	}
	if (originalRequestAnimationFrame !== undefined) {
		globalThis.requestAnimationFrame = originalRequestAnimationFrame;
		originalRequestAnimationFrame = undefined;
	}
	if (originalCancelAnimationFrame !== undefined) {
		globalThis.cancelAnimationFrame = originalCancelAnimationFrame;
		originalCancelAnimationFrame = undefined;
	}
	if (originalAnimate !== undefined) {
		Element.prototype.animate = originalAnimate;
		originalAnimate = undefined;
	}
	reducedMotion.setOverride(null);
	document.body.innerHTML = '';
});

function installMockResizeObserver() {
	originalResizeObserver = globalThis.ResizeObserver;
	originalRequestAnimationFrame = globalThis.requestAnimationFrame;
	originalCancelAnimationFrame = globalThis.cancelAnimationFrame;
	const callbacks = new Map<Element, ResizeObserverCallback>();
	const frames = new Map<number, FrameRequestCallback>();
	let nextFrame = 0;

	globalThis.requestAnimationFrame = (callback: FrameRequestCallback) => {
		const id = ++nextFrame;
		frames.set(id, callback);
		return id;
	};
	globalThis.cancelAnimationFrame = (id: number) => {
		frames.delete(id);
	};

	class MockResizeObserver implements ResizeObserver {
		private readonly callback: ResizeObserverCallback;
		constructor(callback: ResizeObserverCallback) {
			this.callback = callback;
		}
		observe(target: Element) {
			callbacks.set(target, this.callback);
		}
		unobserve(target: Element) {
			callbacks.delete(target);
		}
		disconnect() {
			for (const [el, cb] of callbacks) {
				if (cb === this.callback) callbacks.delete(el);
			}
		}
	}

	globalThis.ResizeObserver = MockResizeObserver;
	return {
		trigger(target: Element) {
			const cb = callbacks.get(target);
			cb?.([], {} as ResizeObserver);
			const pending = [...frames];
			frames.clear();
			for (const [, callback] of pending) callback(performance.now());
		}
	};
}

describe('ChatPillDock & ChatDockPill', () => {
	it('supports top and bottom edge layout polarity, priority ordering, and tooltip side inheritance', () => {
		const target = document.createElement('div');
		document.body.appendChild(target);
		const specs: FixturePillSpec[] = [
			{ id: 'poll', kind: 'poll', priority: 50, label: 'Live poll', compactable: true },
			{ id: 'raid', kind: 'raid', priority: 100, label: 'Incoming raid', compactable: true }
		];

		const instance = mount(ChatPillDockFixture, {
			target,
			props: { edge: 'top', specs }
		});
		mounted = instance;

		const topDock = target.querySelector<HTMLElement>('[data-chat-dock="top"]')!;
		expect(topDock).not.toBeNull();
		expect(topDock.hasAttribute('data-chat-top-dock')).toBe(true);
		expect(topDock.hasAttribute('data-chat-bottom-dock')).toBe(false);
		expect(topDock.classList.contains('top-2')).toBe(true);
		expect(topDock.classList.contains('flex-wrap')).toBe(true);

		const orderedIds = [...topDock.querySelectorAll<HTMLElement>('[data-chat-dock-item]')].map(
			(el) => el.dataset.chatDockItemId
		);
		expect(orderedIds).toEqual(['raid', 'poll']);
		expect(
			topDock.querySelector<HTMLElement>('[data-fixture-pill="raid"]')?.dataset.fixtureTooltipSide
		).toBe('bottom');

		flushSync(() => instance.setEdge('bottom'));
		const bottomDock = target.querySelector<HTMLElement>('[data-chat-dock="bottom"]')!;
		expect(bottomDock.hasAttribute('data-chat-bottom-dock')).toBe(true);
		expect(bottomDock.classList.contains('bottom-2')).toBe(true);
		expect(bottomDock.classList.contains('flex-wrap-reverse')).toBe(true);
		expect(
			bottomDock.querySelector<HTMLElement>('[data-fixture-pill="raid"]')?.dataset
				.fixtureTooltipSide
		).toBe('top');
	});

	it('coordinates accordion expansion on standard widths, progressive multi-expand on wide docks, sibling compacting, and Escape/outside-click dismissal', () => {
		const ro = installMockResizeObserver();
		const target = document.createElement('div');
		document.body.appendChild(target);

		const specs: FixturePillSpec[] = [
			{
				id: 'poll',
				kind: 'poll',
				priority: 100,
				label: 'Poll',
				compactLabel: 'P',
				compactable: true,
				expandable: true
			},
			{
				id: 'hype',
				kind: 'hype',
				priority: 80,
				label: 'Hype Train',
				compactLabel: 'HT',
				compactable: true,
				expandable: true
			},
			{
				id: 'pin',
				kind: 'pin',
				priority: 60,
				label: 'Pinned',
				compactLabel: 'Pin',
				compactable: true
			}
		];

		const instance = mount(ChatPillDockFixture, {
			target,
			props: { edge: 'top', specs }
		});
		mounted = instance;

		const dock = target.querySelector<HTMLElement>('[data-chat-dock="top"]')!;
		let width = 600;
		Object.defineProperty(dock, 'clientWidth', { configurable: true, get: () => width });
		flushSync(() => ro.trigger(dock));

		const itemState = (id: string) =>
			dock.querySelector<HTMLElement>(`[data-chat-dock-item-id="${id}"]`)?.dataset
				.chatDockItemState;

		expect([itemState('poll'), itemState('hype'), itemState('pin')]).toEqual([
			'normal',
			'normal',
			'normal'
		]);

		// Expanding poll on 600px (maxExpanded=1) compacts siblings and switches shape to card.
		flushSync(() => {
			dock.querySelector<HTMLButtonElement>('[data-fixture-pill="poll"]')?.click();
		});
		expect([itemState('poll'), itemState('hype'), itemState('pin')]).toEqual([
			'expanded',
			'compact',
			'compact'
		]);
		expect(
			dock.querySelector<HTMLElement>('[data-fixture-pill="poll"]')?.dataset.chatDockPillShape
		).toBe('card');
		expect(dock.dataset.chatDockExpandedCount).toBe('1');

		// Clicking hype on 600px accordion-replaces poll.
		flushSync(() => {
			dock.querySelector<HTMLButtonElement>('[data-fixture-pill="hype"]')?.click();
		});
		expect([itemState('poll'), itemState('hype'), itemState('pin')]).toEqual([
			'compact',
			'expanded',
			'compact'
		]);

		// Widening to 900px allows 2 expanded pills simultaneously while pin stays compact.
		width = 900;
		flushSync(() => ro.trigger(dock));
		flushSync(() => {
			dock.querySelector<HTMLButtonElement>('[data-fixture-pill="poll"]')?.click();
		});
		expect([itemState('poll'), itemState('hype'), itemState('pin')]).toEqual([
			'expanded',
			'expanded',
			'compact'
		]);
		expect(dock.dataset.chatDockExpandedCount).toBe('2');

		// Clicking inside [data-chat-dock-portal] does not collapse expanded pills.
		flushSync(() => {
			target
				.querySelector<HTMLButtonElement>('[data-fixture-portal-target]')
				?.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
		});
		expect(dock.dataset.chatDockExpandedCount).toBe('2');

		// Shrinking back to 600px automatically collapses oldest expanded ('hype') and keeps 'poll'.
		width = 600;
		flushSync(() => ro.trigger(dock));
		expect([itemState('poll'), itemState('hype'), itemState('pin')]).toEqual([
			'expanded',
			'compact',
			'compact'
		]);

		// Already-prevented Escape (e.g. handled by a higher picker) leaves expanded pill open.
		const preventedEscape = new KeyboardEvent('keydown', {
			key: 'Escape',
			bubbles: true,
			cancelable: true
		});
		preventedEscape.preventDefault();
		flushSync(() => {
			window.dispatchEvent(preventedEscape);
		});
		expect(itemState('poll')).toBe('expanded');

		// Unhandled Escape collapses expanded pill and restores siblings.
		flushSync(() => {
			window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
		});
		expect([itemState('poll'), itemState('hype'), itemState('pin')]).toEqual([
			'normal',
			'normal',
			'normal'
		]);
		expect(dock.dataset.chatDockExpandedCount).toBeUndefined();

		// Expanding again and clicking outside collapses it.
		flushSync(() => {
			dock.querySelector<HTMLButtonElement>('[data-fixture-pill="poll"]')?.click();
		});
		expect(itemState('poll')).toBe('expanded');
		flushSync(() => {
			target
				.querySelector<HTMLButtonElement>('[data-fixture-outside]')
				?.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
		});
		expect(itemState('poll')).toBe('normal');
	});

	it('sheds sheddable pills under hidden override while keeping non-sheddable pills and preserves input focus on dismiss', () => {
		const target = document.createElement('div');
		document.body.appendChild(target);
		const dismissed: string[] = [];

		const specs: FixturePillSpec[] = [
			{
				id: 'error',
				kind: 'notice',
				priority: 100,
				label: 'Critical error',
				tone: 'error',
				dismissible: true,
				sheddable: false
			},
			{
				id: 'flair',
				kind: 'event',
				priority: 50,
				label: 'Hype Train',
				compactable: true,
				sheddable: true
			}
		];

		const instance = mount(ChatPillDockFixture, {
			target,
			props: { edge: 'top', specs, onDismiss: (id) => dismissed.push(id) }
		});
		mounted = instance;

		expect(target.querySelectorAll('[data-chat-dock-item]')).toHaveLength(2);

		flushSync(() => instance.setDensityOverride('hidden'));
		const remaining = [...target.querySelectorAll<HTMLElement>('[data-chat-dock-item]')].map(
			(el) => el.dataset.chatDockItemId
		);
		expect(remaining).toEqual(['error']);

		const input = target.querySelector<HTMLInputElement>('[data-fixture-input]')!;
		input.focus();
		expect(document.activeElement).toBe(input);

		const dismissBtn = target.querySelector<HTMLButtonElement>(
			'button[aria-label="Dismiss Critical error"]'
		)!;
		const mousedown = new MouseEvent('mousedown', { bubbles: true, cancelable: true });
		dismissBtn.dispatchEvent(mousedown);
		expect(mousedown.defaultPrevented).toBe(true);
		dismissBtn.click();
		expect(dismissed).toEqual(['error']);
		expect(document.activeElement).toBe(input);
	});

	it('skips WAAPI morph animations when reducedMotion is active and animates when motion is enabled', () => {
		const animateSpy = vi.fn(() => ({
			cancel() {},
			finish() {},
			onfinish: null,
			oncancel: null
		}));
		originalAnimate = Element.prototype.animate;
		Element.prototype.animate = animateSpy as unknown as typeof Element.prototype.animate;

		const target = document.createElement('div');
		document.body.appendChild(target);
		const specs: FixturePillSpec[] = [
			{
				id: 'poll',
				kind: 'poll',
				priority: 100,
				label: 'Live poll',
				compactLabel: 'Poll',
				compactable: true,
				expandable: true
			}
		];

		reducedMotion.setOverride(true);
		const instance = mount(ChatPillDockFixture, {
			target,
			props: { edge: 'top', specs }
		});
		mounted = instance;

		const itemEl = target.querySelector<HTMLElement>('[data-chat-dock-item-id="poll"]')!;
		const normalBox = { left: 100, top: 8, width: 140, height: 28, right: 240, bottom: 36 };
		const expandedBox = { left: 100, top: 8, width: 280, height: 84, right: 380, bottom: 92 };
		itemEl.getBoundingClientRect = () =>
			(itemEl.dataset.chatDockItemState === 'expanded' ? expandedBox : normalBox) as DOMRect;

		// With reduced motion enabled, expanding does not invoke WAAPI morph.
		flushSync(() => {
			target.querySelector<HTMLButtonElement>('[data-fixture-pill="poll"]')?.click();
		});
		expect(animateSpy).not.toHaveBeenCalled();

		// With reduced motion off, collapsing back to a smaller box triggers WAAPI morph.
		reducedMotion.setOverride(false);
		flushSync(() => {
			target.querySelector<HTMLButtonElement>('[data-fixture-collapse="poll"]')?.click();
		});
		expect(animateSpy).toHaveBeenCalledTimes(1);
	});
});
