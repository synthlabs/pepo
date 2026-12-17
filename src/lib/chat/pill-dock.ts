import type { Snippet } from 'svelte';

export const PILL_DOCK_CONTEXT = Symbol('pepo-chat-pill-dock');

export const DEFAULT_NARROW_DOCK_WIDTH_PX = 480;
export const DEFAULT_DOCK_GAP_PX = 6;
export const OVERFLOW_HYSTERESIS_PX = 16;

export type PillDockEdge = 'top' | 'bottom';
export type PillDockState = 'normal' | 'compact' | 'expanded' | 'hidden';
export type PillDockVisibleState = Exclude<PillDockState, 'hidden'>;
export type PillCompactTrigger = 'narrow' | 'siblings' | 'overflow' | 'expanded-sibling';
export type PillDockDensityOverride = 'normal' | 'compact' | 'hidden';

export const DEFAULT_COMPACT_TRIGGERS: readonly PillCompactTrigger[] = [
	'narrow',
	'overflow',
	'expanded-sibling'
];

export interface PillDockContext {
	readonly edge: PillDockEdge;
	readonly tooltipSide: 'top' | 'bottom';
}

export interface PillDockRenderContext<T extends PillDockDescriptor = PillDockDescriptor> {
	item: T;
	state: PillDockVisibleState;
	edge: PillDockEdge;
	tooltipSide: 'top' | 'bottom';
	isExpanded: boolean;
	canExpand: boolean;
	isNarrow: boolean;
	siblingCount: number;
	expand: () => void;
	collapse: () => void;
	toggleExpanded: () => void;
}

export type PillDockStateRenderer<T extends PillDockDescriptor = PillDockDescriptor> = Snippet<
	[PillDockRenderContext<T>]
>;

export interface PillDockStateRenderers<T extends PillDockDescriptor = PillDockDescriptor> {
	normal: PillDockStateRenderer<T>;
	compact?: PillDockStateRenderer<T>;
	expanded?: PillDockStateRenderer<T>;
}

export interface PillDockDescriptor {
	id: string;
	kind: string;
	priority: number;
	supportedStates?: readonly Exclude<PillDockState, 'normal'>[];
	compactOn?: readonly PillCompactTrigger[];
	sheddable?: boolean;
	minDensity?: PillDockDensityOverride;
}

export interface PillDockItem<
	T extends PillDockDescriptor = PillDockDescriptor
> extends PillDockDescriptor {
	states?: PillDockStateRenderers<T>;
}

export interface MeasuredPillWidths {
	normal?: number;
	compact?: number;
	expanded?: number;
}

export interface ResolvedDockEntry<T extends PillDockDescriptor = PillDockDescriptor> {
	item: T;
	state: PillDockState;
	supportedStates: ReadonlySet<PillDockState>;
	overflowCompacted: boolean;
}

export interface VisibleDockEntry<
	T extends PillDockDescriptor = PillDockDescriptor
> extends ResolvedDockEntry<T> {
	state: PillDockVisibleState;
}

export interface ResolveDockLayoutInput<T extends PillDockItem<T>> {
	items: readonly T[];
	dockWidth: number;
	narrowWidthPx?: number;
	gapPx?: number;
	expandedIds?: readonly string[];
	maxExpanded?: number | ((dockWidth: number) => number);
	densityOverride?: PillDockDensityOverride;
	measuredWidths?: ReadonlyMap<string, MeasuredPillWidths>;
	previouslyOverflowCompacted?: ReadonlySet<string>;
}

export interface ResolvedDockLayout<T extends PillDockItem<T>> {
	entries: ResolvedDockEntry<T>[];
	visibleEntries: VisibleDockEntry<T>[];
	activeExpandedIds: string[];
	overflowCompactedIds: ReadonlySet<string>;
	maxExpanded: number;
	isNarrow: boolean;
	hasCompactedItem: boolean;
}

export function defaultMaxExpandedForWidth(dockWidth: number): number {
	if (dockWidth >= 1080) return 3;
	if (dockWidth >= 720) return 2;
	return 1;
}

