<script lang="ts">
	import type { Emote } from '#lib/bindings.ts';
	import { getChatTooltipHost } from '#lib/chat/tooltip-host.svelte.ts';
	import { Input } from '#lib/components/ui/input/index.ts';
	import { gridTemplateColumns, px } from '#lib/settings.ts';

	interface Props {
		emotes: Emote[];
		selectedIndex: number;
		onselect: (emote: Emote) => void;
		visible: boolean;
		showSearch?: boolean;
		searchQuery?: string;
		onSearchKeydown?: (e: KeyboardEvent) => void;
		columns?: number;
		maxHeightPx?: number;
		emoteSizePx?: number;
	}

	let {
		emotes,
		selectedIndex,
		onselect,
		visible,
		showSearch = false,
		searchQuery = $bindable(''),
		onSearchKeydown,
		columns = 8,
		maxHeightPx = 192,
		emoteSizePx = 28
	}: Props = $props();

	let itemRefs: HTMLButtonElement[] = $state([]);
	const tooltipHost = getChatTooltipHost();

	$effect(() => {
		if (visible && itemRefs[selectedIndex]) {
			itemRefs[selectedIndex].scrollIntoView({ block: 'nearest' });
		}
	});
</script>

{#if visible && (showSearch || emotes.length > 0)}
	<div
		data-emote-picker
		class="bg-popover absolute right-0 bottom-full left-0 z-50 overflow-y-auto rounded-lg border p-2 shadow-md"
		style="max-height: {px(maxHeightPx)};"
	>
		{#if showSearch}
			<Input
				bind:value={searchQuery}
				onkeydown={onSearchKeydown}
				placeholder="Search emotes..."
				class="mb-2 h-8"
				autofocus
			/>
		{/if}
		{#if emotes.length > 0}
			<div class="grid gap-1" style="grid-template-columns: {gridTemplateColumns(columns)};">
				{#each emotes as emote, i (`${emote.provider}:${emote.id}`)}
					<button
						bind:this={itemRefs[i]}
						data-chat-tooltip-trigger
						class="hover:bg-accent cursor-pointer rounded p-1 {i === selectedIndex
							? 'bg-accent'
							: ''}"
						onpointerenter={(event) =>
							tooltipHost?.handleTriggerPointerEnter(event, {
								kind: 'emote',
								emote,
								showTier: false
							})}
						onpointermove={(event) =>
							tooltipHost?.handleTriggerPointerMove(event, {
								kind: 'emote',
								emote,
								showTier: false
							})}
						onpointerleave={(event) => tooltipHost?.handleTriggerPointerLeave(event)}
						onpointerdown={(event) => tooltipHost?.handleTriggerPointerDown(event)}
						onfocus={(event) =>
							tooltipHost?.handleTriggerFocus(event, {
								kind: 'emote',
								emote,
								showTier: false
							})}
						onblur={(event) => tooltipHost?.handleTriggerBlur(event)}
						onmousedown={(event) => {
							if (!showSearch) event.preventDefault();
						}}
						onclick={(event) => {
							tooltipHost?.handleTriggerClick(event);
							onselect(emote);
						}}
						type="button"
					>
						<img
							class="inline max-w-none"
							style="height: {px(emoteSizePx)}; min-width: {px(emoteSizePx)};"
							src={emote.url}
							alt={emote.name}
						/>
					</button>
				{/each}
			</div>
		{:else}
			<div class="text-muted-foreground px-1 py-2 text-center text-sm">No emotes match</div>
		{/if}
	</div>
{/if}
