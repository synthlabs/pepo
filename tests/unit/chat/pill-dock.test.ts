import { describe, expect, it } from 'vitest';
import {
	collapseDockItem,
	defaultMaxExpandedForWidth,
	expandDockItem,
	resolveDockLayout,
	toggleDockItemExpanded,
	type MeasuredPillWidths,
	type PillDockItem
} from '#lib/chat/pill-dock.ts';

describe('pill dock state resolution', () => {
	it('sorts items by descending priority while preserving input order for ties', () => {
		const items: PillDockItem[] = [
			{ id: 'low', kind: 'low', priority: 10 },
			{ id: 'high-first', kind: 'high', priority: 100 },
			{ id: 'mid', kind: 'mid', priority: 50 },
			{ id: 'high-second', kind: 'high', priority: 100 }
		];

		const layout = resolveDockLayout({ items, dockWidth: 800 });
		expect(layout.visibleEntries.map((entry) => entry.item.id)).toEqual([
			'high-first',
			'high-second',
			'mid',
			'low'
		]);
	});

	it('respects supported state fallbacks and never hides non-sheddable pills', () => {
		const items: PillDockItem[] = [
			{ id: 'critical', kind: 'notice', priority: 100 },
			{
				id: 'event',
				kind: 'event',
				priority: 50,
				supportedStates: ['compact', 'expanded'],
				sheddable: true
			}
		];

		const hiddenLayout = resolveDockLayout({
			items,
			dockWidth: 800,
			densityOverride: 'hidden',
			expandedIds: ['critical', 'event']
		});
		expect(hiddenLayout.entries.map((e) => [e.item.id, e.state])).toEqual([
			['critical', 'normal'],
			['event', 'hidden']
		]);
		expect(hiddenLayout.visibleEntries.map((e) => e.item.id)).toEqual(['critical']);
		expect(hiddenLayout.activeExpandedIds).toEqual([]);

		const compactLayout = resolveDockLayout({
			items,
			dockWidth: 360,
			densityOverride: 'compact'
		});
		expect(compactLayout.entries.map((e) => [e.item.id, e.state])).toEqual([
			['critical', 'normal'],
			['event', 'compact']
		]);
	});

	it('applies deterministic narrow, sibling, minDensity, and expanded-sibling compact triggers', () => {
		const jump: PillDockItem = {
			id: 'jump',
			kind: 'jump',
			priority: 50,
			supportedStates: ['compact'],
			compactOn: ['narrow', 'siblings', 'overflow', 'expanded-sibling']
		};
		const poll: PillDockItem = {
			id: 'poll',
			kind: 'poll',
			priority: 100,
			supportedStates: ['compact', 'expanded'],
			compactOn: ['narrow', 'overflow', 'expanded-sibling']
		};

		// Solo on wide dock stays normal.
		expect(resolveDockLayout({ items: [jump], dockWidth: 640 }).visibleEntries[0].state).toBe(
			'normal'
		);

		// Solo on narrow dock compacts.
		expect(resolveDockLayout({ items: [jump], dockWidth: 420 }).visibleEntries[0].state).toBe(
			'compact'
		);

		// Forced minDensity compacts even when solo and wide.
		expect(
			resolveDockLayout({
				items: [{ ...jump, minDensity: 'compact' }],
				dockWidth: 800
			}).visibleEntries[0].state
		).toBe('compact');

		// Sibling compacts jump (opted into 'siblings') while poll stays normal.
		const shared = resolveDockLayout({ items: [poll, jump], dockWidth: 800 });
		expect(shared.visibleEntries.map((e) => [e.item.id, e.state])).toEqual([
			['poll', 'normal'],
			['jump', 'compact']
		]);

		// Expanding one pill steps down non-expanded siblings that opt into 'expanded-sibling'.
		const hype: PillDockItem = {
			id: 'hype',
			kind: 'hype',
			priority: 80,
			supportedStates: ['compact', 'expanded']
		};
		const expanded = resolveDockLayout({
			items: [poll, hype],
			dockWidth: 800,
			expandedIds: ['hype']
		});
		expect(expanded.visibleEntries.map((e) => [e.item.id, e.state])).toEqual([
			['poll', 'compact'],
			['hype', 'expanded']
		]);
	});

	it('scales maxExpanded progressively with dock width and evicts oldest expanded pills on cap shrink', () => {
		expect(defaultMaxExpandedForWidth(400)).toBe(1);
		expect(defaultMaxExpandedForWidth(719)).toBe(1);
		expect(defaultMaxExpandedForWidth(720)).toBe(2);
		expect(defaultMaxExpandedForWidth(1079)).toBe(2);
		expect(defaultMaxExpandedForWidth(1080)).toBe(3);

		const items: PillDockItem[] = [
			{ id: 'a', kind: 'event', priority: 100, supportedStates: ['compact', 'expanded'] },
			{ id: 'b', kind: 'event', priority: 80, supportedStates: ['compact', 'expanded'] },
			{ id: 'c', kind: 'event', priority: 60, supportedStates: ['compact', 'expanded'] }
		];

		// Expand helpers follow FIFO cap eviction.
		let expanded = expandDockItem([], 'a', 2);
		expanded = expandDockItem(expanded, 'b', 2);
		expect(expanded).toEqual(['a', 'b']);
		expanded = expandDockItem(expanded, 'c', 2);
		expect(expanded).toEqual(['b', 'c']);
		expect(collapseDockItem(expanded, 'b')).toEqual(['c']);
		expect(toggleDockItemExpanded(['b', 'c'], 'b', 2)).toEqual(['c']);

		// On a 900px dock (max 2), two pills can remain expanded while the third compacts.
		const wide = resolveDockLayout({
			items,
			dockWidth: 900,
			expandedIds: ['a', 'b']
		});
		expect(wide.maxExpanded).toBe(2);
		expect(wide.activeExpandedIds).toEqual(['a', 'b']);
		expect(wide.visibleEntries.map((e) => [e.item.id, e.state])).toEqual([
			['a', 'expanded'],
			['b', 'expanded'],
			['c', 'compact']
		]);

		// Shrinking to 600px (max 1) automatically drops oldest ('a') and keeps newest ('b').
		const narrowed = resolveDockLayout({
			items,
			dockWidth: 600,
			expandedIds: ['a', 'b']
		});
		expect(narrowed.maxExpanded).toBe(1);
		expect(narrowed.activeExpandedIds).toEqual(['b']);
		expect(narrowed.visibleEntries.map((e) => [e.item.id, e.state])).toEqual([
			['a', 'compact'],
			['b', 'expanded'],
			['c', 'compact']
		]);
	});

	it('steps lowest-priority pills down on horizontal overflow and applies hysteresis to prevent oscillation', () => {
		const items: PillDockItem[] = [
			{ id: 'high', kind: 'event', priority: 100, supportedStates: ['compact'] },
			{ id: 'low', kind: 'event', priority: 50, supportedStates: ['compact'] }
		];

		const measured = new Map<string, MeasuredPillWidths>([
			['high', { normal: 260, compact: 100 }],
			['low', { normal: 260, compact: 100 }]
		]);

		// 260 + 260 + 6 = 526 > 520 -> lowest priority ('low') steps down to compact (260 + 100 + 6 = 366 <= 520).
		const tight = resolveDockLayout({
			items,
			dockWidth: 520,
			gapPx: 6,
			measuredWidths: measured
		});
		expect(tight.visibleEntries.map((e) => [e.item.id, e.state])).toEqual([
			['high', 'normal'],
			['low', 'compact']
		]);
		expect([...tight.overflowCompactedIds]).toEqual(['low']);

		// Slight resize to 532px is still inside the 16px hysteresis band (526 + 16 = 542 > 532), so 'low' stays compact.
		const boundary = resolveDockLayout({
			items,
			dockWidth: 532,
			gapPx: 6,
			measuredWidths: measured,
			previouslyOverflowCompacted: tight.overflowCompactedIds
		});
		expect(boundary.visibleEntries.map((e) => [e.item.id, e.state])).toEqual([
			['high', 'normal'],
			['low', 'compact']
		]);

		// Past the hysteresis band (544 >= 542), 'low' cleanly recovers to normal.
		const recovered = resolveDockLayout({
			items,
			dockWidth: 544,
			gapPx: 6,
			measuredWidths: measured,
			previouslyOverflowCompacted: boundary.overflowCompactedIds
		});
		expect(recovered.visibleEntries.map((e) => [e.item.id, e.state])).toEqual([
			['high', 'normal'],
			['low', 'normal']
		]);
	});

	it('waits to measure a cold-cache compacted pill before over-compacting higher-priority siblings', () => {
		const items: PillDockItem[] = [
			{ id: 'high', kind: 'event', priority: 100, supportedStates: ['compact'] },
			{ id: 'low', kind: 'event', priority: 50, supportedStates: ['compact'] }
		];

		// Only normal widths measured so far (no compact width cached yet).
		const cold = new Map<string, MeasuredPillWidths>([
			['high', { normal: 260 }],
			['low', { normal: 260 }]
		]);

		const firstPass = resolveDockLayout({
			items,
			dockWidth: 500,
			gapPx: 6,
			measuredWidths: cold
		});
		expect(firstPass.visibleEntries.map((e) => [e.item.id, e.state])).toEqual([
			['high', 'normal'],
			['low', 'compact']
		]);
	});
});
