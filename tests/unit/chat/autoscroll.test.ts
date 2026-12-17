import { describe, expect, it, vi } from 'vitest';
import {
	beginManualScrollInteraction,
	captureScrollSnapshot,
	getBatchScrollSnapshot,
	getPinnedBatchScrollSnapshot,
	isAtBottom,
	isManualScrollInteractionActive,
	isUserScrollMovement,
	isUserScrollPauseIntent,
	releaseManualScrollInteraction,
	refreshScrollStateAfterScroll,
	restoreScrollAfterRender,
	scrollToBottom,
	shouldOwnManualScroll
} from '#lib/chat/autoscroll.ts';

const MESSAGE_SELECTOR = '[data-chat-message-index]';

interface LayoutBox {
	top: number;
	height: number;
}

interface TestContainer {
	container: HTMLElement;
	layouts: Map<HTMLElement, LayoutBox>;
	getScrollTop: () => number;
	setScrollHeight: (height: number) => void;
}

function createContainer({
	scrollTop,
	scrollHeight,
	clientHeight
}: {
	scrollTop: number;
	scrollHeight: number;
	clientHeight: number;
}): TestContainer {
	const container = document.createElement('div');
	const layouts = new Map<HTMLElement, LayoutBox>();
	let currentScrollTop = scrollTop;
	let currentScrollHeight = scrollHeight;

	Object.defineProperty(container, 'scrollTop', {
		configurable: true,
		get: () => currentScrollTop,
		set: (value: number) => {
			currentScrollTop = Math.max(0, Math.min(value, currentScrollHeight - clientHeight));
		}
	});
	Object.defineProperty(container, 'scrollHeight', {
		configurable: true,
		get: () => currentScrollHeight
	});
	Object.defineProperty(container, 'clientHeight', {
		configurable: true,
		get: () => clientHeight
	});

	container.getBoundingClientRect = () => rect(0, clientHeight);

	return {
		container,
		layouts,
		getScrollTop: () => currentScrollTop,
		setScrollHeight: (height: number) => {
			currentScrollHeight = height;
		}
	};
}

function appendMessage(target: TestContainer, key: string, top: number, height = 50): HTMLElement {
	const message = document.createElement('div');
	message.dataset.chatMessageIndex = key;
	target.layouts.set(message, { top, height });
	message.getBoundingClientRect = () => {
		const layout = target.layouts.get(message);
		if (!layout) return rect(0, 0);

		return rect(layout.top - target.getScrollTop(), layout.height);
	};
	target.container.appendChild(message);
	return message;
}

function rect(top: number, height: number): DOMRect {
	return {
		x: 0,
		y: top,
		top,
		bottom: top + height,
		left: 0,
		right: 100,
		width: 100,
		height,
		toJSON: () => ({})
	} as DOMRect;
}

