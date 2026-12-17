import { describe, expect, it, vi } from 'vitest';
import {
	getHistoryOriginSpacer,
	getPrependHistoryOriginSpacer,
	measureHistoryOriginSpacer,
	measurePrefixHistoryOriginSpacer
} from '#lib/chat/history-origin.ts';

describe('history origin spacer', () => {
	it('preserves the fractional origin after removing a natural inline row', () => {
		expect(getHistoryOriginSpacer(0, [28, 30.25, 36], 1)).toBeCloseTo(0.2501, 6);
	});

	it.each([
		[1, 1],
		[1.1, 10],
		[1.25, 4],
		[1.5, 2],
		[1.75, 4],
		[2, 1]
	])('preserves whole CSS and device pixels at DPR %s', (ratio, period) => {
		const currentHeight = 0.25;
		const removed = 31.75;
		const next = getHistoryOriginSpacer(currentHeight, [removed], ratio);
		const removedWithSpacer = currentHeight + removed - next;
		expect(next).toBeGreaterThanOrEqual(0);
		expect(next).toBeLessThanOrEqual(period);
		expect(removedWithSpacer / period).toBeCloseTo(Math.round(removedWithSpacer / period), 3);
		expect(removedWithSpacer * ratio).toBeCloseTo(Math.round(removedWithSpacer * ratio), 3);
	});

	it('normalizes floating point error at an alignment boundary', () => {
		expect(getHistoryOriginSpacer(0, [28.000001], 1.25)).toBe(0);
	});

	it('uses zero spacer when no period fits within ten CSS pixels', () => {
		expect(getHistoryOriginSpacer(0.25, [30.25], 1.234567)).toBe(0);
	});

	it('measures only rendered rows being removed, including the actual spacer', () => {
		const spacer = document.createElement('div');
		spacer.getBoundingClientRect = () => ({ height: 0.5 }) as DOMRect;
		const rows = ['older', 'removed', 'retained'].map((key) => {
			const row = document.createElement('div');
			row.dataset.chatMessageIndex = key;
			row.getBoundingClientRect = () => ({ height: 30.25 }) as DOMRect;
			return row;
		});
		expect(
			measureHistoryOriginSpacer(spacer, rows, new Set(['removed', 'not-rendered']), 1)
		).toBeCloseTo(0.7501, 6);
	});

	it('resets the origin when no rendered rows survive cleanup', () => {
		const row = document.createElement('div');
		row.dataset.chatMessageIndex = 'removed';
		expect(measureHistoryOriginSpacer(undefined, [row], new Set(['removed']), 1)).toBe(0);
		expect(measureHistoryOriginSpacer(undefined, [], new Set(['not-rendered']), 1)).toBe(0);
	});

	it('preserves the fractional origin after prepending fractional rows', () => {
		const first = getPrependHistoryOriginSpacer(0, 30.25, 1);
		expect(first).toBeCloseTo(0.7501, 6);
		expect(first + 30.25).toBeCloseTo(31.0001, 6);

		// Blink stores spacer height quantized to LayoutUnit (0.75); three more 30.25px rows realign to 0.
		const second = getPrependHistoryOriginSpacer(0.75, 90.75, 1);
		expect(second).toBe(0);
	});

	it.each([
		[1, 1],
		[1.1, 10],
		[1.25, 4],
		[1.5, 2],
		[1.75, 4],
		[2, 1]
	])('preserves whole CSS and device pixels on prepend at DPR %s', (ratio, period) => {
		const currentHeight = 0.25;
		const added = 30.25;
		const next = getPrependHistoryOriginSpacer(currentHeight, added, ratio);
		const netShift = next + added - currentHeight;
		expect(next).toBeGreaterThanOrEqual(0);
		expect(next).toBeLessThanOrEqual(period);
		expect(netShift / period).toBeCloseTo(Math.round(netShift / period), 3);
		expect(netShift * ratio).toBeCloseTo(Math.round(netShift * ratio), 3);
	});

	it('normalizes floating point error and non-positive additions on prepend', () => {
		expect(getPrependHistoryOriginSpacer(0, 28.000001, 1.25)).toBe(0);
		expect(getPrependHistoryOriginSpacer(0, 27.999999, 1)).toBe(0);
		expect(getPrependHistoryOriginSpacer(0.75, 0, 1)).toBe(0.75);
		expect(getPrependHistoryOriginSpacer(0.25, 30.25, 1.234567)).toBe(0);
	});

	it('measures prefix trim spacer in O(1) using first removed and first retained tops', () => {
		const spacer = document.createElement('div');
		spacer.getBoundingClientRect = () => ({ height: 0.5 }) as DOMRect;
		const rectSpies = Array.from({ length: 200 }, (_, index) =>
			vi.fn(() => ({ top: 0.5 + index * 30.25, height: 30.25 }) as DOMRect)
		);
		const rows = rectSpies.map((spy) => {
			const row = document.createElement('div');
			row.getBoundingClientRect = spy;
			return row;
		});

		const next = measurePrefixHistoryOriginSpacer(spacer, rows, 100, 1);
		expect(next).toBeCloseTo(getHistoryOriginSpacer(0.5, [100 * 30.25], 1), 6);
		expect(rectSpies[0]).toHaveBeenCalledOnce();
		expect(rectSpies[100]).toHaveBeenCalledOnce();
		for (let index = 1; index < 100; index++) {
			expect(rectSpies[index]).not.toHaveBeenCalled();
		}
	});

	it('handles boundary counts and falls back to row heights when top is unavailable', () => {
		const spacer = document.createElement('div');
		spacer.getBoundingClientRect = () => ({ height: 0.5 }) as DOMRect;
		const rows = [0, 1, 2].map(() => {
			const row = document.createElement('div');
			row.getBoundingClientRect = () => ({ height: 30.25 }) as DOMRect;
			return row;
		});

		expect(measurePrefixHistoryOriginSpacer(spacer, rows, 0, 1)).toBe(0.5);
		expect(measurePrefixHistoryOriginSpacer(spacer, rows, 3, 1)).toBe(0);
		expect(measurePrefixHistoryOriginSpacer(spacer, rows, 5, 1)).toBe(0);
		expect(measurePrefixHistoryOriginSpacer(spacer, rows, 2, 1)).toBeCloseTo(
			getHistoryOriginSpacer(0.5, [30.25, 30.25], 1),
			6
		);
	});
});
