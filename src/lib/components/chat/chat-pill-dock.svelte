<script lang="ts" generics="T extends PillDockItem<T>">
	import { onDestroy, setContext, untrack } from 'svelte';
	import { SvelteMap } from 'svelte/reactivity';
	import {
		DEFAULT_DOCK_GAP_PX,
		DEFAULT_NARROW_DOCK_WIDTH_PX,
		PILL_DOCK_CONTEXT,
		collapseDockItem,
		defaultMaxExpandedForWidth,
		expandDockItem,
		resolveDockLayout,
		toggleDockItemExpanded,
		type MeasuredPillWidths,
		type PillDockContext,
		type PillDockDensityOverride,
		type PillDockEdge,
		type PillDockItem,
		type PillDockRenderContext,
		type PillDockStateRenderer,
		type PillDockVisibleState
	} from '#lib/chat/pill-dock.ts';
	import {
		DOCK_ENTER_DURATION_MS,
		DOCK_EXIT_DURATION_MS,
		DockMotionCoordinator,
		dockReveal
	} from '#lib/chat/pill-dock-motion.ts';
	import { reducedMotion } from '#lib/motion.svelte.ts';
	import { cn } from '#lib/utils.ts';

	let {
		edge,
		items,
		pill,
		narrowWidthPx = DEFAULT_NARROW_DOCK_WIDTH_PX,
		gapPx = DEFAULT_DOCK_GAP_PX,
		maxExpanded = defaultMaxExpandedForWidth,
		densityOverride,
		class: className
	}: {
		edge: PillDockEdge;
		items: readonly T[];
		pill?: PillDockStateRenderer<T>;
		narrowWidthPx?: number;
		gapPx?: number;
		maxExpanded?: number | ((dockWidth: number) => number);
		densityOverride?: PillDockDensityOverride;
		class?: string;
	} = $props();

	let dockEl = $state<HTMLDivElement>();
	let dockWidth = $state(0);
	let expandedIds = $state<string[]>([]);
	const measuredWidths = new SvelteMap<string, MeasuredPillWidths>();
	const motion = new DockMotionCoordinator();

	let lastOverflowCompacted: ReadonlySet<string> = new Set();
	let previousRenderedStates = new Map<string, PillDockVisibleState>();

	let tooltipSide = $derived<'top' | 'bottom'>(edge === 'bottom' ? 'top' : 'bottom');

	setContext<PillDockContext>(PILL_DOCK_CONTEXT, {
		get edge() {
			return edge;
		},
		get tooltipSide() {
			return tooltipSide;
		}
	});

	let layout = $derived(
		resolveDockLayout({
			items,
			dockWidth,
			narrowWidthPx,
			gapPx,
			expandedIds,
			maxExpanded,
			densityOverride,
			measuredWidths,
			previouslyOverflowCompacted: lastOverflowCompacted
		})
	);

	// Track dock container width for responsive narrow, overflow, and progressive expansion rules.
	$effect(() => {
		const element = dockEl;
		if (!element) {
			dockWidth = 0;
			return;
		}
		dockWidth = element.clientWidth;
		if (typeof ResizeObserver === 'undefined') return;
		let frame: number | undefined;
		const observer = new ResizeObserver(() => {
			if (frame !== undefined) return;
			frame = requestAnimationFrame(() => {
				frame = undefined;
				dockWidth = element.clientWidth;
			});
		});
		observer.observe(element);
		return () => {
			if (frame !== undefined) cancelAnimationFrame(frame);
			observer.disconnect();
		};
	});

	// Keep cached widths bounded to active items.
	$effect(() => {
		const activeIds = new Set(items.map((item) => item.id));
		untrack(() => {
			for (const id of [...measuredWidths.keys()]) {
				if (!activeIds.has(id)) {
					measuredWidths.delete(id);
				}
			}
		});
	});

	// Prune stale or over-cap expanded IDs so widening later does not unexpectedly reopen them.
	$effect(() => {
		const active = layout.activeExpandedIds;
		untrack(() => {
			if (
				expandedIds.length !== active.length ||
				expandedIds.some((id, index) => id !== active[index])
			) {
				expandedIds = active;
			}
			lastOverflowCompacted = layout.overflowCompactedIds;
		});
	});

	// Snapshot rects before DOM updates, then run WAAPI state morphs and sibling FLIP shifts.
	$effect.pre(() => {
		void layout.visibleEntries.map((entry) => `${entry.item.id}:${entry.state}`).join('|');
		untrack(() => {
			motion.capture(previousRenderedStates);
		});
	});

	$effect(() => {
		const nextStates = new Map<string, PillDockVisibleState>(
			layout.visibleEntries.map((entry) => [entry.item.id, entry.state])
		);
		const reduced = reducedMotion.active;
		untrack(() => {
			motion.animateAfterUpdate(nextStates, { reducedMotion: reduced });
			previousRenderedStates = nextStates;
		});
	});

	// Dismiss expanded pills on Escape (unless already handled by a higher layer) or outside click.
	$effect(() => {
		if (layout.activeExpandedIds.length === 0 || typeof window === 'undefined') return;

		const handleKeydown = (event: KeyboardEvent) => {
			if (event.key !== 'Escape' || event.defaultPrevented) return;
			event.preventDefault();
			expandedIds = [];
		};

		const handlePointerDown = (event: PointerEvent) => {
			const target = event.target as HTMLElement | null;
			if (!target) return;
			if (dockEl?.contains(target)) return;
			if (target.closest('[data-chat-dock-portal]')) return;
			expandedIds = [];
		};

		window.addEventListener('keydown', handleKeydown);
		window.addEventListener('pointerdown', handlePointerDown);
		return () => {
			window.removeEventListener('keydown', handleKeydown);
			window.removeEventListener('pointerdown', handlePointerDown);
		};
	});

	onDestroy(() => {
		motion.dispose();
	});

	function hasRunningAnimations(element: HTMLElement): boolean {
		if (typeof element.getAnimations !== 'function') return false;
		return element
			.getAnimations()
			.some(
				(animation) =>
					animation.playState === 'running' &&
					animation.effect?.getComputedTiming().iterations !== Infinity
			);
	}

	function recordItemWidth(id: string, state: PillDockVisibleState, element: HTMLElement): void {
		if (
			element.dataset.chatDockExiting === 'true' ||
			motion.isAnimating(id) ||
			hasRunningAnimations(element)
		) {
			return;
		}
		const width = Math.ceil(element.getBoundingClientRect().width);
		if (width <= 0) return;
		const existing = measuredWidths.get(id);
		if (existing?.[state] === width) return;
		measuredWidths.set(id, { ...existing, [state]: width });
	}

	function trackDockItem(node: HTMLElement, initial: { id: string; state: PillDockVisibleState }) {
		let current = initial;
		let unregister = motion.register(current.id, node);
		const measure = () => recordItemWidth(current.id, current.state, node);

		measure();
		let frame: number | undefined;
		const scheduleMeasure = () => {
			if (frame !== undefined) return;
			frame = requestAnimationFrame(() => {
				frame = undefined;
				measure();
			});
		};
		let observer: ResizeObserver | undefined;
		if (typeof ResizeObserver !== 'undefined') {
			observer = new ResizeObserver(scheduleMeasure);
			observer.observe(node);
		}

		return {
			update(next: { id: string; state: PillDockVisibleState }) {
				if (next.id !== current.id) {
					unregister();
					unregister = motion.register(next.id, node);
				}
				current = next;
				measure();
			},
			destroy() {
				if (frame !== undefined) cancelAnimationFrame(frame);
				observer?.disconnect();
				unregister();
			}
		};
	}

	function expand(id: string): void {
		const entry = layout.entries.find((candidate) => candidate.item.id === id);
		if (!entry || entry.state === 'hidden' || !entry.supportedStates.has('expanded')) return;
		expandedIds = expandDockItem(layout.activeExpandedIds, id, layout.maxExpanded);
	}

	function collapse(id: string): void {
		expandedIds = collapseDockItem(layout.activeExpandedIds, id);
	}

	function toggleExpanded(id: string): void {
		const entry = layout.entries.find((candidate) => candidate.item.id === id);
		if (!entry || entry.state === 'hidden' || !entry.supportedStates.has('expanded')) return;
		expandedIds = toggleDockItemExpanded(layout.activeExpandedIds, id, layout.maxExpanded);
	}

	function createRenderContext(
		entry: (typeof layout.visibleEntries)[number]
	): PillDockRenderContext<T> {
		const id = entry.item.id;
		return {
			item: entry.item,
			state: entry.state,
			edge,
			tooltipSide,
			isExpanded: entry.state === 'expanded',
			canExpand: entry.supportedStates.has('expanded'),
			isNarrow: layout.isNarrow,
			siblingCount: Math.max(0, layout.visibleEntries.length - 1),
			expand: () => expand(id),
			collapse: () => collapse(id),
			toggleExpanded: () => toggleExpanded(id)
		};
	}

	function resolveItemSnippet(
		entry: (typeof layout.visibleEntries)[number]
	): PillDockStateRenderer<T> | undefined {
		const renderers = entry.item.states;
		if (renderers) {
			return renderers[entry.state] ?? renderers.normal;
		}
		return pill;
	}
