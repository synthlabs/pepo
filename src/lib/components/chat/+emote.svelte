<script lang="ts">
	import type { Emote } from '#lib/bindings.ts';
	import { getChatTooltipHost } from '#lib/chat/tooltip-host.svelte.ts';

	interface Props {
		emote: Emote;
		sizePx?: number;
	}

	let { emote, sizePx = 28 }: Props = $props();
	const tooltipHost = getChatTooltipHost();
</script>

<button
	type="button"
	data-chat-tooltip-trigger
	class="inline-block cursor-default border-0 bg-transparent p-0 align-middle leading-none select-text"
	onpointerenter={(event) =>
		tooltipHost?.handleTriggerPointerEnter(event, { kind: 'emote', emote })}
	onpointermove={(event) => tooltipHost?.handleTriggerPointerMove(event, { kind: 'emote', emote })}
	onpointerleave={(event) => tooltipHost?.handleTriggerPointerLeave(event)}
	onpointerdown={(event) => tooltipHost?.handleTriggerPointerDown(event)}
	onfocus={(event) => tooltipHost?.handleTriggerFocus(event, { kind: 'emote', emote })}
	onblur={(event) => tooltipHost?.handleTriggerBlur(event)}
	onclick={(event) => tooltipHost?.handleTriggerClick(event)}
>
	<img
		class="block max-w-none"
		style="height: {sizePx}px; min-width: {sizePx}px;"
		src={emote.url}
		alt={emote.name}
	/>
</button>