describe('autoscroll helpers', () => {
	it('pins to the browser range when integer height metrics hide a fractional bottom', () => {
		const container = document.createElement('div');
		let currentScrollTop = 0;
		Object.defineProperties(container, {
			scrollHeight: { value: 1000 },
			clientHeight: { value: 400 },
			scrollTop: {
				get: () => currentScrollTop,
				set: (value: number) => {
					currentScrollTop = Math.max(0, Math.min(value, 600.4));
				}
			}
		});
		scrollToBottom(container);
		expect(container.scrollTop).toBe(600.4);
	});

	it('gives upward wheel, touch, and scrollbar input immediate viewport ownership', () => {
		expect(shouldOwnManualScroll(true, 'wheel', 'up')).toBe(true);
		expect(shouldOwnManualScroll(true, 'touch', 'up')).toBe(true);
		expect(shouldOwnManualScroll(true, 'scrollbar', 'unknown')).toBe(true);
		expect(shouldOwnManualScroll(true, 'wheel', 'down')).toBe(false);
		expect(shouldOwnManualScroll(false, 'wheel', 'down')).toBe(true);
	});

	it('keeps repeated manual input active until the latest quiet deadline', () => {
		let interaction = beginManualScrollInteraction(null, 'wheel', 'up', 100, 250);
		expect(isManualScrollInteractionActive(interaction, 349)).toBe(true);

		interaction = beginManualScrollInteraction(interaction, 'wheel', 'up', 300, 250);
		expect(isManualScrollInteractionActive(interaction, 500)).toBe(true);
		expect(isManualScrollInteractionActive(interaction, 551)).toBe(false);
	});

	it('keeps scrollbar ownership until release, then uses the quiet deadline', () => {
		let interaction: ReturnType<typeof releaseManualScrollInteraction> =
			beginManualScrollInteraction(null, 'scrollbar', 'unknown', 100, 250);
		expect(isManualScrollInteractionActive(interaction, 1000)).toBe(true);

		interaction = releaseManualScrollInteraction(interaction, 1000, 250);
		expect(isManualScrollInteractionActive(interaction, 1249)).toBe(true);
		expect(isManualScrollInteractionActive(interaction, 1251)).toBe(false);
	});

	it('keeps a bottom-pinned viewport pinned after content grows', () => {
		const target = createContainer({ scrollTop: 600, scrollHeight: 1000, clientHeight: 400 });
		const snapshot = captureScrollSnapshot(target.container, MESSAGE_SELECTOR);

		target.setScrollHeight(1200);
		const result = restoreScrollAfterRender(target.container, snapshot, MESSAGE_SELECTOR);

		expect(result.pinned).toBe(true);
		expect(target.getScrollTop()).toBe(800);
	});

	it('does not scroll to bottom when the user is paused above the tail', () => {
		const target = createContainer({ scrollTop: 300, scrollHeight: 1000, clientHeight: 400 });
		appendMessage(target, '4', 300);
		const snapshot = captureScrollSnapshot(target.container, MESSAGE_SELECTOR);

		target.setScrollHeight(1200);
		const result = restoreScrollAfterRender(target.container, snapshot, MESSAGE_SELECTOR);

		expect(result.pinned).toBe(false);
		expect(result.anchored).toBe(true);
		expect(target.getScrollTop()).toBe(300);
	});

	it('uses a small threshold when deciding whether the viewport is at bottom', () => {
		const target = createContainer({ scrollTop: 570, scrollHeight: 1000, clientHeight: 400 });

		expect(isAtBottom(target.container, 32)).toBe(true);

		target.container.scrollTop = 567;
		expect(isAtBottom(target.container, 32)).toBe(false);
	});

	it('keeps the same visible row stable when older messages are trimmed', () => {
		const target = createContainer({ scrollTop: 500, scrollHeight: 1000, clientHeight: 300 });
		const anchor = appendMessage(target, '5', 500);
		const snapshot = captureScrollSnapshot(target.container, MESSAGE_SELECTOR);

		target.layouts.set(anchor, { top: 400, height: 50 });
		const result = restoreScrollAfterRender(target.container, snapshot, MESSAGE_SELECTOR);

		expect(result.pinned).toBe(false);
		expect(result.anchored).toBe(true);
		expect(target.getScrollTop()).toBe(400);
	});

	it('keeps the first snapshot for a burst of messages before the queued restore runs', () => {
		const target = createContainer({ scrollTop: 600, scrollHeight: 1000, clientHeight: 400 });
		const firstSnapshot = getBatchScrollSnapshot(null, target.container, MESSAGE_SELECTOR);

		target.setScrollHeight(1050);
		const burstSnapshot = getBatchScrollSnapshot(firstSnapshot, target.container, MESSAGE_SELECTOR);

		expect(burstSnapshot).toBe(firstSnapshot);

		target.setScrollHeight(1200);
		const result = restoreScrollAfterRender(target.container, burstSnapshot, MESSAGE_SELECTOR);

		expect(result.pinned).toBe(true);
		expect(target.getScrollTop()).toBe(800);
	});

	it('keeps pinned intent when transition growth temporarily moves the DOM above bottom', () => {
		const target = createContainer({ scrollTop: 600, scrollHeight: 1100, clientHeight: 400 });

		const snapshot = getPinnedBatchScrollSnapshot(null, target.container, MESSAGE_SELECTOR, true);

		expect(snapshot.wasAtBottom).toBe(true);

		target.setScrollHeight(1300);
		const result = restoreScrollAfterRender(target.container, snapshot, MESSAGE_SELECTOR);

		expect(result.pinned).toBe(true);
		expect(target.getScrollTop()).toBe(900);
	});

	it('keeps a paused snapshot paused when transition growth changes layout', () => {
		const target = createContainer({ scrollTop: 300, scrollHeight: 1100, clientHeight: 400 });
		appendMessage(target, '4', 300);

		const snapshot = getPinnedBatchScrollSnapshot(null, target.container, MESSAGE_SELECTOR, false);

		expect(snapshot.wasAtBottom).toBe(false);

		target.setScrollHeight(1300);
		const result = restoreScrollAfterRender(target.container, snapshot, MESSAGE_SELECTOR);

		expect(result.pinned).toBe(false);
		expect(target.getScrollTop()).toBe(300);
	});

	it('keeps a paused snapshot paused inside the normal bottom threshold', () => {
		const target = createContainer({ scrollTop: 590, scrollHeight: 1000, clientHeight: 400 });

		const snapshot = getPinnedBatchScrollSnapshot(
			null,
			target.container,
			MESSAGE_SELECTOR,
			false,
			32
		);

		expect(snapshot.wasAtBottom).toBe(false);
	});

	it('does not let an interim scroll event pause a bottom-pinned burst before restore', () => {
		const target = createContainer({ scrollTop: 600, scrollHeight: 1000, clientHeight: 400 });
		const snapshot = captureScrollSnapshot(target.container, MESSAGE_SELECTOR);

		target.setScrollHeight(1200);
		const scrollState = refreshScrollStateAfterScroll(
			target.container,
			snapshot,
			true,
			0,
			MESSAGE_SELECTOR
		);

		expect(scrollState.pinned).toBe(true);
		expect(scrollState.pendingSnapshot).toBe(snapshot);
		expect(scrollState.unreadMessageCount).toBe(0);
		expect(scrollState.deferred).toBe(true);

		const result = restoreScrollAfterRender(
			target.container,
			scrollState.pendingSnapshot!,
			MESSAGE_SELECTOR
		);
		expect(result.pinned).toBe(true);
		expect(target.getScrollTop()).toBe(800);
	});

	it('does not treat large message growth as user pause intent after recent wheel activity', () => {
		const target = createContainer({ scrollTop: 600, scrollHeight: 1000, clientHeight: 400 });
		const intent = { scrollTop: target.getScrollTop(), direction: 'up' as const };

		target.setScrollHeight(1800);
		const userInitiated = isUserScrollPauseIntent(target.getScrollTop(), intent);
		const scrollState = refreshScrollStateAfterScroll(
			target.container,
			null,
			false,
			0,
			MESSAGE_SELECTOR,
			32,
			{ userInitiated, preservePinnedIntent: true }
		);

		expect(userInitiated).toBe(false);
		expect(scrollState.pinned).toBe(true);
		expect(scrollState.unreadMessageCount).toBe(0);
		expect(scrollState.deferred).toBe(true);
	});

	it('keeps bottom pinned when buffer trim causes an interim scroll position before restore', () => {
		const target = createContainer({ scrollTop: 700, scrollHeight: 1000, clientHeight: 300 });
		const snapshot = captureScrollSnapshot(target.container, MESSAGE_SELECTOR);

		target.setScrollHeight(1100);
		target.container.scrollTop = 650;
		const scrollState = refreshScrollStateAfterScroll(
			target.container,
			snapshot,
			true,
			0,
			MESSAGE_SELECTOR
		);

		expect(scrollState.pinned).toBe(true);
		expect(scrollState.pendingSnapshot).toBe(snapshot);
		expect(scrollState.deferred).toBe(true);

		const result = restoreScrollAfterRender(
			target.container,
			scrollState.pendingSnapshot!,
			MESSAGE_SELECTOR
		);
		expect(result.pinned).toBe(true);
		expect(target.getScrollTop()).toBe(800);
	});

	it('keeps the original paused anchor for an interim scroll event before restore', () => {
		const target = createContainer({ scrollTop: 300, scrollHeight: 1000, clientHeight: 400 });
		const anchor = appendMessage(target, '4', 300);
		const snapshot = captureScrollSnapshot(target.container, MESSAGE_SELECTOR);

		target.layouts.set(anchor, { top: 330, height: 50 });
		const scrollState = refreshScrollStateAfterScroll(
			target.container,
			snapshot,
			true,
			2,
			MESSAGE_SELECTOR
		);

		expect(scrollState.pinned).toBe(false);
		expect(scrollState.pendingSnapshot).toBe(snapshot);
		expect(scrollState.unreadMessageCount).toBe(2);
		expect(scrollState.deferred).toBe(true);

		const result = restoreScrollAfterRender(
			target.container,
			scrollState.pendingSnapshot!,
			MESSAGE_SELECTOR
		);
		expect(result.pinned).toBe(false);
		expect(target.getScrollTop()).toBe(330);
	});

	it('lets user-initiated scrolling replace a queued paused restore', () => {
		const target = createContainer({ scrollTop: 300, scrollHeight: 1000, clientHeight: 400 });
		const anchor = appendMessage(target, '4', 300);
		const snapshot = captureScrollSnapshot(target.container, MESSAGE_SELECTOR);

		target.layouts.set(anchor, { top: 330, height: 50 });
		target.container.scrollTop = 350;
		const scrollState = refreshScrollStateAfterScroll(
			target.container,
			snapshot,
			true,
			2,
			MESSAGE_SELECTOR,
			32,
			{ userInitiated: true }
		);

		expect(scrollState.pinned).toBe(false);
		expect(scrollState.pendingSnapshot).not.toBe(snapshot);
		expect(scrollState.pendingSnapshot?.wasAtBottom).toBe(false);
		expect(scrollState.pendingSnapshot?.anchor).toEqual({ key: '4', topOffset: -20 });
		expect(scrollState.unreadMessageCount).toBe(2);
		expect(scrollState.deferred).toBe(false);
	});

	it('can reapply a paused anchor after a later layout reflow', () => {
		const target = createContainer({ scrollTop: 300, scrollHeight: 1000, clientHeight: 400 });
		const anchor = appendMessage(target, '4', 300);
		const snapshot = captureScrollSnapshot(target.container, MESSAGE_SELECTOR);

		target.layouts.set(anchor, { top: 330, height: 50 });
		restoreScrollAfterRender(target.container, snapshot, MESSAGE_SELECTOR);
		expect(target.getScrollTop()).toBe(330);

		const reflowSnapshot = captureScrollSnapshot(target.container, MESSAGE_SELECTOR);
		target.layouts.set(anchor, { top: 360, height: 50 });
		const result = restoreScrollAfterRender(target.container, reflowSnapshot, MESSAGE_SELECTOR);

		expect(result.pinned).toBe(false);
		expect(result.anchored).toBe(true);
		expect(target.getScrollTop()).toBe(360);
	});

	it('requires explicit user scroll intent to pause autoscroll during layout reflow', () => {
		const target = createContainer({ scrollTop: 600, scrollHeight: 1000, clientHeight: 400 });

		target.setScrollHeight(1100);
		const scrollState = refreshScrollStateAfterScroll(
			target.container,
			null,
			false,
			0,
			MESSAGE_SELECTOR,
			32,
			{ preservePinnedIntent: true }
		);

		expect(scrollState.pinned).toBe(true);
		expect(scrollState.pendingSnapshot).toBeNull();
		expect(scrollState.unreadMessageCount).toBe(0);
		expect(scrollState.deferred).toBe(true);
	});

	it('lets explicit user scroll intent pause autoscroll from a previously pinned state', () => {
		const target = createContainer({ scrollTop: 599, scrollHeight: 1000, clientHeight: 400 });
		const intent = { scrollTop: 600, direction: 'up' as const };

		const scrollState = refreshScrollStateAfterScroll(
			target.container,
			null,
			false,
			0,
			MESSAGE_SELECTOR,
			32,
			{
				userInitiated: isUserScrollPauseIntent(target.getScrollTop(), intent),
				preservePinnedIntent: true
			}
		);

		expect(scrollState.pinned).toBe(false);
		expect(scrollState.pendingSnapshot).toBeNull();
		expect(scrollState.unreadMessageCount).toBe(0);
		expect(scrollState.deferred).toBe(false);
	});

	it('ignores downward wheel intent while preserving pinned autoscroll', () => {
		const target = createContainer({ scrollTop: 600, scrollHeight: 1000, clientHeight: 400 });
		const intent = { scrollTop: target.getScrollTop(), direction: 'down' as const };

		target.setScrollHeight(1800);
		target.container.scrollTop = 650;
		const userInitiated = isUserScrollPauseIntent(target.getScrollTop(), intent);
		const scrollState = refreshScrollStateAfterScroll(
			target.container,
			null,
			false,
			0,
			MESSAGE_SELECTOR,
			32,
			{ userInitiated, preservePinnedIntent: true }
		);

		expect(userInitiated).toBe(false);
		expect(scrollState.pinned).toBe(true);
		expect(scrollState.deferred).toBe(true);
	});

	it('keeps explicit user scroll intent pinned at exact bottom', () => {
		const target = createContainer({ scrollTop: 600, scrollHeight: 1000, clientHeight: 400 });

		const scrollState = refreshScrollStateAfterScroll(
			target.container,
			null,
			false,
			0,
			MESSAGE_SELECTOR,
			32,
			{ userInitiated: true, preservePinnedIntent: true }
		);

		expect(scrollState.pinned).toBe(true);
		expect(scrollState.pendingSnapshot).toBeNull();
		expect(scrollState.unreadMessageCount).toBe(0);
		expect(scrollState.deferred).toBe(false);
	});

	it('detects paused user scroll movement back to bottom', () => {
		const target = createContainer({ scrollTop: 300, scrollHeight: 1000, clientHeight: 400 });
		const intent = { scrollTop: target.getScrollTop(), direction: 'down' as const };

		target.container.scrollTop = 600;
		const userInitiated = isUserScrollMovement(target.getScrollTop(), intent);
		const scrollState = refreshScrollStateAfterScroll(
			target.container,
			null,
			false,
			2,
			MESSAGE_SELECTOR,
			32,
			{ userInitiated, preservePinnedIntent: false }
		);

		expect(userInitiated).toBe(true);
		expect(scrollState.pinned).toBe(true);
		expect(scrollState.unreadMessageCount).toBe(0);
	});

	it('keeps manual scrolling paused until it reaches the exact bottom', () => {
		const target = createContainer({ scrollTop: 590, scrollHeight: 1000, clientHeight: 400 });

		const scrollState = refreshScrollStateAfterScroll(
			target.container,
			null,
			false,
			2,
			MESSAGE_SELECTOR,
			32,
			{ userInitiated: true, preservePinnedIntent: false }
		);

		expect(scrollState.pinned).toBe(false);
		expect(scrollState.unreadMessageCount).toBe(2);
	});

	it('does not let a non-user scroll event resume an already paused viewport', () => {
		const target = createContainer({ scrollTop: 600, scrollHeight: 1000, clientHeight: 400 });

		const scrollState = refreshScrollStateAfterScroll(
			target.container,
			null,
			false,
			2,
			MESSAGE_SELECTOR,
			32,
			{ preservePinnedIntent: false }
		);

		expect(scrollState.pinned).toBe(false);
		expect(scrollState.unreadMessageCount).toBe(2);
	});

	it('does not promote an already paused viewport during layout reflow', () => {
		const target = createContainer({ scrollTop: 300, scrollHeight: 1000, clientHeight: 400 });

		target.setScrollHeight(1100);
		const scrollState = refreshScrollStateAfterScroll(
			target.container,
			null,
			false,
			2,
			MESSAGE_SELECTOR,
			32,
			{ preservePinnedIntent: false }
		);

		expect(scrollState.pinned).toBe(false);
		expect(scrollState.pendingSnapshot).toBeNull();
		expect(scrollState.unreadMessageCount).toBe(2);
		expect(scrollState.deferred).toBe(false);
	});

	it('finds the first visible anchor via binary search in O(log n) rect reads', () => {
		const target = createContainer({ scrollTop: 37520, scrollHeight: 50000, clientHeight: 400 });
		let rectReads = 0;
		for (let index = 0; index < 1000; index++) {
			const row = appendMessage(target, String(index), index * 50, 50);
			const original = row.getBoundingClientRect;
			row.getBoundingClientRect = () => {
				rectReads += 1;
				return original();
			};
		}

		const snapshot = captureScrollSnapshot(target.container, MESSAGE_SELECTOR);
		expect(snapshot.anchor).toEqual({ key: '750', topOffset: -20 });
		expect(rectReads).toBeLessThan(25);
	});

	it('handles empty, offscreen, and keyless rows when searching for a visible anchor', () => {
		const empty = createContainer({ scrollTop: 0, scrollHeight: 400, clientHeight: 400 });
		expect(captureScrollSnapshot(empty.container, MESSAGE_SELECTOR).anchor).toBeNull();

		const offscreen = createContainer({ scrollTop: 0, scrollHeight: 1000, clientHeight: 200 });
		appendMessage(offscreen, '1', 300, 50);
		expect(captureScrollSnapshot(offscreen.container, MESSAGE_SELECTOR).anchor).toBeNull();

		const withKeyless = createContainer({ scrollTop: 100, scrollHeight: 1000, clientHeight: 200 });
		const keyless = appendMessage(withKeyless, '', 100, 50);
		delete keyless.dataset.chatMessageIndex;
		keyless.setAttribute('data-chat-message-index', '');
		appendMessage(withKeyless, 'visible', 150, 50);
		expect(captureScrollSnapshot(withKeyless.container, MESSAGE_SELECTOR).anchor).toEqual({
			key: 'visible',
			topOffset: 50
		});
	});

	it('restores an anchor directly via querySelector without scanning all rows', () => {
		const target = createContainer({ scrollTop: 300, scrollHeight: 1000, clientHeight: 400 });
		const anchor = appendMessage(target, 'msg"4\\special', 300, 50);
		const snapshot = captureScrollSnapshot(target.container, MESSAGE_SELECTOR);
		const queryAll = vi.spyOn(target.container, 'querySelectorAll');

		target.layouts.set(anchor, { top: 360, height: 50 });
		const result = restoreScrollAfterRender(target.container, snapshot, MESSAGE_SELECTOR);

		expect(result.anchored).toBe(true);
		expect(target.getScrollTop()).toBe(360);
		expect(queryAll).not.toHaveBeenCalled();
	});
});