export function resolveMaxExpanded(
	dockWidth: number,
	maxExpanded: number | ((dockWidth: number) => number) = defaultMaxExpandedForWidth
): number {
	const value = typeof maxExpanded === 'function' ? maxExpanded(dockWidth) : maxExpanded;
	return Math.max(0, Math.floor(value));
}

export function expandDockItem(
	expandedIds: readonly string[],
	id: string,
	maxExpanded: number
): string[] {
	if (maxExpanded <= 0) return [];
	const without = expandedIds.filter((existingId) => existingId !== id);
	const next = [...without, id];
	return next.length > maxExpanded ? next.slice(-maxExpanded) : next;
}

export function collapseDockItem(expandedIds: readonly string[], id: string): string[] {
	if (!expandedIds.includes(id)) return [...expandedIds];
	return expandedIds.filter((existingId) => existingId !== id);
}

export function toggleDockItemExpanded(
	expandedIds: readonly string[],
	id: string,
	maxExpanded: number
): string[] {
	return expandedIds.includes(id)
		? collapseDockItem(expandedIds, id)
		: expandDockItem(expandedIds, id, maxExpanded);
}

export function resolveSupportedStates(
	item: PillDockDescriptor & { states?: Partial<Record<PillDockVisibleState, unknown>> }
): Set<PillDockState> {
	const states = new Set<PillDockState>(['normal']);
	if (item.supportedStates) {
		for (const state of item.supportedStates) {
			states.add(state);
		}
	}
	if (item.states?.compact) states.add('compact');
	if (item.states?.expanded) states.add('expanded');
	if (item.sheddable) states.add('hidden');
	return states;
}

function resolveCompactTriggers(item: PillDockDescriptor): readonly PillCompactTrigger[] {
	return item.compactOn ?? DEFAULT_COMPACT_TRIGGERS;
}

function estimateEntryWidth(
	entry: ResolvedDockEntry<PillDockDescriptor>,
	measuredWidths?: ReadonlyMap<string, MeasuredPillWidths>
): number {
	const measured = measuredWidths?.get(entry.item.id);
	if (!measured) return 0;
	if (entry.state === 'expanded') {
		return measured.expanded ?? measured.normal ?? measured.compact ?? 0;
	}
	if (entry.state === 'compact') {
		return measured.compact ?? measured.normal ?? 0;
	}
	return measured.normal ?? measured.compact ?? 0;
}

function estimateRowWidth(
	visibleEntries: readonly ResolvedDockEntry<PillDockDescriptor>[],
	gapPx: number,
	measuredWidths?: ReadonlyMap<string, MeasuredPillWidths>
): number {
	if (visibleEntries.length === 0) return 0;
	let total = gapPx * Math.max(0, visibleEntries.length - 1);
	for (const entry of visibleEntries) {
		total += estimateEntryWidth(entry, measuredWidths);
	}
	return total;
}

