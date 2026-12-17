<script lang="ts">
	import type { Snippet } from 'svelte';
	import { getContext } from 'svelte';
	import type { HTMLAttributes, HTMLButtonAttributes } from 'svelte/elements';
	import { mergeProps } from 'bits-ui';
	import X from '@lucide/svelte/icons/x';
	import {
		PILL_DOCK_CONTEXT,
		type PillDockContext,
		type PillDockVisibleState
	} from '#lib/chat/pill-dock.ts';
	import * as Tooltip from '#lib/components/ui/tooltip/index.ts';
	import { cn } from '#lib/utils.ts';

	export type ChatDockPillTone = 'neutral' | 'error' | 'cooldown' | 'info' | 'accent';
	export type ChatDockPillShape = 'auto' | 'pill' | 'card';

	type ShellRestProps = Omit<HTMLAttributes<HTMLDivElement>, 'children' | 'class' | 'onclick'> &
		Omit<HTMLButtonAttributes, 'children' | 'class' | 'onclick' | 'type'>;

	let {
		state: pillState = 'normal',
		tone = 'neutral',
		shape = 'auto',
		onclick,
		dismissible = false,
		dismissLabel = 'Dismiss',
		dismissAttrs,
		ondismiss,
		tooltip,
		tooltipEnabled = true,
		tooltipSide,
		tooltipDelayDuration = 200,
		tooltipClass,
		tooltipAttrs,
		class: className,
		children,
		...restProps
	}: {
		state?: PillDockVisibleState;
		tone?: ChatDockPillTone;
		shape?: ChatDockPillShape;
		onclick?: (event: MouseEvent) => void;
		dismissible?: boolean;
		dismissLabel?: string;
		dismissAttrs?: Record<string, unknown>;
		ondismiss?: () => void;
		tooltip?: string | Snippet;
		tooltipEnabled?: boolean;
		tooltipSide?: 'top' | 'bottom';
		tooltipDelayDuration?: number;
		tooltipClass?: string;
		tooltipAttrs?: Record<string, unknown>;
		class?: string;
		children: Snippet;
	} & ShellRestProps = $props();

	const dockContext = getContext<PillDockContext | undefined>(PILL_DOCK_CONTEXT);

	let resolvedTooltipSide = $derived<'top' | 'bottom'>(
		tooltipSide ?? dockContext?.tooltipSide ?? 'top'
	);
	let resolvedShape = $derived<'pill' | 'card'>(
		shape === 'auto' ? (pillState === 'expanded' ? 'card' : 'pill') : shape
	);
	let isButtonElement = $derived(Boolean(onclick) && !dismissible);
	let hasTooltip = $derived(tooltip !== undefined);
	let showTooltip = $derived(hasTooltip && tooltipEnabled);

	let toneBorderClass = $derived(
		tone === 'error'
			? 'border-red-500/20 dark:border-red-400/18'
			: tone === 'cooldown'
				? 'border-amber-500/22 dark:border-amber-400/18'
				: tone === 'accent'
					? 'border-primary/35'
					: 'border-input'
	);

	let shellClass = $derived(
		cn(
			'bg-background/90 text-foreground focus-visible:ring-ring focus-visible:ring-offset-background pointer-events-auto inline-flex max-w-full items-center gap-1.5 overflow-hidden border text-xs leading-4 shadow-sm outline-hidden backdrop-blur-sm focus-visible:ring-2 focus-visible:ring-offset-2',
			resolvedShape === 'card'
				? 'rounded-lg px-3 py-2'
				: dismissible
					? 'h-7 rounded-full py-0 pr-1.5 pl-2.5'
					: 'h-7 rounded-full px-3 py-0',
			isButtonElement &&
				'hover:bg-accent hover:text-accent-foreground cursor-pointer transition-colors',
			toneBorderClass,
			className
		)
	);
</script>

{#snippet pillContent()}
	{@render children()}
	{#if dismissible}
		<button
			type="button"
			aria-label={dismissLabel}
			{...dismissAttrs}
			class="text-muted-foreground hover:bg-accent hover:text-foreground focus-visible:ring-ring inline-flex size-5 shrink-0 cursor-pointer items-center justify-center rounded-full outline-hidden transition-colors focus-visible:ring-2"
			onmousedown={(event) => event.preventDefault()}
			onclick={() => ondismiss?.()}
		>
			<X class="size-3.5" strokeWidth={1.75} aria-hidden="true" />
		</button>
	{/if}
{/snippet}

{#snippet pillElement(triggerProps: Record<string, unknown> = {})}
	{#if isButtonElement}
		<button
			type="button"
			{...mergeProps(triggerProps, restProps, { onclick })}
			data-chat-dock-pill-shape={resolvedShape}
			class={shellClass}
		>
			{@render pillContent()}
		</button>
	{:else}
		<div
			{...mergeProps(triggerProps, restProps, { onclick })}
			data-chat-dock-pill-shape={resolvedShape}
			class={shellClass}
		>
			{@render pillContent()}
		</div>
	{/if}
{/snippet}

{#if hasTooltip}
	<Tooltip.Provider delayDuration={tooltipDelayDuration}>
		<Tooltip.Root disabled={!showTooltip}>
			<Tooltip.Trigger disabled={!showTooltip}>
				{#snippet child({ props })}
					{@render pillElement(showTooltip ? props : {})}
				{/snippet}
			</Tooltip.Trigger>
			{#if showTooltip}
				<Tooltip.Content
					side={resolvedTooltipSide}
					sideOffset={6}
					{...tooltipAttrs}
					class={cn(
						'max-w-[min(24rem,calc(100vw-2rem))] text-xs leading-5 wrap-anywhere whitespace-pre-wrap',
						tooltipClass
					)}
				>
					{#if typeof tooltip === 'string'}
						{tooltip}
					{:else if tooltip}
						{@render tooltip()}
					{/if}
				</Tooltip.Content>
			{/if}
		</Tooltip.Root>
	</Tooltip.Provider>
{:else}
	{@render pillElement()}
{/if}
