<script lang="ts">
	import type { Snippet } from 'svelte';
	import SendHorizontal from '@lucide/svelte/icons/send-horizontal';
	import Smile from '@lucide/svelte/icons/smile';
	import {
		COMPOSER_TEXTAREA_MAX_HEIGHT_PX,
		resolveComposerLayout,
		type ComposerStatusDensity,
		type ComposerStatusPlacement
	} from '#lib/chat/composer-layout.ts';
	import { cn } from '#lib/utils.ts';

	interface Props {
		value?: string;
		inputEl?: HTMLTextAreaElement;
		placeholder: string;
		maxLength: number;
		counterThreshold: number;
		sendPending: boolean;
		emotePickerOpen: boolean;
		mentionAutocompleteEnabled: boolean;
		mentionPickerVisible: boolean;
		hasStatuses?: boolean;
		simpleMode?: boolean;
		onsubmit: (event: SubmitEvent) => void;
		oninput: (event: Event) => void;
		onkeydown: (event: KeyboardEvent) => void;
		onclick: () => void;
		onkeyup: (event: KeyboardEvent) => void;
		onblur: () => void;
		ontoggleEmotePicker: () => void;
		popovers?: Snippet;
		header?: Snippet;
		leading?: Snippet<[{ compact: boolean }]>;
		statuses?: Snippet<[{ density: ComposerStatusDensity; placement: ComposerStatusPlacement }]>;
		statusMeasureFull?: Snippet;
		statusMeasureCompact?: Snippet;
	}

	let {
		value = $bindable(''),
		inputEl = $bindable<HTMLTextAreaElement>(),
		placeholder,
		maxLength,
		counterThreshold,
		sendPending,
		emotePickerOpen,
		mentionAutocompleteEnabled,
		mentionPickerVisible,
		hasStatuses = false,
		simpleMode = false,
		onsubmit,
		oninput,
		onkeydown,
		onclick,
		onkeyup,
		onblur,
		ontoggleEmotePicker,
		popovers,
		header,
		leading,
		statuses,
		statusMeasureFull,
		statusMeasureCompact
	}: Props = $props();

	let composerEl = $state<HTMLDivElement>();
	let containerWidth = $state(0);
	let measuredActionsFullWidth = $state(0);
	let measuredActionsCompactWidth = $state(0);
	let measuredStatusFullWidth = $state(0);
	let measuredStatusCompactWidth = $state(0);
	let measuredLeadingWidth = $state(0);

	let hasInput = $derived(value.trim().length > 0);
	let canSend = $derived(hasInput && !sendPending);
	let showCounter = $derived(value.length >= counterThreshold);
	let counterFallbackWidth = $derived(showCounter ? 56 : 0);

	let layout = $derived(
		resolveComposerLayout({
			containerWidth,
			hasStatuses: hasStatuses && Boolean(statuses),
			statusFullWidth: measuredStatusFullWidth,
			statusCompactWidth: measuredStatusCompactWidth,
			actionsFullWidth: measuredActionsFullWidth || 110 + counterFallbackWidth,
			actionsCompactWidth: measuredActionsCompactWidth || 68 + counterFallbackWidth,
			leadingWidth: leading ? measuredLeadingWidth : 0,
			simpleMode
		})
	);

	$effect(() => {
		const node = composerEl;
		if (!node) return;
		const measureWidth = (name: string) =>
			node.querySelector<HTMLElement>(`[data-composer-measure="${name}"]`)?.getBoundingClientRect()
				.width ?? 0;

		const measure = () => {
			containerWidth = node.getBoundingClientRect().width;
			measuredActionsFullWidth = measureWidth('actions-full');
			measuredActionsCompactWidth = measureWidth('actions-compact');
			measuredStatusFullWidth = measureWidth('status-full');
			measuredStatusCompactWidth = measureWidth('status-compact');
			measuredLeadingWidth = measureWidth('leading');
		};

		let frame: number | undefined;
		const scheduleMeasure = () => {
			if (frame !== undefined) return;
			frame = requestAnimationFrame(() => {
				frame = undefined;
				measure();
			});
		};

		measure();
		if (typeof ResizeObserver === 'undefined') return;
		const observer = new ResizeObserver(scheduleMeasure);
		observer.observe(node);
		for (const el of node.querySelectorAll<HTMLElement>('[data-composer-measure]')) {
			observer.observe(el);
		}
		return () => {
			if (frame !== undefined) cancelAnimationFrame(frame);
			observer.disconnect();
		};
	});

	$effect(() => {
		void value;
		void containerWidth;
		void layout.mode;
		const el = inputEl;
		if (!el) return;
		el.style.height = 'auto';
		const nextHeight = Math.min(el.scrollHeight, COMPOSER_TEXTAREA_MAX_HEIGHT_PX);
		if (nextHeight > 0) {
			el.style.height = `${nextHeight}px`;
		}
	});
</script>

<div
	bind:this={composerEl}
	data-chat-composer
	data-composer-layout={layout.mode}
	class="border-border focus-within:border-t-ring/80 bg-background relative shrink-0 border-t transition-colors duration-150"