export function resolveDockLayout<T extends PillDockItem<T>>(
	input: ResolveDockLayoutInput<T>
): ResolvedDockLayout<T> {
	const {
		items,
		dockWidth,
		narrowWidthPx = DEFAULT_NARROW_DOCK_WIDTH_PX,
		gapPx = DEFAULT_DOCK_GAP_PX,
		expandedIds = [],
		maxExpanded: maxExpandedOption = defaultMaxExpandedForWidth,
		densityOverride,
		measuredWidths,
		previouslyOverflowCompacted
	} = input;

	const ordered = items
		.map((item, index) => ({ item, index, supportedStates: resolveSupportedStates(item) }))
		.sort((a, b) => b.item.priority - a.item.priority || a.index - b.index);

	const maxExpanded = resolveMaxExpanded(dockWidth, maxExpandedOption);
	const isNarrow = dockWidth > 0 && dockWidth < narrowWidthPx;

	const hiddenIds = new Set<string>();
	for (const { item, supportedStates } of ordered) {
		const requestedHidden = densityOverride === 'hidden' || item.minDensity === 'hidden';
		if (requestedHidden && supportedStates.has('hidden')) {
			hiddenIds.add(item.id);
		}
	}

	const expandableIds = new Set<string>();
	for (const { item, supportedStates } of ordered) {
		if (!hiddenIds.has(item.id) && supportedStates.has('expanded')) {
			expandableIds.add(item.id);
		}
	}

	const validExpanded: string[] = [];
	const seenExpanded = new Set<string>();
	for (const id of expandedIds) {
		if (!expandableIds.has(id) || seenExpanded.has(id)) continue;
		seenExpanded.add(id);
		validExpanded.push(id);
	}
	const activeExpandedIds =
		maxExpanded > 0 && validExpanded.length > maxExpanded
			? validExpanded.slice(-maxExpanded)
			: maxExpanded === 0
				? []
				: validExpanded;
	const activeExpandedSet = new Set(activeExpandedIds);
	const hasAnyExpanded = activeExpandedSet.size > 0;

	const visibleCount = ordered.length - hiddenIds.size;
	const hasSiblings = visibleCount > 1;

	const entries: ResolvedDockEntry<T>[] = ordered.map(({ item, supportedStates }) => {
		if (hiddenIds.has(item.id)) {
			return { item, state: 'hidden', supportedStates, overflowCompacted: false };
		}
		if (activeExpandedSet.has(item.id)) {
			return { item, state: 'expanded', supportedStates, overflowCompacted: false };
		}
		if (supportedStates.has('compact')) {
			const triggers = resolveCompactTriggers(item);
			const shouldCompact =
				densityOverride === 'compact' ||
				item.minDensity === 'compact' ||
				(isNarrow && triggers.includes('narrow')) ||
				(hasSiblings && triggers.includes('siblings')) ||
				(hasAnyExpanded && triggers.includes('expanded-sibling'));
			if (shouldCompact) {
				return { item, state: 'compact', supportedStates, overflowCompacted: false };
			}
		}
		return { item, state: 'normal', supportedStates, overflowCompacted: false };
	});

	const visibleEntries = entries.filter(
		(entry): entry is VisibleDockEntry<T> => entry.state !== 'hidden'
	);

	const overflowCompactedIds = new Set<string>();

	if (dockWidth > 0 && visibleEntries.length > 0) {
		const canOverflowCompact = (entry: VisibleDockEntry<T>) =>
			entry.state === 'normal' &&
			entry.supportedStates.has('compact') &&
			resolveCompactTriggers(entry.item).includes('overflow');

		// Hysteresis pass: keep previously overflow-compacted items compact until there is
		// enough spare width to recover without oscillating on boundary resizes.
		if (previouslyOverflowCompacted && previouslyOverflowCompacted.size > 0) {
			for (let i = visibleEntries.length - 1; i >= 0; i--) {
				const entry = visibleEntries[i];
				if (!previouslyOverflowCompacted.has(entry.item.id) || !canOverflowCompact(entry)) {
					continue;
				}
				const widthWithNormal = estimateRowWidth(visibleEntries, gapPx, measuredWidths);
				if (widthWithNormal + OVERFLOW_HYSTERESIS_PX > dockWidth) {
					entry.state = 'compact';
					entry.overflowCompacted = true;
					overflowCompactedIds.add(entry.item.id);
				}
			}
		}

		// Standard overflow pass: step lowest-priority eligible normal pills to compact.
		while (estimateRowWidth(visibleEntries, gapPx, measuredWidths) > dockWidth) {
			let candidate: VisibleDockEntry<T> | undefined;
			for (let i = visibleEntries.length - 1; i >= 0; i--) {
				if (canOverflowCompact(visibleEntries[i])) {
					candidate = visibleEntries[i];
					break;
				}
			}
			if (!candidate) break;
			candidate.state = 'compact';
			candidate.overflowCompacted = true;
			overflowCompactedIds.add(candidate.item.id);

			// Wait for a newly compacted pill to render and measure before compacting higher-priority siblings.
			if (measuredWidths?.get(candidate.item.id)?.compact === undefined) {
				break;
			}
		}
	}

	const hasCompactedItem = visibleEntries.some((entry) => entry.state === 'compact');

	return {
		entries,
		visibleEntries,
		activeExpandedIds,
		overflowCompactedIds,
		maxExpanded,
		isNarrow,
		hasCompactedItem
	};
}
