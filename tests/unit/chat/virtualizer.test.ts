import { describe, expect, it } from 'vitest';
import {
	ChatVirtualizer,
	DEFAULT_DIVIDER_HEIGHT_PX,
	DEFAULT_ROW_HEIGHT_PX,
	DEFAULT_TRANSLATION_EXTRA_PX,
	type VirtualItem
} from '#lib/chat/virtualizer.ts';

function makeItems(count: number, startIndex = 1): VirtualItem[] {
	return Array.from({ length: count }, (_, i) => ({ index: startIndex + i }));
}

describe('ChatVirtualizer', () => {
	it('returns an empty range for zero items and mounts all items for small lists', () => {
		const v = new ChatVirtualizer();
		v.syncItems([], null);
		expect(v.computeRange({ scrollTop: 0, viewportHeight: 500, pinned: true })).toEqual({
			start: 0,
			end: 0,
			topSpacerPx: 0,
			bottomSpacerPx: 0,
			totalHeightPx: 0,
			changed: false
		});

		v.syncItems(makeItems(12), null);
		const res = v.computeRange({ scrollTop: 0, viewportHeight: 500, pinned: true });
		expect(res.start).toBe(0);
		expect(res.end).toBe(12);
		expect(res.topSpacerPx).toBe(0);
		expect(res.bottomSpacerPx).toBe(0);
		expect(res.totalHeightPx).toBe(12 * DEFAULT_ROW_HEIGHT_PX);
	});

	it('mounts only the bottom viewport plus ~1 viewport overscan when pinned on large lists', () => {
		const v = new ChatVirtualizer();
		v.syncItems(makeItems(500), null);
		const res = v.computeRange({
			scrollTop: 0,
			viewportHeight: 528,
			pinned: true,
			force: true
		});

		expect(res.end).toBe(500);
		// 528px visible + 528px overscan = 1056px -> ~38-39 rows at 28px each
		const mounted = res.end - res.start;
		expect(mounted).toBeGreaterThanOrEqual(35);
		expect(mounted).toBeLessThanOrEqual(45);
		expect(res.topSpacerPx).toBe(res.start * DEFAULT_ROW_HEIGHT_PX);
		expect(res.bottomSpacerPx).toBe(0);
		expect(res.totalHeightPx).toBe(500 * DEFAULT_ROW_HEIGHT_PX);
	});

	it('holds the pinned start index across small appends via hysteresis before advancing in a batch', () => {
		const v = new ChatVirtualizer();
		v.syncItems(makeItems(500), null);
		const initial = v.computeRange({
			scrollTop: 0,
			viewportHeight: 528,
			pinned: true,
			force: true
		});

		// Adding 3 messages should not shift start immediately.
		v.syncItems(makeItems(503), null);
		const afterSmallAppend = v.computeRange({
			scrollTop: 0,
			viewportHeight: 528,
			pinned: true
		});
		expect(afterSmallAppend.start).toBe(initial.start);
		expect(afterSmallAppend.end).toBe(503);

		// Adding enough messages to exceed 1.5x overscan advances start cleanly.
		v.syncItems(makeItems(525), null);
		const afterLargeAppend = v.computeRange({
			scrollTop: 0,
			viewportHeight: 528,
			pinned: true
		});
		expect(afterLargeAppend.start).toBeGreaterThan(initial.start);
		expect(afterLargeAppend.end).toBe(525);
	});

	it('shifts smoothly when paused and preserves hysteresis across small scroll movements', () => {
		const v = new ChatVirtualizer();
		v.syncItems(makeItems(500), null);
		const total = v.totalHeightPx;
		const midScroll = Math.floor(total / 2);

		const first = v.computeRange({
			scrollTop: midScroll,
			viewportHeight: 500,
			pinned: false,
			force: true
		});
		expect(first.start).toBeGreaterThan(0);
		expect(first.end).toBeLessThan(500);
		expect(first.topSpacerPx).toBeGreaterThan(0);
		expect(first.bottomSpacerPx).toBeGreaterThan(0);

		// Small 50px wheel scroll stays well inside overscan margin -> no range shift.
		const afterSmallScroll = v.computeRange({
			scrollTop: midScroll - 50,
			viewportHeight: 500,
			pinned: false
		});
		expect(afterSmallScroll.start).toBe(first.start);
		expect(afterSmallScroll.end).toBe(first.end);
		expect(afterSmallScroll.changed).toBe(false);

		// Large scroll up shifts the mounted slice toward older messages.
		const afterBigScroll = v.computeRange({
			scrollTop: midScroll - 600,
			viewportHeight: 500,
			pinned: false
		});
		expect(afterBigScroll.start).toBeLessThan(first.start);
		expect(afterBigScroll.end).toBeLessThan(first.end);
		expect(afterBigScroll.changed).toBe(true);
	});

	it('updates prefix offsets accurately when recording variable heights and divider height', () => {
		const v = new ChatVirtualizer();
		const items = makeItems(100);
		items[10] = { index: 11, hasTranslation: true };
		v.syncItems(items, 50);

		const expectedBaseline =
			100 * DEFAULT_ROW_HEIGHT_PX + DEFAULT_TRANSLATION_EXTRA_PX + DEFAULT_DIVIDER_HEIGHT_PX;
		expect(v.totalHeightPx).toBe(expectedBaseline);

		// Measuring item index 11 (pos 10) from 52px estimate to 80px actual adds +28px to offsets > 10.
		const delta = v.recordHeight(11, 80);
		expect(delta).toBe(80 - (DEFAULT_ROW_HEIGHT_PX + DEFAULT_TRANSLATION_EXTRA_PX));
		expect(v.offsetOfPosition(10)).toBe(10 * DEFAULT_ROW_HEIGHT_PX);
		expect(v.offsetOfPosition(11)).toBe(10 * DEFAULT_ROW_HEIGHT_PX + 80);
		expect(v.totalHeightPx).toBe(expectedBaseline + delta);

		// Recording divider height shifts offsets strictly after divider position (50).
		const divDelta = v.recordDividerHeight(36);
		expect(divDelta).toBe(36 - DEFAULT_DIVIDER_HEIGHT_PX);
		expect(v.offsetOfPosition(50)).toBe(
			50 * DEFAULT_ROW_HEIGHT_PX + DEFAULT_TRANSLATION_EXTRA_PX + delta
		);
		expect(v.offsetOfPosition(51)).toBe(
			51 * DEFAULT_ROW_HEIGHT_PX + DEFAULT_TRANSLATION_EXTRA_PX + delta + 36
		);
	});

	it('pins active text-selection keys in the mounted range and releases them when cleared', () => {
		const v = new ChatVirtualizer();
		v.syncItems(makeItems(500), null);
		const pinnedBottom = v.computeRange({
			scrollTop: 0,
			viewportHeight: 500,
			pinned: true,
			force: true
		});
		expect(pinnedBottom.start).toBeGreaterThan(400);

		// Pinning a selection at keys 350..490 extends start down to include position 349.
		const withSelection = v.computeRange({
			scrollTop: 0,
			viewportHeight: 500,
			pinned: true,
			selectionKeys: { min: 350, max: 490 }
		});
		expect(withSelection.start).toBeLessThanOrEqual(349);
		expect(withSelection.end).toBe(500);

		// Clearing selection with force shrinks back to normal overscan window.
		const cleared = v.computeRange({
			scrollTop: 0,
			viewportHeight: 500,
			pinned: true,
			selectionKeys: null,
			force: true
		});
		expect(cleared.start).toBe(pinnedBottom.start);
	});

	it('measures exact trimmed prefix height and prunes removed height entries on syncItems', () => {
		const v = new ChatVirtualizer();
		v.syncItems(makeItems(100), null);
		v.recordHeight(1, 40);
		v.recordHeight(2, 30.25);
		v.recordHeight(3, 50);

		expect(v.measurePrefixHeight(3)).toBeCloseTo(120.25, 6);

		// Trim first 3 items (indices 1..3).
		v.syncItems(makeItems(97, 4), null);
		expect(v.positionOf(1)).toBeUndefined();
		expect(v.positionOf(4)).toBe(0);
		expect(v.totalHeightPx).toBe(97 * DEFAULT_ROW_HEIGHT_PX);

		// Invalidate single and all cached heights cleanly.
		v.recordHeight(4, 60);
		expect(v.totalHeightPx).toBe(97 * DEFAULT_ROW_HEIGHT_PX + (60 - DEFAULT_ROW_HEIGHT_PX));
		v.invalidateHeight(4);
		expect(v.totalHeightPx).toBe(97 * DEFAULT_ROW_HEIGHT_PX);

		v.recordHeight(5, 70);
		v.recordHeight(6, 80);
		v.invalidateAllHeights();
		expect(v.totalHeightPx).toBe(97 * DEFAULT_ROW_HEIGHT_PX);
	});
});
