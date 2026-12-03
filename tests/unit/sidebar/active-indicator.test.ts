import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ActiveChannelIndicator, measureRelativeRect } from '$lib/sidebar/active-indicator.svelte';

function makeBox(top: number, height: number, clientTop = 0): HTMLElement {
	const el = document.createElement('div');
	Object.defineProperty(el, 'clientTop', { configurable: true, value: clientTop });
	el.getBoundingClientRect = () =>
		({
			x: 0,
			y: top,
			top,
			left: 0,
			right: 200,
			bottom: top + height,
			width: 200,
			height,
			toJSON: () => ({})
		}) as DOMRect;
	return el;
}

describe('ActiveChannelIndicator', () => {
	let frames: Map<number, FrameRequestCallback>;
	let nextFrameId: number;

	function flushFrame() {
		const queued = Array.from(frames.entries());
		frames.clear();
		for (const [, cb] of queued) {
			cb(16);
		}
	}

	beforeEach(() => {
		frames = new Map();
		nextFrameId = 1;
		vi.stubGlobal('requestAnimationFrame', (cb: FrameRequestCallback) => {
			const id = nextFrameId++;
			frames.set(id, cb);
			return id;
		});
		vi.stubGlobal('cancelAnimationFrame', (id: number) => {
			frames.delete(id);
		});
	});

	afterEach(() => {
		vi.unstubAllGlobals();
	});

	it('measures item rect relative to container including clientTop and rejects hidden items', () => {
		const container = makeBox(100, 400, 2);
		const item = makeBox(140, 40);
		expect(measureRelativeRect(container, item)).toEqual({ top: 38, height: 40 });
		expect(measureRelativeRect(container, makeBox(140, 0))).toBeNull();
		expect(measureRelativeRect(null, item)).toBeNull();
		expect(measureRelativeRect(container, null)).toBeNull();
	});

	it('snaps on initial mount without entrance animation, then enables presence animation on next frame', () => {
		const indicator = new ActiveChannelIndicator();
		const container = makeBox(50, 400);
		const maya = makeBox(86, 40);

		indicator.sync(container, 'maya', maya);
		expect(indicator.visible).toBe(true);
		expect(indicator.sliding).toBe(false);
		expect(indicator.animatePresence).toBe(false);
		expect(indicator.top).toBe(36);
		expect(indicator.height).toBe(40);

		flushFrame();
		expect(indicator.animatePresence).toBe(true);
		indicator.dispose();
	});

	it('slides on channel switches and stays sliding across rapid retargets', () => {
		const indicator = new ActiveChannelIndicator();
		const container = makeBox(50, 400);
		const maya = makeBox(86, 40);
		const zeta = makeBox(134, 40);
		const lirik = makeBox(182, 40);

		indicator.sync(container, 'maya', maya);
		flushFrame();

		indicator.sync(container, 'zeta', zeta);
		expect(indicator.visible).toBe(true);
		expect(indicator.sliding).toBe(true);
		expect(indicator.top).toBe(84);

		indicator.sync(container, 'lirik', lirik);
		expect(indicator.visible).toBe(true);
		expect(indicator.sliding).toBe(true);
		expect(indicator.top).toBe(132);
		indicator.dispose();
	});

	it('holds position while fading out and snaps in place when reappearing on another channel', () => {
		const indicator = new ActiveChannelIndicator();
		const container = makeBox(50, 400);
		const maya = makeBox(86, 40);
		const zeta = makeBox(182, 40);

		indicator.sync(container, 'maya', maya);
		flushFrame();

		indicator.sync(container, null, null);
		expect(indicator.visible).toBe(false);
		expect(indicator.sliding).toBe(false);
		expect(indicator.animatePresence).toBe(true);
		expect(indicator.top).toBe(36);
		expect(indicator.height).toBe(40);

		indicator.sync(container, 'zeta', zeta);
		expect(indicator.visible).toBe(true);
		expect(indicator.sliding).toBe(false);
		expect(indicator.animatePresence).toBe(true);
		expect(indicator.top).toBe(132);
		indicator.dispose();
	});

	it('snaps without sliding when the same channel moves due to reorder or search', () => {
		const indicator = new ActiveChannelIndicator();
		const container = makeBox(50, 400);
		const maya = makeBox(86, 40);
		const zeta = makeBox(182, 40);

		indicator.sync(container, 'maya', maya);
		flushFrame();
		indicator.sync(container, 'zeta', zeta);
		expect(indicator.sliding).toBe(true);

		const zetaMoved = makeBox(86, 40);
		indicator.sync(container, 'zeta', zetaMoved);
		expect(indicator.sliding).toBe(false);
		expect(indicator.top).toBe(36);
		indicator.dispose();
	});

	it('preserves an in-flight slide when snap sees an unchanged rect and snaps when geometry moves', () => {
		const indicator = new ActiveChannelIndicator();
		const container = makeBox(50, 400);
		const maya = makeBox(134, 40);
		const extra = makeBox(54, 40);

		indicator.sync(container, 'maya', maya);
		flushFrame();

		indicator.sync(container, 'summit1g', extra);
		expect(indicator.sliding).toBe(true);
		expect(indicator.top).toBe(4);

		// ResizeObserver firing right after extra_channel mounts should not cancel the slide.
		indicator.snap(container, 'summit1g', extra);
		expect(indicator.sliding).toBe(true);
		expect(indicator.top).toBe(4);

		// Collapse transition shifting the row should snap cleanly without sliding.
		const extraCollapsed = makeBox(50, 40);
		indicator.snap(container, 'summit1g', extraCollapsed);
		expect(indicator.sliding).toBe(false);
		expect(indicator.top).toBe(0);
		indicator.dispose();
	});

	it('resets presence animation when remounted into a new container and cancels pending frames on dispose', () => {
		const indicator = new ActiveChannelIndicator();
		const desktop = makeBox(50, 400);
		const mobile = makeBox(20, 400);

		indicator.sync(desktop, 'maya', makeBox(86, 40));
		flushFrame();
		expect(indicator.animatePresence).toBe(true);

		indicator.sync(mobile, 'maya', makeBox(56, 40));
		expect(indicator.animatePresence).toBe(false);
		expect(indicator.sliding).toBe(false);
		expect(indicator.top).toBe(36);
		expect(frames.size).toBe(1);

		indicator.dispose();
		expect(frames.size).toBe(0);
		expect(indicator.visible).toBe(false);
		expect(indicator.animatePresence).toBe(false);
	});
});
