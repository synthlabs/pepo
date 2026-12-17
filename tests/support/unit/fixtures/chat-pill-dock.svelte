<script lang="ts">
	import { untrack } from 'svelte';
	import type {
		PillCompactTrigger,
		PillDockDensityOverride,
		PillDockEdge,
		PillDockItem,
		PillDockRenderContext
	} from '#lib/chat/pill-dock.ts';
	import ChatDockPill, { type ChatDockPillTone } from '#lib/components/chat/chat-dock-pill.svelte';
	import ChatPillDock from '#lib/components/chat/chat-pill-dock.svelte';

	export interface FixturePillSpec {
		id: string;
		kind: string;
		priority: number;
		label: string;
		compactLabel?: string;
		expandedText?: string;
		tone?: ChatDockPillTone;
		compactable?: boolean;
		expandable?: boolean;
		sheddable?: boolean;
		compactOn?: readonly PillCompactTrigger[];
		dismissible?: boolean;
		tooltip?: string;
	}

	type BoundFixtureItem = PillDockItem<BoundFixtureItem> & {
		spec: FixturePillSpec;
	};

	let {
		edge = 'top',
		specs = [],
		densityOverride,
		maxExpanded,
		onDismiss
	}: {
		edge?: PillDockEdge;
		specs?: FixturePillSpec[];
		densityOverride?: PillDockDensityOverride;
		maxExpanded?: number | ((dockWidth: number) => number);
		onDismiss?: (id: string) => void;
	} = $props();

	let currentEdge = $state(untrack(() => edge));
	let currentSpecs = $state(untrack(() => specs));
	let currentDensity = $state(untrack(() => densityOverride));

	export function setEdge(next: PillDockEdge) {
		currentEdge = next;
	}

	export function setSpecs(next: FixturePillSpec[]) {
		currentSpecs = next;
	}

	export function setDensityOverride(next: PillDockDensityOverride | undefined) {
		currentDensity = next;
	}

	let items = $derived<BoundFixtureItem[]>(
		currentSpecs.map((spec) => ({
			id: spec.id,
			kind: spec.kind,
			priority: spec.priority,
			compactOn: spec.compactOn,
			sheddable: spec.sheddable,
			spec,
			states: {
				normal: normalPill,
				...(spec.compactable ? { compact: compactPill } : {}),
				...(spec.expandable ? { expanded: expandedPill } : {})
			}
		}))
	);
</script>

{#snippet normalPill(ctx: PillDockRenderContext<BoundFixtureItem>)}
	<ChatDockPill
		state={ctx.state}
		tone={ctx.item.spec.tone ?? 'neutral'}
		onclick={ctx.canExpand ? ctx.toggleExpanded : undefined}
		dismissible={ctx.item.spec.dismissible}
		dismissLabel={`Dismiss ${ctx.item.spec.label}`}
		ondismiss={() => onDismiss?.(ctx.item.id)}
		tooltip={ctx.item.spec.tooltip}
		data-fixture-pill={ctx.item.id}
		data-fixture-tooltip-side={ctx.tooltipSide}
	>
		<span>{ctx.item.spec.label}</span>
	</ChatDockPill>
{/snippet}

{#snippet compactPill(ctx: PillDockRenderContext<BoundFixtureItem>)}
	<ChatDockPill
		state={ctx.state}
		tone={ctx.item.spec.tone ?? 'neutral'}
		onclick={ctx.canExpand ? ctx.toggleExpanded : undefined}
		tooltip={ctx.item.spec.tooltip}
		data-fixture-pill={ctx.item.id}
		data-fixture-tooltip-side={ctx.tooltipSide}
	>
		<span>{ctx.item.spec.compactLabel ?? ctx.item.spec.label}</span>
	</ChatDockPill>
{/snippet}

{#snippet expandedPill(ctx: PillDockRenderContext<BoundFixtureItem>)}
	<ChatDockPill
		state={ctx.state}
		tone={ctx.item.spec.tone ?? 'accent'}
		data-fixture-pill={ctx.item.id}
		data-fixture-tooltip-side={ctx.tooltipSide}
	>
		<div class="flex flex-col gap-1">
			<div class="flex items-center justify-between gap-2">
				<span class="font-medium">{ctx.item.spec.label}</span>
				<button
					type="button"
					data-fixture-collapse={ctx.item.id}
					onclick={ctx.collapse}
					class="text-muted-foreground hover:text-foreground text-xs"
				>
					Close
				</button>
			</div>
			<p data-fixture-expanded-body={ctx.item.id}>
				{ctx.item.spec.expandedText ?? `Details for ${ctx.item.spec.label}`}
			</p>
		</div>
	</ChatDockPill>
{/snippet}

<div class="relative h-80 w-full">
	<input type="text" data-fixture-input aria-label="Fixture input" />
	<button type="button" data-fixture-outside>Outside target</button>
	<div data-chat-dock-portal>
		<button type="button" data-fixture-portal-target>Portal target</button>
	</div>
	<ChatPillDock edge={currentEdge} {items} densityOverride={currentDensity} {maxExpanded} />
</div>
