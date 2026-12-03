<script lang="ts">
	import type { Snippet } from 'svelte';
	import { onDestroy, onMount, tick, untrack } from 'svelte';
	import { fade, slide } from 'svelte/transition';
	import { quadInOut } from 'svelte/easing';
	import { SvelteMap, SvelteSet } from 'svelte/reactivity';
	import ArrowDown from '@lucide/svelte/icons/arrow-down';
	import type {
		ChannelMessage,
		ChannelMessageTranslationUpdate,
		ChatSettings,
		ChatTimelineEntry,
		ChatTranslationLayout,
		EmoteSettings,
		FeedFrame
	} from '$lib/bindings';
	import Badges from '$lib/components/chat/+badges.svelte';
	import Translation from '$lib/components/chat/+translation.svelte';
	import HistoryDivider from '$lib/components/chat/history-divider.svelte';
	import MessageFragments from '$lib/components/chat/message-fragments.svelte';
	import SystemMessageRow from '$lib/components/chat/system-message.svelte';
	import Username from '$lib/components/chat/username.svelte';
	import { Button } from '$lib/components/ui/button';
	import { showDividerAfter, type HistoryBoundary } from '$lib/chat/history-boundary';
	import { measureHistoryOriginSpacer } from '$lib/chat/history-origin';
	import { MessageHistoryScheduler } from '$lib/chat/message-history';
	import {
		chatBadgePlaceholderWidth,
		translationHasBadgePlaceholder,
		translationHasTimestampPlaceholder
	} from '$lib/chat/message-layout';
	import { ChatScrollController } from '$lib/chat/scroll-controller';
	import {
		applyTranslationUpdate,
		attachPendingTranslation,
		HistoryTranslationBuffer,
		isRowOutsideViewport,
		type PendingTranslations
	} from '$lib/chat/translation';
	import { formatUsername, type UsernameActivation } from '$lib/chat/username';
	import { userDirectory } from '$lib/chat/users.svelte';
	import { formatTimestamp } from '$lib/settings';
	import { cn } from '$lib/utils';

	const CHAT_MESSAGE_SELECTOR = '[data-chat-message-index]';

	let {
		chatSettings,
		emoteSettings,
		translationLayout,
		onactivate,
		showAuthor = true,
		showBadges = true,
		showHistoryDivider = true,
		alternateByPosition = false,
		centerSystemMessages,
		ignoreUnknownTranslations = false,
		compactJumpButton = false,
		hideScrollbar = false,
		ariaLabel = 'Chat messages',
		empty,
		onContentChange
	}: {
		chatSettings: ChatSettings;
		emoteSettings: EmoteSettings;
		translationLayout: ChatTranslationLayout;
		onactivate?: (target: UsernameActivation) => void;
		showAuthor?: boolean;
		showBadges?: boolean;
		showHistoryDivider?: boolean;
		alternateByPosition?: boolean;
		centerSystemMessages?: boolean;
		ignoreUnknownTranslations?: boolean;
		compactJumpButton?: boolean;
		hideScrollbar?: boolean;
		ariaLabel?: string;
		empty?: Snippet;
		onContentChange?: (count: number) => void;
	} = $props();

	let chatDIV = $state<HTMLDivElement>();
	let messageListDIV = $state<HTMLDivElement>();
	let historySpacerDIV = $state<HTMLDivElement>();
	let historySpacerHeight = $state(0);
	let autoScrollPinned = $state(true);
	let unreadMessageCount = $state(0);
	let showJumpToBottom = $derived(!autoScrollPinned);
	let jumpToBottomText = $derived(
		compactJumpButton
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
	let historyBoundary: HistoryBoundary | null = $state(null);
	let initialHistoryLoaded = false;
	let msgs: ChatTimelineEntry[] = $state([]);
	let timestampLocale = $derived(chatSettings.timestamp_locale);
	let timestampStyle = $derived(chatSettings.timestamp_style);
	let effectiveSystemCentered = $derived(
		centerSystemMessages ?? chatSettings.center_system_messages
	);
	let effectiveTranslationLayout = $derived<ChatTranslationLayout>(
		!showAuthor && translationLayout === 'message_text' ? 'language_tag' : translationLayout
	);

	const pendingTranslations: PendingTranslations = new SvelteMap();
	const historyTranslations = new HistoryTranslationBuffer();
	let historyTranslationObserver: IntersectionObserver | undefined;
	const observedHistoryRows = new SvelteSet<HTMLElement>();
	let historyTranslationRenderQueued = false;
	let historyTranslationFrame: number | undefined;
	let historyTranslationTimer: ReturnType<typeof setTimeout> | undefined;
	let destroyed = false;

	const messageHistory = new MessageHistoryScheduler<ChatTimelineEntry>({
		getState: () => ({
			...chatSettings,
			paused: !autoScrollPinned,
			interacting: scrollController.interacting,
			message_count: msgs.length
		}),
		append: (messages) => appendMessages(messages),
		trim: (count) => trimMessageHistory(count)
	});

	const scrollController = new ChatScrollController({
		messageSelector: CHAT_MESSAGE_SELECTOR,
		afterRender: tick,
		getThresholdPx: () => chatSettings.autoscroll_threshold_px,
		onPinnedChange: (pinned) => {
			autoScrollPinned = pinned;
		},
		onClearUnread: () => {
			unreadMessageCount = 0;
		},
		onHistoryUpdate: () => {
			messageHistory.update();
			scheduleHistoryTranslations();
		},
		onResume: () => {
			messageHistory.resume();
			scheduleHistoryTranslations();
		}
	});

	const usernameLayout = $derived(
		[
			chatSettings.show_login_for_different_display_name,
			chatSettings.use_display_names_in_mentions,
			chatSettings.bold_mentions,
			userDirectory.revision
		].join(':')
	);
	$effect.pre(() => {
		void usernameLayout;
		untrack(() => {
			if (scrollController.beforeContentChange('username')) scrollController.afterContentChange();
		});
	});

	onMount(() => {
		scrollController.attach(chatDIV, messageListDIV);
		if (typeof IntersectionObserver !== 'undefined') {
			historyTranslationObserver = new IntersectionObserver(scheduleHistoryTranslations, {
				root: chatDIV
			});
		}
	});

	onDestroy(() => {
		destroyed = true;
		if (historyTranslationFrame !== undefined) cancelAnimationFrame(historyTranslationFrame);
		clearTimeout(historyTranslationTimer);
		historyTranslationObserver?.disconnect();
		observedHistoryRows.clear();
		historyTranslations.clear();
		messageHistory.dispose();
		scrollController.dispose();
	});

	$effect(() => {
		messageHistory.update();
	});

	export function applyFrame(frame: FeedFrame): void {
		switch (frame.event.type) {
			case 'snapshot':
			case 'reset': {
				messageHistory.reset();
				pendingTranslations.clear();
				if (!initialHistoryLoaded) {
					historyBoundary = { cursor: frame.cursor, hasHistory: frame.event.messages.length > 0 };
					initialHistoryLoaded = true;
				}
				const wasPinned = scrollController.beforeReset();
				msgs = historyTranslations.reset(msgs, frame.event.messages, frame.cursor);
				scrollController.afterReset(wasPinned);
				scheduleHistoryTranslations();
				onContentChange?.(msgs.length);
				break;
			}
			case 'message':
				addMessage(frame.event.message);
				break;
			case 'translation':
				applyTranslation(frame.event.update);
				break;
		}
	}

	export function clear(): void {
		messageHistory.reset();
		pendingTranslations.clear();
		historyTranslations.clear();
		historyBoundary = null;
		initialHistoryLoaded = false;
		unreadMessageCount = 0;
		historySpacerHeight = 0;
		msgs = [];
		scrollController.resumeToBottom();
		onContentChange?.(0);
	}

	export function measureContentHeight(): number {
		return Math.ceil(messageListDIV?.scrollHeight ?? 0);
	}

	const addMessage = (message: ChatTimelineEntry) => {
		if (!autoScrollPinned || scrollController.interacting) unreadMessageCount += 1;
		messageHistory.enqueue(message);
	};

	const appendMessages = (messages: ChatTimelineEntry[]) => {
		const shouldRestore = scrollController.beforeContentChange('append');

		msgs.push(...messages.map((message) => attachPendingTranslation(message, pendingTranslations)));

		if (shouldRestore) scrollController.afterContentChange();
		scheduleHistoryTranslations();
		onContentChange?.(msgs.length);
	};

	const trimMessageHistory = (count: number) => {
		const shouldRestore = scrollController.beforeContentChange('trim');
		historySpacerHeight = measureHistoryOriginSpacer(
			historySpacerDIV,
			messageListDIV?.querySelectorAll<HTMLElement>(CHAT_MESSAGE_SELECTOR) ?? [],
			new Set(msgs.slice(0, count).map((message) => String(message.index))),
			window.devicePixelRatio
		);
		msgs.splice(0, count);
		historyTranslations.retain(msgs);
		if (shouldRestore) scrollController.afterContentChange();
		scheduleHistoryTranslations();
		onContentChange?.(msgs.length);
	};

	const applyTranslation = (update: ChannelMessageTranslationUpdate) => {
		const message = msgs.find(
			(entry) => entry.kind === 'chat' && entry.message_id === update.message_id
		);
		if (!message && ignoreUnknownTranslations) return;
		if (message?.kind === 'chat' && historyTranslations.isHistorical(message)) {
			historyTranslations.defer(message, update.translation);
			scheduleHistoryTranslations();
			return;
		}
		const result = applyTranslationUpdate(msgs, update, pendingTranslations);
		if (!result.changed) return;

		const shouldRestore = scrollController.beforeContentChange('translation');

		msgs = result.messages;
		if (shouldRestore) scrollController.afterContentChange();
		onContentChange?.(msgs.length);
	};

	const observeHistoryTranslations = (rows: HTMLElement[]) => {
		const pendingIndexes = new Set(
			msgs
				.filter((message) => message.kind === 'chat' && historyTranslations.has(message.message_id))
				.map((message) => String(message.index))
		);
		const pendingRows = new Set(
			rows.filter((row) => pendingIndexes.has(row.dataset.chatMessageIndex ?? ''))
		);
		for (const row of observedHistoryRows) {
			if (pendingRows.has(row)) continue;
			historyTranslationObserver?.unobserve(row);
			observedHistoryRows.delete(row);
		}
		for (const row of pendingRows) {
			if (observedHistoryRows.has(row)) continue;
			historyTranslationObserver?.observe(row);
			observedHistoryRows.add(row);
		}
		return pendingRows;
	};

	const flushHistoryTranslations = () => {
		historyTranslationTimer = undefined;
		if (destroyed || !chatDIV || !messageListDIV) return;
		const rows = [...messageListDIV.querySelectorAll<HTMLElement>(CHAT_MESSAGE_SELECTOR)];
		const pendingRows = observeHistoryTranslations(rows);
		if (scrollController.interacting) return;

		const viewport = chatDIV.getBoundingClientRect();
		const offscreen = new Set(
			[...pendingRows]
				.filter((row) => isRowOutsideViewport(row.getBoundingClientRect(), viewport))
				.map((row) => row.dataset.chatMessageIndex)
		);
		const result = historyTranslations.flush(msgs, (message) =>
			offscreen.has(String(message.index))
		);
		if (result.changed) {
			const shouldRestore = scrollController.beforeContentChange('translation');
			msgs = result.messages;
			if (shouldRestore) scrollController.afterContentChange();
			onContentChange?.(msgs.length);
		}
		observeHistoryTranslations(rows);
	};

	const scheduleHistoryTranslations = () => {
		if (destroyed) return;
		if (historyTranslations.size === 0) {
			historyTranslationObserver?.disconnect();
			observedHistoryRows.clear();
			return;
		}
		if (
			historyTranslationRenderQueued ||
			historyTranslationFrame !== undefined ||
			historyTranslationTimer !== undefined
		)
			return;
		historyTranslationRenderQueued = true;
		void tick().then(() => {
			historyTranslationRenderQueued = false;
			if (destroyed) return;
			historyTranslationFrame = requestAnimationFrame(() => {
				historyTranslationFrame = undefined;
				// Read settled geometry, then let scroll restoration precede the next paint.
				historyTranslationTimer = setTimeout(flushHistoryTranslations, 0);
			});
		});
	};

	const handleChatScroll = () => {
		scrollController.refreshScrollState();
		scheduleHistoryTranslations();
	};

	const jumpToBottom = () => {
		if (!chatDIV) return;

		scrollController.resumeToBottom();
	};
</script>

{#snippet timestampCell(msg: Pick<ChannelMessage, 'ts'>, invisible = false, system = false)}
	{@const timestamp = msg.ts}
	{#if chatSettings.show_timestamps}
		<!-- Keep distinct formatter inputs observable when their text matches. -->
		{@const formattedTimestamp = {
			text: formatTimestamp(timestamp, timestampLocale, timestampStyle)
		}}
		<span
			aria-hidden={invisible ? 'true' : undefined}
			class={cn(
				'text-xs whitespace-nowrap',
				system ? 'text-inherit' : 'text-gray-500',
				invisible && 'pointer-events-none invisible'
			)}
		>
			{formattedTimestamp.text}
		</span>
	{/if}
{/snippet}

{#snippet badgeCell(msg: ChannelMessage, invisible = false)}
	{#if showBadges && chatSettings.show_badges}
		{#if invisible}
			<span
				aria-hidden="true"
				class="pointer-events-none invisible inline-block"
				style="width: {chatBadgePlaceholderWidth(msg.badges.length, emoteSettings.inline_badge_px)}"
			></span>
		{:else}
			<Badges badges={msg.badges} sizePx={emoteSettings.inline_badge_px} />
		{/if}
	{/if}
{/snippet}

{#snippet translationPrefix(msg: ChannelMessage, layout: ChatTranslationLayout)}
	{#if translationHasTimestampPlaceholder(layout)}
		{@render timestampCell(msg, true)}
		{#if chatSettings.show_timestamps}
			<span aria-hidden="true"> </span>
		{/if}
	{/if}
	{#if showBadges && translationHasBadgePlaceholder(layout)}
		{@render badgeCell(msg, true)}
		{#if chatSettings.show_badges && msg.badges.length > 0}
			<span aria-hidden="true"> </span>
		{/if}
	{/if}
{/snippet}

<div
	class={cn(
		'h-full overflow-x-hidden [overflow-anchor:none]',
		hideScrollbar ? 'overflow-y-hidden' : 'overflow-y-auto'
	)}
	aria-label={ariaLabel}
	bind:this={chatDIV}
	onpointerdown={scrollController.handleScrollbarPointerIntent}
	role="region"
	onscroll={handleChatScroll}
	ontouchcancel={scrollController.handleTouchEndIntent}
	ontouchend={scrollController.handleTouchEndIntent}
	ontouchmove={scrollController.handleTouchMoveIntent}
	ontouchstart={scrollController.handleTouchStartIntent}
	onwheel={scrollController.handleWheelIntent}
>
	<div bind:this={messageListDIV}>
		<div
			aria-hidden="true"
			data-chat-history-spacer
			bind:this={historySpacerDIV}
			style="height: {historySpacerHeight}px;"
		></div>
		{#if msgs.length === 0 && empty}
			{@render empty()}
		{:else}
			{#each msgs as msg, messagePosition (msg.index)}
				{#if msg.kind === 'system'}
					<SystemMessageRow
						message={msg}
						{onactivate}
						settings={chatSettings}
						centered={effectiveSystemCentered}
						showBackground={chatSettings.show_system_message_background}
					>
						{#snippet timestamp()}
							{@render timestampCell(msg, false, true)}
							{#if chatSettings.show_timestamps}<span aria-hidden="true"> </span>{/if}
						{/snippet}
					</SystemMessageRow>
				{:else}
					{@const altEven = alternateByPosition
						? messagePosition % 2 === 0
						: msg.channel_sequence % 2 === 0}
					<div
						data-chat-message-index={msg.index}
						class={cn(
							'block w-full px-2 py-1 text-sm',
							chatSettings.alternate_backgrounds &&
								(altEven ? 'bg-content-primary' : 'bg-content-secondary')
						)}
					>
						<div class="min-w-0 text-wrap wrap-anywhere">
							{@render timestampCell(msg)}
							{#if chatSettings.show_timestamps}
								<span aria-hidden="true"> </span>
							{/if}
							{@render badgeCell(msg)}
							{#if showBadges && chatSettings.show_badges && msg.badges.length > 0}
								<span aria-hidden="true"> </span>
							{/if}
							{#if showAuthor}
								<span class="whitespace-nowrap">
									<Username
										userId={msg.chatter_user_id}
										login={msg.chatter_user_login ?? ''}
										displayName={msg.chatter_user_name}
										color={msg.color}
										kind="author"
										{onactivate}
										channelId={msg.broadcaster_user_id}
										channelLogin={msg.broadcaster_user_login}
										settings={chatSettings}
									/>:&#32;
								</span>
							{/if}
							<MessageFragments
								fragments={msg.fragments}
								channelId={msg.broadcaster_user_id}
								channelLogin={msg.broadcaster_user_login}
								{chatSettings}
								{emoteSettings}
								{onactivate}
							/>
						</div>
						{#if msg.translation}
							<div
								data-chat-translation
								transition:slide={{
									easing: quadInOut,
									duration: historyTranslations.isHistorical(msg) ? 0 : 40
								}}
								class="min-w-0 text-wrap wrap-anywhere"
							>
								{@render translationPrefix(msg, effectiveTranslationLayout)}
								<Translation
									translation={msg.translation}
									authorName={showAuthor
										? formatUsername(
												msg.chatter_user_name,
												msg.chatter_user_login ?? '',
												chatSettings.show_login_for_different_display_name
											)
										: ''}
									layout={effectiveTranslationLayout}
								/>
							</div>
						{/if}
					</div>
				{/if}
				{#if showHistoryDivider && showDividerAfter(msgs, messagePosition, historyBoundary, chatSettings.show_history_divider)}
					<HistoryDivider />
				{/if}
			{/each}
		{/if}
	</div>
</div>
{#if showJumpToBottom}
	<div
		transition:fade={{ duration: 120 }}
		class="pointer-events-none absolute inset-x-0 bottom-2 z-10 flex justify-center"
	>
		<Button
			variant="outline"
			size="sm"
			class={cn(
				'bg-background/90 text-muted-foreground hover:text-foreground pointer-events-auto h-7 rounded-full pr-4 pl-3 text-xs tabular-nums shadow-sm backdrop-blur-sm',
				compactJumpButton ? 'max-w-[calc(100%-1rem)]' : 'w-56'
			)}
			aria-label={jumpToBottomLabel}
			onclick={jumpToBottom}
		>
			<ArrowDown />
			{jumpToBottomText}
		</Button>
	</div>
{/if}
