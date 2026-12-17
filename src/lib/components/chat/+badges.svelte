<script lang="ts">
	import type { BadgeRef } from '#lib/bindings.ts';
	import Badge from '#lib/components/chat/+badge.svelte';

	interface Props {
		badges: BadgeRef[];
		sizePx?: number;
	}

	let { badges, sizePx = 20 }: Props = $props();
</script>

<span class="inline-flex items-center gap-1 align-middle whitespace-nowrap">
	{#each badges as badge (`${badge.set_id}:${badge.id}`)}
		<Badge badge_ref={badge} {sizePx} />
	{/each}
</span>
