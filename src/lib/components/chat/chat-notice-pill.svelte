<script lang="ts">
	import { mergeProps } from 'bits-ui';
	import CircleAlert from '@lucide/svelte/icons/circle-alert';
	import Clock from '@lucide/svelte/icons/clock';
	import Info from '@lucide/svelte/icons/info';
	import X from '@lucide/svelte/icons/x';
	import type { ChatNoticeItem, ChatNoticePauseReason } from '$lib/chat/notices.svelte';
	import * as Tooltip from '$lib/components/ui/tooltip';
	import { cn } from '$lib/utils';

	let {
		notice,
		ondismiss,
		onpause,
		onresume
	}: {
		notice: ChatNoticeItem;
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

	const toneContainerClass = $derived(
		notice.tone === 'error'
			? 'border-red-500/20 dark:border-red-400/18'
			: notice.tone === 'cooldown'
				? 'border-amber-500/22 dark:border-amber-400/18'
				: 'border-input'
	);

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

{#snippet pillBody(triggerProps: Record<string, unknown> = {})}
	<div
		{...mergeProps(triggerProps, {
			onpointerenter: handlePointerEnter,
			onpointerleave: handlePointerLeave,
			onfocusin: handleFocusIn,
			onfocusout: handleFocusOut
		})}
		role={notice.tone === 'cooldown' ? 'status' : 'alert'}
		data-chat-input-error
		data-chat-input-tone={notice.tone}
		data-chat-notice-key={notice.key}
		data-chat-notice-truncated={isTruncated ? 'true' : undefined}
		class={cn(
			'bg-background/90 text-foreground focus-visible:ring-ring focus-visible:ring-offset-background pointer-events-auto inline-flex h-7 max-w-[min(28rem,100%)] items-center gap-1.5 overflow-hidden rounded-full border py-0 text-xs leading-4 shadow-sm outline-hidden backdrop-blur-sm focus-visible:ring-2 focus-visible:ring-offset-2',
			notice.dismissible ? 'pr-1.5 pl-2.5' : 'px-3',
			toneContainerClass
		)}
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
		{#if notice.dismissible}
			<button
				type="button"
				aria-label="Dismiss notice"
				data-chat-notice-dismiss
				class="text-muted-foreground hover:bg-accent hover:text-foreground focus-visible:ring-ring inline-flex size-5 shrink-0 cursor-pointer items-center justify-center rounded-full outline-hidden transition-colors focus-visible:ring-2"
				onmousedown={(event) => event.preventDefault()}
				onclick={() => ondismiss?.(notice.id)}
			>
				<X class="size-3.5" strokeWidth={1.75} aria-hidden="true" />
			</button>
		{/if}
	</div>
{/snippet}

<Tooltip.Provider delayDuration={200}>
	<Tooltip.Root disabled={!isTruncated}>
		<Tooltip.Trigger disabled={!isTruncated}>
			{#snippet child({ props })}
				{@render pillBody(isTruncated ? props : {})}
			{/snippet}
		</Tooltip.Trigger>
		{#if isTruncated}
			<Tooltip.Content
				side="top"
				sideOffset={6}
				data-chat-notice-tooltip
				class="max-w-[min(24rem,calc(100vw-2rem))] text-xs leading-5 wrap-anywhere whitespace-pre-wrap"
			>
				{notice.message}
			</Tooltip.Content>
		{/if}
	</Tooltip.Root>
</Tooltip.Provider>
