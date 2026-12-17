import { describe, expect, it } from 'vitest';
import {
	getTooltipSide,
	isInsideRect,
	isPointInPolygon,
	isPointInSafeTransit,
	type RectLike
} from '#lib/chat/tooltip-safe-polygon.ts';

function rect(left: number, top: number, width: number, height: number): RectLike {
	return { left, top, right: left + width, bottom: top + height, width, height };
}

describe('tooltip-safe-polygon', () => {
	it('detects points inside polygons and rectangles', () => {
		const square = [
			[0, 0],
			[10, 0],
			[10, 10],
			[0, 10]
		] as const;
		expect(isPointInPolygon([5, 5], square)).toBe(true);
		expect(isPointInPolygon([15, 5], square)).toBe(false);
		expect(isInsideRect([5, 5], rect(0, 0, 10, 10))).toBe(true);
		expect(isInsideRect([11, 5], rect(0, 0, 10, 10))).toBe(false);
	});

	it('resolves all four tooltip sides relative to trigger', () => {
		const trigger = rect(100, 100, 20, 20);
		expect(getTooltipSide(trigger, rect(60, 40, 100, 50))).toBe('top');
		expect(getTooltipSide(trigger, rect(60, 130, 100, 50))).toBe('bottom');
		expect(getTooltipSide(trigger, rect(10, 90, 80, 40))).toBe('left');
		expect(getTooltipSide(trigger, rect(130, 90, 80, 40))).toBe('right');
	});

	it('keeps transit open across the gap and diagonal cone toward tooltip content', () => {
		const trigger = rect(100, 100, 20, 20);
		const content = rect(40, 40, 140, 52); // 8px above trigger

		// Straight up across the corridor gap
		expect(
			isPointInSafeTransit({
				point: [110, 96],
				exitPoint: [110, 100],
				exitTarget: 'content',
				triggerRect: trigger,
				contentRect: content
			})
		).toBe(true);

		// Moving diagonally toward the content's top-left corner
		expect(
			isPointInSafeTransit({
				point: [70, 96],
				exitPoint: [105, 100],
				exitTarget: 'content',
				triggerRect: trigger,
				contentRect: content
			})
		).toBe(true);

		// Moving away below the trigger exits the safe zone
		expect(
			isPointInSafeTransit({
				point: [110, 130],
				exitPoint: [110, 120],
				exitTarget: 'content',
				triggerRect: trigger,
				contentRect: content
			})
		).toBe(false);
	});

	it('supports reverse transit from tooltip content back to trigger across all sides', () => {
		const cases = [
			{
				trigger: rect(100, 100, 20, 20),
				content: rect(60, 130, 100, 50), // bottom
				exitPoint: [110, 130] as const,
				insidePoint: [110, 125] as const,
				outsidePoint: [110, 200] as const
			},
			{
				trigger: rect(100, 100, 20, 20),
				content: rect(10, 90, 80, 40), // left
				exitPoint: [90, 110] as const,
				insidePoint: [95, 110] as const,
				outsidePoint: [0, 110] as const
			},
			{
				trigger: rect(100, 100, 20, 20),
				content: rect(130, 90, 80, 40), // right
				exitPoint: [130, 110] as const,
				insidePoint: [125, 110] as const,
				outsidePoint: [240, 110] as const
			}
		];

		for (const testCase of cases) {
			expect(
				isPointInSafeTransit({
					point: testCase.insidePoint,
					exitPoint: testCase.exitPoint,
					exitTarget: 'trigger',
					triggerRect: testCase.trigger,
					contentRect: testCase.content
				})
			).toBe(true);
			expect(
				isPointInSafeTransit({
					point: testCase.outsidePoint,
					exitPoint: testCase.exitPoint,
					exitTarget: 'trigger',
					triggerRect: testCase.trigger,
					contentRect: testCase.content
				})
			).toBe(false);
		}
	});
});
