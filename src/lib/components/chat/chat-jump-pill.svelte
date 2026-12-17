<script lang="ts">
	import ArrowDown from '@lucide/svelte/icons/arrow-down';
	import type { PillDockVisibleState } from '#lib/chat/pill-dock.ts';
	import ChatDockPill from '#lib/components/chat/chat-dock-pill.svelte';
	import { cn } from '#lib/utils.ts';

	let {
		state: pillState,
		unreadMessageCount,
		onclick
	}: {
		state: PillDockVisibleState;
		unreadMessageCount: number;
		onclick: () => void;
	} = $props();

	let isCompact = $derived(pillState === 'compact');

	let labelText = $derived(
		isCompact
			? unreadMessageCount > 0
				? `${unreadMessageCount} new`
				: 'Jump to bottom'
			: unreadMessageCount > 0
				? `chat paused: ${unreadMessageCount} new message${unreadMessageCount === 1 ? '' : 's'}`
				: 'chat paused'
	);

	let ariaLabel = $derived(
		unreadMessageCount > 0
			? `Jump to ${unreadMessageCount} new message${unreadMessageCount === 1 ? '' : 's'} below`
			: 'Jump to more messages below'
	);
</script>

<ChatDockPill
	state={pillState}
	tone="neutral"
	shape="pill"
	aria-label={ariaLabel}
	{onclick}
	class={cn(
		'text-muted-foreground hover:text-foreground justify-center gap-2 font-medium whitespace-nowrap tabular-nums [&_svg]:pointer-events-none [&_svg]:size-4 [&_svg]:shrink-0',
		isCompact ? 'px-3' : 'w-56 pr-4 pl-3'
	)}
>
	<ArrowDown />
	{labelText}
</ChatDockPill>
