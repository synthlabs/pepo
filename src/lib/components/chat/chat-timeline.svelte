<script lang="ts">
	import type { Snippet } from 'svelte';
	import { flushSync, onDestroy, onMount, tick, untrack } from 'svelte';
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
	import {
		getPrependHistoryOriginSpacer,
		measurePrefixHistoryOriginSpacer
	} from '$lib/chat/history-origin';
	import { MessageHistoryScheduler } from '$lib/chat/message-history';
	import {
		chatBadgePlaceholderWidth,
		translationHasBadgePlaceholder,
		translationHasTimestampPlaceholder
	} from '$lib/chat/message-layout';
	import { ChatScrollController } from '$lib/chat/scroll-controller';
	import { reducedMotion } from '$lib/motion.svelte';
	import { TimelineTimestamps } from '$lib/chat/timestamps.svelte';
	import {
		applyTranslationUpdate,
		attachPendingTranslation,
		HistoryTranslationBuffer,
		isRowOutsideViewport,
		type PendingTranslations
	} from '$lib/chat/translation';
	import { formatUsername, type UsernameActivation } from '$lib/chat/username';
	import {
		activeRoomUsernameLayout,
		hasUsernameLayoutChange,
		type UsernameLayoutSnapshot
	} from '$lib/chat/username-layout';
	import { usersStore, type UsersStore } from '$lib/stores/users.svelte';
	import { cn } from '$lib/utils';

	const CHAT_MESSAGE_SELECTOR = '[data-chat-message-index]';
	const MIN_HISTORY_ROW_HEIGHT_PX = 16;
	const HISTORY_RENDER_BATCHES = [24, 24, 24, 48, 96, 192, 384, 768] as const;
	const RESUME_TRIM_CHUNK_SIZE = 64;

	let {
		provider,
		users = usersStore,
		chatSettings,
		emoteSettings,
		translationLayout,
		onactivate,
		showAuthor = true,
		showBadges = true,
		showHistoryDivider = true,
		stageInitialHistory = false,
		alternateByPosition = false,
		centerSystemMessages,
		ignoreUnknownTranslations = false,
		compactJumpButton = false,
		hideScrollbar = false,
		ariaLabel = 'Chat messages',
		empty,
		onContentChange,
		onLiveEdgeChange
	}: {
		provider: string;
		users?: UsersStore;
		chatSettings: ChatSettings;
		emoteSettings: EmoteSettings;
		translationLayout: ChatTranslationLayout;
		onactivate?: (target: UsernameActivation) => void;
		showAuthor?: boolean;
		showBadges?: boolean;
		showHistoryDivider?: boolean;
		stageInitialHistory?: boolean;
		alternateByPosition?: boolean;
		centerSystemMessages?: boolean;
		ignoreUnknownTranslations?: boolean;
		compactJumpButton?: boolean;
		hideScrollbar?: boolean;
		ariaLabel?: string;
		empty?: Snippet;
		onContentChange?: (count: number) => void;
		onLiveEdgeChange?: (atLiveEdge: boolean) => void;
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
	let initialHistoryLoaded = $state(false);
	let atLiveEdge = $derived(initialHistoryLoaded && autoScrollPinned);
	let msgs: ChatTimelineEntry[] = $state.raw([]);
	let historyStart = $state(0);
	let historyRenderQueued = false;
	let historyScheduleGeneration = 0;
	let historyFrame: number | undefined;
	let historyBatchTimer: ReturnType<typeof setTimeout> | undefined;
	let historyBatchIndex = 0;
	let resumeTrimActive = false;
	let resumeTrimGeneration = 0;
	let resumeTrimFrame: number | undefined;
	let resumeTrimTimer: ReturnType<typeof setTimeout> | undefined;
	let renderedMessages = $derived(historyStart === 0 ? msgs : msgs.slice(historyStart));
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
			message_count: msgs.length,
			defer_gc: resumeTrimActive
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
			if (!pinned) cancelResumeTrim();
		},
		onClearUnread: () => {
			unreadMessageCount = 0;
		},
		onHistoryUpdate: () => {
			if (!autoScrollPinned || scrollController.interacting) cancelResumeTrim();
			messageHistory.update();
			scheduleHistoryTranslations();
			scheduleOlderHistory();
		},
		onResume: () => {
			cancelResumeTrim();
			resumeTrimActive = true;
			messageHistory.resume({ deferGc: true });
			if (msgs.length > chatSettings.message_limit) scheduleResumeTrim();
			else resumeTrimActive = false;
			scheduleHistoryTranslations();
			scheduleOlderHistory();
		}
	});

	const timestamps = new TimelineTimestamps(
		() => [...msgs, ...messageHistory.pendingMessages()].map((message) => message.ts),
		(apply) => {
			const restore = scrollController.beforeContentChange('timestamp');
			apply();
			if (restore) scrollController.afterContentChange();
			onContentChange?.(msgs.length);
		}
	);
	$effect(() => {
		const { timestamp_locale, timestamp_style, show_timestamps } = chatSettings;
		untrack(() => timestamps.configure(timestamp_locale, timestamp_style, show_timestamps));
	});

	const usernameLayout = $derived(
		activeRoomUsernameLayout(provider, renderedMessages, users, {
			showAuthor,
			showLogin: chatSettings.show_login_for_different_display_name,
			useDisplayNamesInMentions: chatSettings.use_display_names_in_mentions,
			boldMentions: chatSettings.bold_mentions
		})
	);
	let previousUsernameLayout: UsernameLayoutSnapshot | undefined;
	$effect.pre(() => {
		const next = usernameLayout;
		untrack(() => {
			const previous = previousUsernameLayout;
			previousUsernameLayout = next;
			if (previous && hasUsernameLayoutChange(previous, next)) {
				if (scrollController.beforeContentChange('username')) scrollController.afterContentChange();
			}
		});
	});

	onMount(() => {
		scrollController.attach(chatDIV, messageListDIV);
		window.addEventListener('focus', timestamps.checkTimeZone);
		if (typeof IntersectionObserver !== 'undefined') {
			historyTranslationObserver = new IntersectionObserver(scheduleHistoryTranslations, {
				root: chatDIV
			});
		}
	});

	onDestroy(() => {
		destroyed = true;
		window.removeEventListener('focus', timestamps.checkTimeZone);
		timestamps.dispose();
		cancelOlderHistory();
		cancelResumeTrim();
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

	$effect(() => {
		const live = atLiveEdge;
		untrack(() => onLiveEdgeChange?.(live));
	});

	function cancelResumeTrim(): void {
		resumeTrimGeneration += 1;
		resumeTrimActive = false;
		if (resumeTrimFrame !== undefined) cancelAnimationFrame(resumeTrimFrame);
		clearTimeout(resumeTrimTimer);
		resumeTrimFrame = undefined;
		resumeTrimTimer = undefined;
	}

	function scheduleResumeTrim(): void {
		if (
			destroyed ||
			!resumeTrimActive ||
			resumeTrimFrame !== undefined ||
			resumeTrimTimer !== undefined
		)
			return;
		if (!autoScrollPinned || scrollController.interacting) {
			cancelResumeTrim();
			return;
		}
		const generation = resumeTrimGeneration;
		resumeTrimFrame = requestAnimationFrame(() => {
			resumeTrimFrame = undefined;
			if (
				generation !== resumeTrimGeneration ||
				destroyed ||
				!resumeTrimActive ||
				!autoScrollPinned ||
				scrollController.interacting
			) {
				if (generation === resumeTrimGeneration) cancelResumeTrim();
				return;
			}
			// Trim between frames so the jump-to-bottom frame paints first.
			resumeTrimTimer = setTimeout(() => runResumeTrimChunk(generation), 0);
		});
	}

	function runResumeTrimChunk(generation: number): void {
		resumeTrimTimer = undefined;
		if (generation !== resumeTrimGeneration || destroyed || !resumeTrimActive) return;
		if (!autoScrollPinned || scrollController.interacting) {
			cancelResumeTrim();
			messageHistory.update();
			return;
		}
		const more = messageHistory.collectGarbageStep(RESUME_TRIM_CHUNK_SIZE);
		if (generation !== resumeTrimGeneration || destroyed) return;
		if (more) {
			scheduleResumeTrim();
		} else {
			cancelResumeTrim();
			messageHistory.update();
		}
	}

	function cancelOlderHistory(): void {
		historyScheduleGeneration += 1;
		historyRenderQueued = false;
		if (historyFrame !== undefined) cancelAnimationFrame(historyFrame);
		clearTimeout(historyBatchTimer);
		historyFrame = undefined;
		historyBatchTimer = undefined;
		historyStart = 0;
		historyBatchIndex = 0;
	}

	function scheduleOlderHistory(): void {
		if (
			destroyed ||
			historyStart === 0 ||
			historyRenderQueued ||
			historyFrame !== undefined ||
			historyBatchTimer !== undefined ||
			scrollController.interacting
		)
			return;
		const generation = historyScheduleGeneration;
		historyRenderQueued = true;
		void tick().then(() => {
			if (generation !== historyScheduleGeneration) return;
			historyRenderQueued = false;
			if (destroyed || historyStart === 0 || scrollController.interacting) return;
			historyFrame = requestAnimationFrame(() => {
				historyFrame = undefined;
				if (
					generation !== historyScheduleGeneration ||
					destroyed ||
					historyStart === 0 ||
					scrollController.interacting
				)
					return;
				// Apply prepends between frames so scroll restoration precedes the next paint.
				historyBatchTimer = setTimeout(prependOlderHistory, 0);
			});
		});
	}

	function prependOlderHistory(): void {
		historyBatchTimer = undefined;
		if (destroyed || historyStart === 0 || scrollController.interacting) return;
		const shouldRestore = scrollController.beforeContentChange('prepend');
		const list = messageListDIV;
		const anchorRow = list?.querySelector<HTMLElement>(CHAT_MESSAGE_SELECTOR) ?? null;
		const beforeSpacer = historySpacerDIV?.getBoundingClientRect().height ?? 0;
		const beforeAnchorOffset =
			list && anchorRow
				? anchorRow.getBoundingClientRect().top - list.getBoundingClientRect().top
				: null;

		flushSync(() => {
			historyStart = Math.max(0, historyStart - HISTORY_RENDER_BATCHES[historyBatchIndex]);
			historyBatchIndex = Math.min(historyBatchIndex + 1, HISTORY_RENDER_BATCHES.length - 1);
		});

		if (list && anchorRow && beforeAnchorOffset !== null && anchorRow.isConnected) {
			const addedHeightPx =
				anchorRow.getBoundingClientRect().top -
				list.getBoundingClientRect().top -
				beforeAnchorOffset;
			if (addedHeightPx > 0) {
				historySpacerHeight = getPrependHistoryOriginSpacer(
					beforeSpacer,
					addedHeightPx,
					window.devicePixelRatio
				);
			}
		}

		if (shouldRestore) scrollController.afterContentChange();
		scheduleHistoryTranslations();
		if (historyStart > 0) scheduleOlderHistory();
	}

	export function applyFrame(frame: FeedFrame): void {
		switch (frame.event.type) {
			case 'snapshot':
			case 'reset': {
				messageHistory.reset();
				pendingTranslations.clear();
				cancelOlderHistory();
				cancelResumeTrim();
				timestamps.reset();
				timestamps.receive(frame.timestamp_format, frame.event.messages);
				const stageHistory = stageInitialHistory && !initialHistoryLoaded;
				if (!initialHistoryLoaded) {
					historyBoundary = { cursor: frame.cursor, hasHistory: frame.event.messages.length > 0 };
					initialHistoryLoaded = true;
				}
				const wasPinned = scrollController.beforeReset();
				msgs = historyTranslations.reset(msgs, frame.event.messages, frame.cursor);
				if (stageHistory) {
					historySpacerHeight = 0;
					const initialRows = Math.max(
						chatSettings.initial_history_rows,
						Math.ceil((chatDIV?.clientHeight ?? 0) / MIN_HISTORY_ROW_HEIGHT_PX)
					);
					historyStart = Math.max(0, msgs.length - initialRows);
					scheduleOlderHistory();
				}
				scrollController.afterReset(wasPinned);
				scheduleHistoryTranslations();
				onContentChange?.(msgs.length);
				break;
			}
			case 'message':
				timestamps.receive(frame.timestamp_format, [frame.event.message]);
				addMessage(frame.event.message);
				break;
			case 'translation':
				applyTranslation(frame.event.update);
				break;
		}
	}

	export function clear(): void {
		cancelOlderHistory();
		cancelResumeTrim();
		timestamps.reset();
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
		const appended = messages.map((message) =>
			attachPendingTranslation(message, pendingTranslations)
		);
		msgs = [...msgs, ...appended];

		if (shouldRestore) scrollController.afterContentChange();
		scheduleHistoryTranslations();
		onContentChange?.(msgs.length);
	};

	const trimMessageHistory = (count: number) => {
		const shouldRestore = scrollController.beforeContentChange('trim');
		const renderedRemoved = Math.max(0, count - historyStart);
		if (renderedRemoved > 0) {
			historySpacerHeight = measurePrefixHistoryOriginSpacer(
				historySpacerDIV,
				messageListDIV?.querySelectorAll<HTMLElement>(CHAT_MESSAGE_SELECTOR) ?? [],
				renderedRemoved,
				window.devicePixelRatio
			);
		}
		msgs = msgs.slice(count);
		historyStart = Math.max(0, historyStart - count);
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

{#snippet timestampCell(
	msg: Pick<ChannelMessage, 'ts' | 'formatted_time'>,
	invisible = false,
	system = false
)}
	{#if chatSettings.show_timestamps}
		<span
			aria-hidden={invisible ? 'true' : undefined}
			class={cn(
				'text-xs whitespace-nowrap',
				system ? 'text-inherit' : 'text-gray-500',
				invisible && 'pointer-events-none invisible'
			)}
		>
			{timestamps.label(msg)}
		</span>
	{/if}
{/snippet}

{#snippet badgeCell(msg: ChannelMessage, invisible = false)}
	{#if showBadges && chatSettings.show_badges}
		{#if invisible}
			<span
				aria-hidden="true"
				class="pointer-events-none invisible inline-block"
				style="width: {chatBadgePlaceholderWidth(msg.badges.length, chatSettings.inline_badge_px)}"
			></span>
		{:else}
			<Badges badges={msg.badges} sizePx={chatSettings.inline_badge_px} />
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
	data-chat-timeline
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
			{#each renderedMessages as msg, messagePosition (msg.index)}
				{#if msg.kind === 'system'}
					<SystemMessageRow
						message={msg}
						{provider}
						{users}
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
					{@const author = users.ref(provider, {
						userId: msg.chatter_user_id,
						login: msg.chatter_user_login ?? '',
						displayName: msg.chatter_user_name,
						color: msg.color
					})}
					{@const altEven = alternateByPosition
						? (messagePosition + historyStart) % 2 === 0
						: msg.channel_sequence % 2 === 0}
					{@const mentionHighlighted =
						chatSettings.highlight_mentions && Boolean(msg.mentions_current_user)}
					<div
						data-chat-message-index={msg.index}
						data-chat-mention-highlight={mentionHighlighted ? 'true' : undefined}
						class={cn(
							'block w-full px-2 py-1 text-sm',
							mentionHighlighted
								? 'bg-content-mention'
								: chatSettings.alternate_backgrounds &&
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
										user={author}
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
								{provider}
								{users}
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
									duration: historyTranslations.isHistorical(msg) || reducedMotion.active ? 0 : 40
								}}
								class="min-w-0 text-wrap wrap-anywhere"
							>
								{@render translationPrefix(msg, effectiveTranslationLayout)}
								<Translation
									translation={msg.translation}
									authorName={showAuthor
										? formatUsername(
												author.displayName,
												author.login,
												chatSettings.show_login_for_different_display_name
											)
										: ''}
									layout={effectiveTranslationLayout}
								/>
							</div>
						{/if}
					</div>
				{/if}
				{#if showHistoryDivider && showDividerAfter(renderedMessages, messagePosition, historyBoundary, chatSettings.show_history_divider)}
					<HistoryDivider />
				{/if}
			{/each}
		{/if}
	</div>
</div>
{#if showJumpToBottom}
	<div
		transition:fade={{ duration: reducedMotion.active ? 0 : 120 }}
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
