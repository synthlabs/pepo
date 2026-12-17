<script lang="ts">
	import type { ChatNoticeItem, ChatNoticePauseReason } from '#lib/chat/notices.svelte.ts';
	import type { PillDockItem } from '#lib/chat/pill-dock.ts';
	import ChatJumpPill from '#lib/components/chat/chat-jump-pill.svelte';
	import ChatNoticePill from '#lib/components/chat/chat-notice-pill.svelte';
	import ChatPillDock from '#lib/components/chat/chat-pill-dock.svelte';

	const NOTICE_PRIORITY = 100;
	const JUMP_PRIORITY = 50;

	type BottomDockItem =
		| (PillDockItem & { id: 'jump-to-bottom'; kind: 'jump' })
		| (PillDockItem & { id: string; kind: 'notice'; notice: ChatNoticeItem });

	let {
		showJumpToBottom,
		unreadMessageCount,
		compactJumpButton = false,
		onJumpToBottom,
		notices = [],
		onDismissNotice,
		onPauseNotice,
		onResumeNotice
	}: {
		showJumpToBottom: boolean;
		unreadMessageCount: number;
		compactJumpButton?: boolean;
		onJumpToBottom: () => void;
		notices?: readonly ChatNoticeItem[];
		onDismissNotice?: (id: string) => void;
		onPauseNotice?: (id: string, reason: ChatNoticePauseReason) => void;
		onResumeNotice?: (id: string, reason: ChatNoticePauseReason) => void;
	} = $props();

	let dockItems = $derived<BottomDockItem[]>([
		...notices.map((notice) => ({
			id: notice.id,
			kind: 'notice' as const,
			priority: NOTICE_PRIORITY,
			notice
		})),
		...(showJumpToBottom
			? [
					{
						id: 'jump-to-bottom' as const,
						kind: 'jump' as const,
						priority: JUMP_PRIORITY,
						supportedStates: ['compact'] as const,
						compactOn: ['narrow', 'siblings', 'overflow', 'expanded-sibling'] as const,
						minDensity: compactJumpButton ? ('compact' as const) : undefined
					}
				]
			: [])
	]);
</script>

<ChatPillDock edge="bottom" items={dockItems}>
	{#snippet pill(ctx)}
		{#if ctx.item.kind === 'jump'}
			<ChatJumpPill state={ctx.state} {unreadMessageCount} onclick={onJumpToBottom} />
		{:else}
			<ChatNoticePill
				notice={ctx.item.notice}
				tooltipSide={ctx.tooltipSide}
				ondismiss={onDismissNotice}
				onpause={onPauseNotice}
				onresume={onResumeNotice}
			/>
		{/if}
	{/snippet}
</ChatPillDock>