</script>

<div
	bind:this={dockEl}
	data-chat-dock={edge}
	data-chat-bottom-dock={edge === 'bottom' ? '' : undefined}
	data-chat-top-dock={edge === 'top' ? '' : undefined}
	data-chat-dock-compact={layout.hasCompactedItem ? 'true' : undefined}
	data-chat-bottom-dock-compact={edge === 'bottom' && layout.hasCompactedItem ? 'true' : undefined}
	data-chat-dock-expanded-count={layout.activeExpandedIds.length > 0
		? String(layout.activeExpandedIds.length)
		: undefined}
	class={cn(
		'pointer-events-none absolute inset-x-2 z-10 flex items-center justify-center gap-1.5',
		edge === 'bottom' ? 'bottom-2 flex-wrap-reverse' : 'top-2 flex-wrap',
		className
	)}
>
	{#each layout.visibleEntries as entry (entry.item.id)}
		{@const ctx = createRenderContext(entry)}
		{@const renderer = resolveItemSnippet(entry)}
		<div
			use:trackDockItem={{ id: entry.item.id, state: entry.state }}
			data-chat-dock-item={entry.item.kind}
			data-chat-dock-item-id={entry.item.id}
			data-chat-dock-item-state={entry.state}
			in:dockReveal={{
				edge,
				dockEl,
				gapPx,
				duration: reducedMotion.active ? 0 : DOCK_ENTER_DURATION_MS
			}}
			out:dockReveal={{
				edge,
				dockEl,
				gapPx,
				duration: reducedMotion.active ? 0 : DOCK_EXIT_DURATION_MS,
				exiting: true
			}}
			class="flex max-w-full justify-center"
		>
			{#if renderer}
				{@render renderer(ctx)}
			{/if}
		</div>
	{/each}
</div>
