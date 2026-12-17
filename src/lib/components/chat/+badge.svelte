<script lang="ts">
	import type { BadgeRef } from '#lib/bindings.ts';
	import { getChatTooltipHost } from '#lib/chat/tooltip-host.svelte.ts';
	import BadgeImage from './badge-image.svelte';

	interface Props {
		badge_ref: BadgeRef;
		sizePx?: number;
	}

	let { badge_ref, sizePx = 20 }: Props = $props();
	const tooltipHost = getChatTooltipHost();
</script>

<button
	type="button"
	data-chat-tooltip-trigger
	onpointerenter={(event) =>
		tooltipHost?.handleTriggerPointerEnter(event, { kind: 'badge', badgeRef: badge_ref })}
	onpointermove={(event) =>
		tooltipHost?.handleTriggerPointerMove(event, { kind: 'badge', badgeRef: badge_ref })}
	onpointerleave={(event) => tooltipHost?.handleTriggerPointerLeave(event)}
	onpointerdown={(event) => tooltipHost?.handleTriggerPointerDown(event)}
	onfocus={(event) =>
		tooltipHost?.handleTriggerFocus(event, { kind: 'badge', badgeRef: badge_ref })}
	onblur={(event) => tooltipHost?.handleTriggerBlur(event)}
	onclick={(event) => tooltipHost?.handleTriggerClick(event)}
>
	<BadgeImage {badge_ref} {sizePx} />
</button>
