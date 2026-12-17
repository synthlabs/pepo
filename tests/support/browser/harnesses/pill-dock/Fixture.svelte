<script lang="ts">
	import { onDestroy, onMount } from 'svelte';
	import type {
		PillCompactTrigger,
		PillDockDensityOverride,
		PillDockItem,
		PillDockRenderContext
	} from '#lib/chat/pill-dock.ts';
	import ChatDockPill, { type ChatDockPillTone } from '#lib/components/chat/chat-dock-pill.svelte';
	import ChatPillDock from '#lib/components/chat/chat-pill-dock.svelte';
	import { applyReduceMotionPreference } from '#lib/motion.svelte.ts';

	interface HarnessPillSpec {
		id: string;
		kind: string;
		priority: number;
		label: string;
		compactLabel?: string;
		expandedText?: string;
		normalWidthPx?: number;
		compactWidthPx?: number;
		tone?: ChatDockPillTone;
		compactable?: boolean;
		expandable?: boolean;
		sheddable?: boolean;
		compactOn?: readonly PillCompactTrigger[];
	}

	type BoundItem = PillDockItem<BoundItem> & {
		spec: HarnessPillSpec;
	};

	let topSpecs = $state<HarnessPillSpec[]>([]);
	let bottomSpecs = $state<HarnessPillSpec[]>([]);
	let topDensity = $state<PillDockDensityOverride | undefined>(undefined);
	let bottomDensity = $state<PillDockDensityOverride | undefined>(undefined);
	let frameWidthPx = $state<number | null>(null);

	const toItems = (specs: HarnessPillSpec[]): BoundItem[] =>
		specs.map((spec) => ({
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
		}));

	let topItems = $derived(toItems(topSpecs));
	let bottomItems = $derived(toItems(bottomSpecs));

	let cleanupMotion: (() => void) | undefined;

	onMount(() => {
		cleanupMotion = applyReduceMotionPreference('system');
		const api = {
			ready: true,
			setTopItems(next: HarnessPillSpec[]) {
				topSpecs = next;
			},
			setBottomItems(next: HarnessPillSpec[]) {
				bottomSpecs = next;
			},
			setTopDensity(next: PillDockDensityOverride | undefined) {
				topDensity = next;
			},
			setBottomDensity(next: PillDockDensityOverride | undefined) {
				bottomDensity = next;
			},
			setFrameWidth(px: number | null) {
				frameWidthPx = px;
			},
			setTheme(theme: 'dark' | 'light') {
				document.documentElement.classList.toggle('dark', theme === 'dark');
			}
		};
		(window as unknown as { pillDockHarness?: typeof api }).pillDockHarness = api;
	});

	onDestroy(() => {
		cleanupMotion?.();
	});
</script>

{#snippet normalPill(ctx: PillDockRenderContext<BoundItem>)}
	<ChatDockPill
		state={ctx.state}
		tone={ctx.item.spec.tone ?? 'neutral'}
		onclick={ctx.canExpand ? ctx.toggleExpanded : undefined}
		data-pill-id={ctx.item.id}
		data-pill-state={ctx.state}
		style={ctx.item.spec.normalWidthPx ? `width: ${ctx.item.spec.normalWidthPx}px;` : undefined}
		class="justify-center whitespace-nowrap"
	>
		<span>{ctx.item.spec.label}</span>
	</ChatDockPill>
{/snippet}

{#snippet compactPill(ctx: PillDockRenderContext<BoundItem>)}
	<ChatDockPill
		state={ctx.state}
		tone={ctx.item.spec.tone ?? 'neutral'}
		onclick={ctx.canExpand ? ctx.toggleExpanded : undefined}
		data-pill-id={ctx.item.id}
		data-pill-state={ctx.state}
		style={ctx.item.spec.compactWidthPx ? `width: ${ctx.item.spec.compactWidthPx}px;` : undefined}
		class="justify-center whitespace-nowrap"
	>
		<span>{ctx.item.spec.compactLabel ?? ctx.item.spec.label}</span>
	</ChatDockPill>
{/snippet}

{#snippet expandedPill(ctx: PillDockRenderContext<BoundItem>)}
	<ChatDockPill
		state={ctx.state}
		tone={ctx.item.spec.tone ?? 'accent'}
		data-pill-id={ctx.item.id}
		data-pill-state={ctx.state}
		class="w-72 flex-col items-stretch gap-1.5"
	>
		<div class="flex items-center justify-between gap-2">
			<span class="font-medium">{ctx.item.spec.label}</span>
			<button
				type="button"
				data-pill-collapse={ctx.item.id}
				onclick={ctx.collapse}
				class="text-muted-foreground hover:text-foreground cursor-pointer text-xs"
			>
				Close
			</button>
		</div>
		<p class="text-muted-foreground text-xs">
			{ctx.item.spec.expandedText ?? `Expanded details for ${ctx.item.spec.label}`}
		</p>
	</ChatDockPill>
{/snippet}

<div class="bg-background text-foreground flex h-dvh w-screen items-center justify-center p-4">
	<div
		data-dock-stage
		class="border-border bg-content-primary relative h-full min-h-96 overflow-hidden border"
		style={frameWidthPx !== null ? `width: ${frameWidthPx}px;` : 'width: 100%;'}
	>
		<button
			type="button"
			data-outside-area
			class="text-muted-foreground absolute top-1/2 left-1/2 -translate-x-1/2 -translate-y-1/2 text-xs"
		>
			Chat area
		</button>
		<ChatPillDock edge="top" items={topItems} densityOverride={topDensity} />
		<ChatPillDock edge="bottom" items={bottomItems} densityOverride={bottomDensity} />
	</div>
</div>
