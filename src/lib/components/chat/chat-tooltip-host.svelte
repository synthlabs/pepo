<script lang="ts">
	import { onDestroy, type Snippet } from 'svelte';
	import * as Tooltip from '#lib/components/ui/tooltip/index.ts';
	import { ChatTooltipController, setChatTooltipHost } from '#lib/chat/tooltip-host.svelte.ts';
	import BadgeTooltip from './badge-tooltip.svelte';
	import EmoteTooltip from './+emote-tooltip.svelte';

	interface Props {
		delayDuration?: number;
		skipDelayDuration?: number;
		children: Snippet;
	}

	let { delayDuration = 200, skipDelayDuration = 300, children }: Props = $props();

	const uid = $props.id();
	const contentId = `chat-tooltip-${uid}`;
	const controller = setChatTooltipHost(
		new ChatTooltipController({
			contentId,
			getDelayDuration: () => delayDuration,
			getSkipDelayDuration: () => skipDelayDuration
		})
	);

	let contentRef = $state<HTMLElement | null>(null);

	$effect(() => {
		controller.setContentNode(contentRef);
	});

	onDestroy(() => {
		controller.dispose();
	});
</script>

{@render children()}

<Tooltip.Root
	open={controller.open}
	onOpenChange={(nextOpen) => {
		if (!nextOpen) controller.handleExternalClose();
	}}
	onOpenChangeComplete={(isOpen) => {
		if (!isOpen) controller.handleCloseComplete();
	}}
>
	<Tooltip.Content
		bind:ref={contentRef}
		id={contentId}
		role="tooltip"
		customAnchor={controller.anchor}
		class={controller.payload?.kind === 'badge'
			? 'flex max-w-[340px] items-center gap-2 p-2'
			: 'p-2'}
		onpointerenter={controller.handleContentPointerEnter}
		onpointerleave={controller.handleContentPointerLeave}
	>
		{#if controller.payload?.kind === 'badge'}
			<BadgeTooltip badgeRef={controller.payload.badgeRef} />
		{:else if controller.payload?.kind === 'emote'}
			<EmoteTooltip emote={controller.payload.emote} showTier={controller.payload.showTier} />
		{/if}
	</Tooltip.Content>
</Tooltip.Root>