>
	{@render popovers?.()}
	{#if header}
		<div data-chat-composer-header>
			{@render header()}
		</div>
	{/if}
	<form
		{onsubmit}
		aria-busy={sendPending}
		class="flex min-h-11 w-full items-stretch gap-2 pr-2.5 pl-3"
	>
		<div class="flex min-w-0 flex-1 items-start gap-2 py-3">
			{#if leading && layout.showLeading}
				<div data-chat-composer-leading class="flex h-5 shrink-0 items-center gap-0.5">
					{@render leading({ compact: layout.mode !== 'inline-full' })}
				</div>
			{/if}
			<textarea
				bind:this={inputEl}
				bind:value
				rows={1}
				data-chat-input
				{oninput}
				{onclick}
				{onkeyup}
				{onblur}
				{onkeydown}
				role={mentionAutocompleteEnabled ? 'combobox' : undefined}
				aria-label="Chat message"
				aria-autocomplete={mentionAutocompleteEnabled ? 'list' : undefined}
				aria-expanded={mentionAutocompleteEnabled ? mentionPickerVisible : undefined}
				aria-controls={mentionPickerVisible ? 'mention-suggestions' : undefined}
				maxlength={maxLength}
				class="placeholder:text-muted-foreground block max-h-[112px] min-w-0 flex-1 resize-none [scrollbar-width:none] overflow-y-auto bg-transparent p-0 text-sm leading-5 outline-hidden focus:ring-0 disabled:cursor-not-allowed disabled:opacity-50 [&::-webkit-scrollbar]:hidden"
				{placeholder}></textarea>
		</div>

		<div
			data-chat-composer-utility
			class={cn(
				'flex shrink-0',
				layout.statusPlacement === 'above-actions'
					? 'flex-col items-end justify-between gap-1.5 py-1.5'
					: 'flex-row items-end gap-2 py-1.5'
			)}
		>
			{#if statuses && hasStatuses}
				<div
					data-chat-composer-statuses
					data-status-density={layout.statusDensity}
					data-status-placement={layout.statusPlacement}
					class={cn(
						'flex flex-nowrap items-center justify-end gap-1',
						layout.statusPlacement === 'inline' && 'h-8'
					)}
				>
					{@render statuses({
						density: layout.statusDensity,
						placement: layout.statusPlacement
					})}
				</div>
			{/if}

			<div class="flex shrink-0 items-center justify-end gap-1">
				{#if showCounter}
					<span
						aria-live="polite"
						data-chat-counter
						class={cn(
							'shrink-0 px-1 text-xs tabular-nums',
							value.length >= maxLength ? 'text-destructive font-medium' : 'text-muted-foreground'
						)}
					>
						{value.length}/{maxLength}
					</span>
				{/if}

				<button
					type="button"
					data-chat-emote-trigger
					aria-label="Open emote picker"
					aria-pressed={emotePickerOpen}
					class={cn(
						'hover:bg-accent hover:text-foreground focus-visible:ring-ring inline-flex size-8 shrink-0 cursor-pointer items-center justify-center rounded-md outline-hidden transition-colors focus-visible:ring-2',
						emotePickerOpen ? 'bg-accent text-primary' : 'text-muted-foreground'
					)}
					onclick={ontoggleEmotePicker}
				>
					<Smile class="size-[18px]" aria-hidden="true" />
				</button>

				<button
					type="submit"
					data-chat-send
					aria-label="Send message"
					disabled={!canSend}
					class={cn(
						'focus-visible:ring-ring inline-flex h-8 shrink-0 items-center justify-center gap-1.5 rounded-md text-xs font-medium outline-hidden transition-colors focus-visible:ring-2',
						layout.sendCompact ? 'w-8 px-0' : 'px-2.5',
						canSend
							? 'bg-primary text-primary-foreground hover:bg-primary/90 cursor-pointer'
							: 'bg-secondary text-muted-foreground cursor-default opacity-75'
					)}
				>
					{#if !layout.sendCompact}
						<span>Send</span>
					{/if}
					<SendHorizontal class="size-3.5 shrink-0" aria-hidden="true" />
				</button>
			</div>
		</div>
	</form>

	<!-- Intrinsic measurements stay outside the form and independent of rendered density. -->
	<div
		class="pointer-events-none invisible absolute top-0 left-0 flex w-max items-center whitespace-nowrap"
		aria-hidden="true"
		inert
	>
		<div class="flex items-center gap-1" data-composer-measure="actions-full">
			{#if showCounter}
				<span class="px-1 text-xs tabular-nums">{value.length}/{maxLength}</span>
			{/if}
			<span class="inline-block size-8"></span>
			<span class="inline-flex h-8 items-center gap-1.5 px-2.5 text-xs font-medium">
				<span>Send</span>
				<span class="inline-block size-3.5"></span>
			</span>
		</div>
		<div class="flex items-center gap-1" data-composer-measure="actions-compact">
			{#if showCounter}
				<span class="px-1 text-xs tabular-nums">{value.length}/{maxLength}</span>
			{/if}
			<span class="inline-block size-8"></span>
			<span class="inline-block size-8"></span>
		</div>
		{#if leading}
			<div class="flex items-center gap-0.5" data-composer-measure="leading">
				{@render leading({ compact: false })}
			</div>
		{/if}
		{#if hasStatuses}
			<div class="flex items-center gap-1" data-composer-measure="status-full">
				{#if statusMeasureFull}
					{@render statusMeasureFull()}
				{:else if statuses}
					{@render statuses({ density: 'full', placement: 'inline' })}
				{/if}
			</div>
			<div class="flex items-center gap-1" data-composer-measure="status-compact">
				{#if statusMeasureCompact}
					{@render statusMeasureCompact()}
				{:else if statuses}
					{@render statuses({ density: 'compact', placement: 'inline' })}
				{/if}
			</div>
		{/if}
	</div>
</div>
