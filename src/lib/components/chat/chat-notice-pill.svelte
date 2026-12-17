<script lang="ts">
	import CircleAlert from '@lucide/svelte/icons/circle-alert';
	import Clock from '@lucide/svelte/icons/clock';
	import Info from '@lucide/svelte/icons/info';
	import type { ChatNoticeItem, ChatNoticePauseReason } from '#lib/chat/notices.svelte.ts';
	import ChatDockPill from '#lib/components/chat/chat-dock-pill.svelte';
	import { cn } from '#lib/utils.ts';

	let {
		notice,
		tooltipSide,
		ondismiss,
		onpause,
		onresume
	}: {
		notice: ChatNoticeItem;
		tooltipSide?: 'top' | 'bottom';
		ondismiss?: (id: string) => void;
		onpause?: (id: string, reason: ChatNoticePauseReason) => void;
		onresume?: (id: string, reason: ChatNoticePauseReason) => void;
	} = $props();

	let textEl = $state<HTMLSpanElement>();
	let isTruncated = $state(false);

	const measureTruncation = () => {
		if (!textEl) {
			isTruncated = notice.message.includes('\n');
			return;
		}
		isTruncated = textEl.scrollWidth > textEl.clientWidth + 1 || notice.message.includes('\n');
	};

	$effect(() => {
		void notice.message;
		const element = textEl;
		measureTruncation();
		if (!element || typeof ResizeObserver === 'undefined') return;
		const observer = new ResizeObserver(measureTruncation);
		observer.observe(element);
		return () => observer.disconnect();
	});

	const toneIconClass = $derived(
		notice.tone === 'error'
			? 'text-red-600/85 dark:text-red-400/80'
			: notice.tone === 'cooldown'
				? 'text-amber-600/85 dark:text-amber-400/80'
				: 'text-muted-foreground'
	);

	const handlePointerEnter = () => onpause?.(notice.id, 'hover');
	const handlePointerLeave = () => onresume?.(notice.id, 'hover');
	const handleFocusIn = () => onpause?.(notice.id, 'focus');
	const handleFocusOut = (event: FocusEvent) => {
		const target = event.currentTarget as HTMLElement | null;
		if (!target?.contains(event.relatedTarget as Node | null)) {
			onresume?.(notice.id, 'focus');
		}
	};
</script>

<ChatDockPill
	tone={notice.tone}
	shape="pill"
	dismissible={notice.dismissible}
	dismissLabel="Dismiss notice"
	dismissAttrs={{ 'data-chat-notice-dismiss': '' }}
	ondismiss={() => ondismiss?.(notice.id)}
	tooltip={notice.message}
	tooltipEnabled={isTruncated}
	{tooltipSide}
	tooltipAttrs={{ 'data-chat-notice-tooltip': '' }}
	role={notice.tone === 'cooldown' ? 'status' : 'alert'}
	data-chat-input-error=""
	data-chat-input-tone={notice.tone}
	data-chat-notice-key={notice.key}
	data-chat-notice-truncated={isTruncated ? 'true' : undefined}
	onpointerenter={handlePointerEnter}
	onpointerleave={handlePointerLeave}
	onfocusin={handleFocusIn}
	onfocusout={handleFocusOut}
	class="max-w-[min(28rem,100%)]"
>
	{#if notice.tone === 'cooldown'}
		<Clock class={cn('size-3.5 shrink-0', toneIconClass)} aria-hidden="true" />
	{:else if notice.tone === 'info'}
		<Info class={cn('size-3.5 shrink-0', toneIconClass)} aria-hidden="true" />
	{:else}
		<CircleAlert class={cn('size-3.5 shrink-0', toneIconClass)} aria-hidden="true" />
	{/if}
	<span
		bind:this={textEl}
		data-chat-notice-message
		class={cn(
			'min-w-0 -translate-y-[0.5px] truncate py-0.5 leading-none',
			notice.countdown && 'tabular-nums'
		)}
	>
		{notice.message}
	</span>
</ChatDockPill>
