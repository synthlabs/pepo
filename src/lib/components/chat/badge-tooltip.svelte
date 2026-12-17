<script lang="ts">
	import type { BadgeRef } from '#lib/bindings.ts';
	import { badgeTooltipContent } from '#lib/chat/badge-tooltip.ts';
	import BadgeImage from './badge-image.svelte';

	interface Props {
		badgeRef: BadgeRef;
	}

	let { badgeRef }: Props = $props();

	const tooltipContent = $derived(badgeTooltipContent(badgeRef));
</script>

<div class="flex h-10 w-10 shrink-0 items-center justify-center">
	<BadgeImage badge_ref={badgeRef} sizePx={40} />
</div>
<div class="max-w-[280px] min-w-0 p-1 text-left whitespace-normal">
	<strong class="block leading-snug wrap-anywhere">{tooltipContent.name}</strong>
	{#if tooltipContent.description}
		<span class="text-muted-foreground mt-1 block text-sm leading-snug wrap-anywhere">
			{tooltipContent.description}
		</span>
	{/if}
	{#if tooltipContent.detail}
		<span class="text-muted-foreground mt-1 block text-xs leading-snug wrap-anywhere">
			{tooltipContent.detail}
		</span>
	{/if}
</div>
