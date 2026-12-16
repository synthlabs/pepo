<script lang="ts">
	import { cubicOut } from 'svelte/easing';
	import ArrowDown from '@lucide/svelte/icons/arrow-down';
	import type { ChatNoticeItem, ChatNoticePauseReason } from '$lib/chat/notices.svelte';
	import ChatNoticePill from '$lib/components/chat/chat-notice-pill.svelte';
	import { Button } from '$lib/components/ui/button';
	import { reducedMotion } from '$lib/motion.svelte';
	import { cn } from '$lib/utils';

	const NARROW_DOCK_WIDTH_PX = 480;
	const DOCK_GAP_PX = 6;

	type DockEntry =
		{ id: 'jump-to-bottom'; kind: 'jump' } | { id: string; kind: 'notice'; notice: ChatNoticeItem };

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

	let dockEl = $state<HTMLDivElement>();
	let dockWidth = $state(0);
	let isNarrow = $derived(dockWidth > 0 && dockWidth < NARROW_DOCK_WIDTH_PX);
	let hasNotices = $derived(notices.length > 0);
	let effectiveCompactJump = $derived(compactJumpButton || isNarrow || hasNotices);

	$effect(() => {
		const element = dockEl;
		if (!element) {
			dockWidth = 0;
			return;
		}
		dockWidth = element.clientWidth;
		if (typeof ResizeObserver === 'undefined') return;
		const observer = new ResizeObserver(() => {
			dockWidth = element.clientWidth;
		});
		observer.observe(element);
		return () => observer.disconnect();
	});

	let jumpToBottomText = $derived(
		effectiveCompactJump
			? unreadMessageCount > 0
				? `${unreadMessageCount} new`
				: 'Jump to bottom'
			: unreadMessageCount > 0
				? `chat paused: ${unreadMessageCount} new message${unreadMessageCount === 1 ? '' : 's'}`
				: 'chat paused'
	);

	let jumpToBottomLabel = $derived(
		unreadMessageCount > 0
			? `Jump to ${unreadMessageCount} new message${unreadMessageCount === 1 ? '' : 's'} below`
			: 'Jump to more messages below'
	);

	// Notices lead so they sit on the left (closer to composer focus) when wide,
	// and stay on the bottom row (closest to composer) under flex-wrap-reverse when narrow.
	let dockEntries = $derived<DockEntry[]>([
		...notices.map((notice) => ({ id: notice.id, kind: 'notice' as const, notice })),
		...(showJumpToBottom ? [{ id: 'jump-to-bottom' as const, kind: 'jump' as const }] : [])
	]);

	function dockReveal(node: Element, params: { kind: DockEntry['kind']; duration: number }) {
		const { kind, duration } = params;
		const rect = node.getBoundingClientRect();
		const fullWidth = rect.width;
		const fullHeight = rect.height;
		if (duration === 0 || fullWidth <= 0 || fullHeight <= 0) {
			return { duration: 0 };
		}

		const parentRect = dockEl?.getBoundingClientRect();
		const hasSibling = (dockEl?.children.length ?? 0) > 1;
		const isStacked = Boolean(hasSibling && parentRect && parentRect.height > fullHeight * 1.5);

		if (isStacked) {
			const gapProp = kind === 'notice' ? 'margin-top' : 'margin-bottom';
			return {
				duration,
				easing: cubicOut,
				css: (t: number, u: number) =>
					`height: ${(fullHeight * t).toFixed(2)}px; ${gapProp}: ${(-DOCK_GAP_PX * u).toFixed(2)}px; transform: translate3d(0, ${(8 * u).toFixed(2)}px, 0); opacity: ${t.toFixed(3)}; overflow: hidden;`
			};
		}

		if (!hasSibling) {
			const startWidth = Math.min(fullHeight, fullWidth);
			return {
				duration,
				easing: cubicOut,
				css: (t: number) => {
					const width = startWidth + (fullWidth - startWidth) * t;
					const opacity = Math.min(1, t * 2.5);
					return `width: ${width.toFixed(2)}px; opacity: ${opacity.toFixed(3)}; overflow: hidden;`;
				}
			};
		}

		const growsLeft = kind === 'notice' && Boolean(node.nextElementSibling);
		const align = growsLeft ? 'flex-end' : 'flex-start';
		const gapProp = growsLeft ? 'margin-right' : 'margin-left';
		return {
			duration,
			easing: cubicOut,
			css: (t: number, u: number) => {
				const width = fullWidth * t;
				const opacity = Math.min(1, t * 3.2);
				return `width: ${width.toFixed(2)}px; ${gapProp}: ${(-DOCK_GAP_PX * u).toFixed(2)}px; justify-content: ${align}; opacity: ${opacity.toFixed(3)}; overflow: hidden;`;
			}
		};
	}
</script>

<div
	bind:this={dockEl}
	data-chat-bottom-dock
	data-chat-bottom-dock-compact={effectiveCompactJump ? 'true' : undefined}
	class="pointer-events-none absolute inset-x-2 bottom-2 z-10 flex flex-wrap-reverse items-center justify-center gap-1.5"
>
	{#each dockEntries as entry (entry.id)}
		<div
			data-chat-dock-item={entry.kind}
			in:dockReveal={{ kind: entry.kind, duration: reducedMotion.active ? 0 : 180 }}
			out:dockReveal={{ kind: entry.kind, duration: reducedMotion.active ? 0 : 140 }}
			class="flex max-w-full justify-center"
		>
			{#if entry.kind === 'jump'}
				<Button
					variant="outline"
					size="sm"
					class={cn(
						'bg-background/90 text-muted-foreground hover:text-foreground pointer-events-auto h-7 max-w-full overflow-hidden rounded-full text-xs tabular-nums shadow-sm backdrop-blur-sm',
						effectiveCompactJump ? 'px-3' : 'w-56 pr-4 pl-3'
					)}
					aria-label={jumpToBottomLabel}
					onclick={onJumpToBottom}
				>
					<ArrowDown />
					{jumpToBottomText}
				</Button>
			{:else}
				<ChatNoticePill
					notice={entry.notice}
					ondismiss={onDismissNotice}
					onpause={onPauseNotice}
					onresume={onResumeNotice}
				/>
			{/if}
		</div>
	{/each}
</div>
