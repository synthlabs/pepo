<script lang="ts">
	import type { Snippet } from 'svelte';
	import { flushSync, onDestroy, onMount, tick, untrack } from 'svelte';
	import { slide } from 'svelte/transition';
	import { quadInOut } from 'svelte/easing';
	import { SvelteMap, SvelteSet } from 'svelte/reactivity';
	import type {
		ChannelMessage,
		ChannelMessageTranslationUpdate,
		ChatHistoryPage,
		ChatSettings,
		ChatTimelineEntry,
		ChatTranslationLayout,
		DeletedMessageDisplayMode,
		EmoteSettings,
		FeedFrame,
		HistoryCursor,
		ModerationEvent
	} from '#lib/bindings.ts';
	import LoaderCircle from '@lucide/svelte/icons/loader-circle';
	import type { ChatNoticeItem, ChatNoticePauseReason } from '#lib/chat/notices.svelte.ts';
	import Badges from '#lib/components/chat/+badges.svelte';
	import Translation from '#lib/components/chat/+translation.svelte';
	import ChatBottomDock from '#lib/components/chat/chat-bottom-dock.svelte';
	import HistoryDivider from '#lib/components/chat/history-divider.svelte';
	import MessageFragments from '#lib/components/chat/message-fragments.svelte';
	import SystemMessageRow from '#lib/components/chat/system-message.svelte';
	import Username from '#lib/components/chat/username.svelte';
	import { showDividerAfter, type HistoryBoundary } from '#lib/chat/history-boundary.ts';
	import {
		getHistoryOriginSpacer,
		getPrependHistoryOriginSpacer,
		measurePrefixHistoryOriginSpacer
	} from '#lib/chat/history-origin.ts';
	import { MessageHistoryScheduler } from '#lib/chat/message-history.ts';
	import {
		chatBadgePlaceholderWidth,
		translationHasBadgePlaceholder,
		translationHasTimestampPlaceholder
	} from '#lib/chat/message-layout.ts';
	import {
		applyModerationToEntries,
		filterVisibleEntries,
		hasVisibleTranslation,
		isDeletedChatMessage
	} from '#lib/chat/moderation.ts';
	import { ChatScrollController } from '#lib/chat/scroll-controller.ts';
	import {
		DEFAULT_HISTORY_PAGE_SIZE,
		computeEffectiveHistoryTotal,
		preparePrependedEntries,
		resolveBeforeCursor,
		scrollbackTriggerThresholdPx,
		shouldShowBeginningOfHistory,
		type TimelineHistoryMeta
	} from '#lib/chat/scrollback.ts';
	import { reducedMotion } from '#lib/motion.svelte.ts';
	import { TimelineTimestamps } from '#lib/chat/timestamps.svelte.ts';
	import {
		applyTranslationUpdate,
		attachPendingTranslation,
		HistoryTranslationBuffer,
		isRowOutsideViewport,
		type PendingTranslations
	} from '#lib/chat/translation.ts';
	import { formatUsername, type UsernameActivation } from '#lib/chat/username.ts';
	import {
		activeRoomUsernameLayout,
		hasUsernameLayoutChange,
		type UsernameLayoutSnapshot
	} from '#lib/chat/username-layout.ts';
	import {
		ChatVirtualizer,
		type VirtualItem,
		type VirtualSelectionKeys
	} from '#lib/chat/virtualizer.ts';
	import { usersStore, type UsersStore } from '#lib/stores/users.svelte.ts';
	import { cn } from '#lib/utils.ts';

	const CHAT_MESSAGE_SELECTOR = '[data-chat-message-index]';
	const HISTORY_DIVIDER_SELECTOR = '[data-chat-history-divider]';
	const RESUME_TRIM_CHUNK_SIZE = 64;

	let {
		provider,
		users = usersStore,
		chatSettings,
		emoteSettings,
		translationLayout,
		translateDeletedMessages = false,
		onactivate,
		showAuthor = true,
		showBadges = true,
		showHistoryDivider = true,
		virtualize = false,
		alternateByPosition = false,
		centerSystemMessages,
		ignoreUnknownTranslations = false,
		compactJumpButton = false,
		hideScrollbar = false,
		ariaLabel = 'Chat messages',
		empty,
		onContentChange,
		onLiveEdgeChange,
		onHistoryMetaChange,
		onLoadOlder,
		initialHistoryLimit,
		historyPageSize = DEFAULT_HISTORY_PAGE_SIZE,
		historyTriggerPx,
		notices = [],
		onDismissNotice,
		onPauseNotice,
		onResumeNotice
	}: {
		provider: string;
		users?: UsersStore;
		chatSettings: ChatSettings;
		emoteSettings: EmoteSettings;
		translationLayout: ChatTranslationLayout;
		translateDeletedMessages?: boolean;
		onactivate?: (target: UsernameActivation) => void;
		showAuthor?: boolean;
		showBadges?: boolean;
		showHistoryDivider?: boolean;
		virtualize?: boolean;
		alternateByPosition?: boolean;
		centerSystemMessages?: boolean;
		ignoreUnknownTranslations?: boolean;
		compactJumpButton?: boolean;
		hideScrollbar?: boolean;
		ariaLabel?: string;
		empty?: Snippet;
		onContentChange?: (count: number) => void;
		onLiveEdgeChange?: (atLiveEdge: boolean) => void;
		onHistoryMetaChange?: (meta: TimelineHistoryMeta) => void;
		onLoadOlder?: (beforeCursor: HistoryCursor, limit: number) => Promise<ChatHistoryPage>;
		initialHistoryLimit?: number;
		historyPageSize?: number;
		historyTriggerPx?: number;
		notices?: readonly ChatNoticeItem[];
		onDismissNotice?: (id: string) => void;
		onPauseNotice?: (id: string, reason: ChatNoticePauseReason) => void;
		onResumeNotice?: (id: string, reason: ChatNoticePauseReason) => void;
	} = $props();

	let chatDIV = $state<HTMLDivElement>();
	let messageListDIV = $state<HTMLDivElement>();
	let historySpacerDIV = $state<HTMLDivElement>();
	let paginationHeaderDIV = $state<HTMLDivElement>();
	let historySpacerHeight = $state(0);
	let autoScrollPinned = $state(true);
	let unreadMessageCount = $state(0);
	let showJumpToBottom = $derived(!autoScrollPinned);
	let historyBoundary: HistoryBoundary | null = $state(null);
	let initialHistoryLoaded = $state(false);
	let atLiveEdge = $derived(initialHistoryLoaded && autoScrollPinned);
	let msgs: ChatTimelineEntry[] = $state.raw([]);
	let persistenceSupported = $state(false);
	let oldestCursor: number | null = null;
	let hasMore = $state(false);
	let loadingOlder = $state(false);
	let loadError = $state<string | null>(null);
	let loadedAnyOlderPage = $state(false);
	let initialFilledLimit = $state(false);
	let persistedTotalCount = $state<number | null>(null);
	let persistedDeletedCount = $state<number | null>(null);
	let viewportOverflows = $state(true);
	let nextPrependIndex = 0;
	let paginationGeneration = 0;
	let positionParityOffset = $state(0);
	let hasLoadedOlderEntries = $derived(msgs.length > 0 && msgs[0].index < 0);
	const revealedDeletedIndices = new SvelteSet<number>();
	let visibleMsgs = $derived(filterVisibleEntries(msgs, chatSettings.deleted_message_display));
	let persistenceActive = $derived(
		persistenceSupported && chatSettings.history_persistence_enabled
	);
	let effectiveTotalCount = $derived(
		computeEffectiveHistoryTotal({
			persistenceActive,
			persistedTotalCount,
			persistedDeletedCount,
			deletedDisplayMode: chatSettings.deleted_message_display,
			hasMore,
			loadingOlder,
			visibleCount: visibleMsgs.length
		})
	);
	let showLoadOlderFallback = $derived(
		onLoadOlder !== undefined &&
			persistenceActive &&
			hasMore &&
			!loadingOlder &&
			loadError === null &&
			visibleMsgs.length > 0 &&
			!viewportOverflows
	);
	let showBeginningOfHistory = $derived(
		shouldShowBeginningOfHistory({
			hasLoader: onLoadOlder !== undefined,
			persistenceSupported,
			persistenceEnabled: chatSettings.history_persistence_enabled,
			loadingOlder,
			loadError,
			hasMore,
			visibleCount: visibleMsgs.length,
			loadedAnyOlderPage,
			initialFilledLimit
		})
	);
	let showPaginationHeader = $derived(
		onLoadOlder !== undefined &&
			persistenceActive &&
			(loadingOlder || loadError !== null || showLoadOlderFallback || showBeginningOfHistory)
	);
	let virtualStart = $state(0);
	let virtualEnd = $state(0);
	let virtualTopSpacerHeight = $state(0);
	let virtualBottomSpacerHeight = $state(0);
	let virtualOriginPhasePx = $state(0);
	let resumeTrimActive = false;
	let resumeTrimGeneration = 0;
	let resumeTrimFrame: number | undefined;
	let resumeTrimTimer: ReturnType<typeof setTimeout> | undefined;
	let renderedMessages = $derived(
		virtualize ? visibleMsgs.slice(virtualStart, virtualEnd) : visibleMsgs
	);
	let renderOffset = $derived(virtualize ? virtualStart : 0);
	let effectiveHistorySpacerHeight = $derived(
		virtualize ? virtualOriginPhasePx : historySpacerHeight
	);
	let effectiveSystemCentered = $derived(
		centerSystemMessages ?? chatSettings.center_system_messages
	);
	let effectiveTranslationLayout = $derived<ChatTranslationLayout>(
		!showAuthor && translationLayout === 'message_text' ? 'language_tag' : translationLayout
	);

	const virtualizer = new ChatVirtualizer();
	let rowResizeObserver: ResizeObserver | undefined;
	const observedRowEls = new SvelteSet<HTMLElement>();
	let observedDividerEl: HTMLElement | undefined;
	const pendingResizeTargets = new SvelteSet<HTMLElement>();
	let pendingViewportWidthChanged = false;
	let pendingViewportHeightChanged = false;
	let rowResizeFrame: number | undefined;
	let selectionPin: VirtualSelectionKeys | null = null;
	let pendingVirtualPrependAnchor: { key: string; topOffset: number } | null = null;
	let lastViewportWidth = 0;
	let lastViewportHeight = 0;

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
			defer_gc: resumeTrimActive,
			keep_paused_history: hasLoadedOlderEntries || loadingOlder
		}),
		append: (messages) => appendMessages(messages),
		trim: (count, replacesAll) => trimMessageHistory(count, replacesAll)
	});

	const scrollController = new ChatScrollController({
		messageSelector: CHAT_MESSAGE_SELECTOR,
		afterRender: tick,
		getThresholdPx: () => chatSettings.autoscroll_threshold_px,
		onPinnedChange: (pinned) => {
			const wasPinned = autoScrollPinned;
			autoScrollPinned = pinned;
			if (!pinned) {
				cancelResumeTrim();
				maybeLoadOlderHistory();
			}
			if (virtualize && pinned && !wasPinned) syncVirtualRange(true);
		},
		onClearUnread: () => {
			unreadMessageCount = 0;
		},
		onHistoryUpdate: () => {
			if (!autoScrollPinned || scrollController.interacting) cancelResumeTrim();
			messageHistory.update();
			scheduleHistoryTranslations();
		},
		onResume: () => {
			cancelResumeTrim();
			paginationGeneration += 1;
			loadingOlder = false;
			loadError = null;
			resumeTrimActive = true;
			messageHistory.resume({ deferGc: true });
			if (virtualize) syncVirtualRange(true);
			if (msgs.length > chatSettings.message_limit) scheduleResumeTrim();
			else resumeTrimActive = false;
			scheduleHistoryTranslations();
		}
	});

	const timestamps = new TimelineTimestamps(
		() => [...msgs, ...messageHistory.pendingMessages()].map((message) => message.ts),
		(apply) => {
			const restore = scrollController.beforeContentChange('timestamp');
			apply();
			if (restore) scrollController.afterContentChange();
			onContentChange?.(visibleMsgs.length);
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

	const layoutKey = $derived(
		virtualize
			? [
					chatSettings.show_timestamps,
					chatSettings.timestamp_style,
					chatSettings.show_badges,
					chatSettings.inline_badge_px,
					chatSettings.show_emotes,
					emoteSettings.inline_emote_px,
					effectiveTranslationLayout,
					chatSettings.show_login_for_different_display_name,
					chatSettings.use_display_names_in_mentions,
					chatSettings.bold_mentions,
					chatSettings.show_history_divider
				].join('|')
			: ''
	);
	let previousLayoutKey: string | undefined;
	$effect(() => {
		if (!virtualize) return;
		const next = layoutKey;
		untrack(() => {
			const previous = previousLayoutKey;
			previousLayoutKey = next;
			if (previous === undefined || previous === next) return;
			virtualizer.invalidateAllHeights();
			syncVirtualizerItems(true);
		});
	});

	let previousDeletedDisplayMode: DeletedMessageDisplayMode | undefined;
	$effect.pre(() => {
		const mode = chatSettings.deleted_message_display;
		untrack(() => {
			const previous = previousDeletedDisplayMode;
			previousDeletedDisplayMode = mode;
			if (previous === undefined || previous === mode) return;
			if (!msgs.some((entry) => isDeletedChatMessage(entry))) return;
			const shouldRestore = scrollController.beforeContentChange('moderation');
			if (virtualize) {
				virtualizer.invalidateAllHeights();
				syncVirtualizerItems(true);
			}
			if (shouldRestore) scrollController.afterContentChange();
			onContentChange?.(filterVisibleEntries(msgs, mode).length);
		});
	});

	$effect(() => {
		if (!virtualize) return;
		void renderedMessages;
		void historyBoundary;
		void chatSettings.show_history_divider;
		untrack(() => {
			observeAndMeasureMountedRows();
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
		if (virtualize) {
			lastViewportWidth = chatDIV?.clientWidth ?? 0;
			lastViewportHeight = chatDIV?.clientHeight ?? 0;
			if (typeof ResizeObserver !== 'undefined') {
				rowResizeObserver = new ResizeObserver(handleRowResizes);
				if (chatDIV) rowResizeObserver.observe(chatDIV);
			}
			document.addEventListener('selectionchange', handleSelectionChange);
			syncVirtualRange(true);
		}
	});

	onDestroy(() => {
		destroyed = true;
		window.removeEventListener('focus', timestamps.checkTimeZone);
		document.removeEventListener('selectionchange', handleSelectionChange);
		timestamps.dispose();
		cancelResumeTrim();
		if (historyTranslationFrame !== undefined) cancelAnimationFrame(historyTranslationFrame);
		clearTimeout(historyTranslationTimer);
		historyTranslationObserver?.disconnect();
		observedHistoryRows.clear();
		cancelPendingRowResizes();
		rowResizeObserver?.disconnect();
		observedRowEls.clear();
		observedDividerEl = undefined;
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

	$effect(() => {
		const meta: TimelineHistoryMeta = {
			loadedCount: visibleMsgs.length,
			totalCount: effectiveTotalCount,
			hasMore,
			loadingOlder,
			persistenceActive
		};
		untrack(() => onHistoryMetaChange?.(meta));
	});

	$effect(() => {
		void visibleMsgs.length;
		const shouldCheckOverflow =
			onLoadOlder !== undefined && persistenceActive && hasMore && !loadingOlder;
		untrack(() => {
			if (!shouldCheckOverflow) {
				viewportOverflows = true;
				return;
			}
			if (visibleMsgs.length === 0 && loadError === null) {
				queueMicrotask(() => {
					if (
						!destroyed &&
						hasMore &&
						!loadingOlder &&
						loadError === null &&
						visibleMsgs.length === 0
					) {
						void loadOlderHistory();
					}
				});
				return;
			}
			void tick().then(() => {
				if (destroyed || !chatDIV) return;
				viewportOverflows =
					chatDIV.clientHeight === 0 || chatDIV.scrollHeight > chatDIV.clientHeight + 1;
			});
		});
	});

	let previousPersistenceEnabled: boolean | undefined;
	$effect(() => {
		const enabled = chatSettings.history_persistence_enabled;
		untrack(() => {
			const previous = previousPersistenceEnabled;
			previousPersistenceEnabled = enabled;
			if (previous === undefined || previous === enabled) return;
			if (!enabled) {
				paginationGeneration += 1;
				const hadHeader = loadingOlder || loadError !== null || showBeginningOfHistory;
				if (hadHeader && !autoScrollPinned && chatDIV) {
					preserveAnchorAroundUpdate(() => {
						loadingOlder = false;
						loadError = null;
					});
				} else {
					loadingOlder = false;
					loadError = null;
				}
				messageHistory.update();
			} else {
				maybeLoadOlderHistory();
			}
		});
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

	function toVirtualItems(entries: readonly ChatTimelineEntry[]): VirtualItem[] {
		return entries.map((entry) => ({
			index: entry.index,
			hasTranslation: hasVisibleTranslation(
				entry,
				chatSettings.deleted_message_display,
				revealedDeletedIndices
			)
		}));
	}

	function findDividerAfterPosition(entries: readonly ChatTimelineEntry[]): number | null {
		if (!showHistoryDivider || !chatSettings.show_history_divider || !historyBoundary?.hasHistory)
			return null;
		for (let i = 0; i < entries.length; i++) {
			if (showDividerAfter(entries, i, historyBoundary, true)) return i;
		}
		return null;
	}

	function applyVirtualSpacers(): void {
		virtualTopSpacerHeight = virtualizer.topSpacerPx;
		virtualBottomSpacerHeight = virtualizer.bottomSpacerPx;
	}

	function captureFirstVisibleRowAnchor(): { key: string; topOffset: number } | null {
		if (!chatDIV || !messageListDIV) return null;
		const viewportTop = chatDIV.getBoundingClientRect().top;
		const rows = messageListDIV.querySelectorAll<HTMLElement>(CHAT_MESSAGE_SELECTOR);
		for (const row of rows) {
			const rect = row.getBoundingClientRect();
			if (rect.bottom > viewportTop) {
				const key = row.dataset.chatMessageIndex;
				if (key) return { key, topOffset: rect.top - viewportTop };
			}
		}
		return null;
	}

	function paginationHeaderHeightPx(): number {
		return paginationHeaderDIV?.getBoundingClientRect().height ?? 0;
	}

	function syncVirtualRange(
		force = false,
		scrollTopOverride?: number,
		pinnedOverride?: boolean
	): void {
		if (!virtualize) return;
		const prevStart = virtualStart;
		const effectivePinned = pinnedOverride ?? autoScrollPinned;
		const rawScrollTop = scrollTopOverride ?? chatDIV?.scrollTop ?? 0;
		const headerOffset = paginationHeaderHeightPx();
		const result = virtualizer.computeRange({
			scrollTop: Math.max(0, rawScrollTop - headerOffset),
			viewportHeight: chatDIV?.clientHeight ?? 0,
			pinned: effectivePinned,
			selectionKeys: selectionPin,
			force
		});
		if (!effectivePinned && result.start < prevStart && !pendingVirtualPrependAnchor) {
			pendingVirtualPrependAnchor = captureFirstVisibleRowAnchor();
		} else if (effectivePinned) {
			pendingVirtualPrependAnchor = null;
		}
		virtualStart = result.start;
		virtualEnd = result.end;
		virtualTopSpacerHeight = result.topSpacerPx;
		virtualBottomSpacerHeight = result.bottomSpacerPx;
	}

	function syncVirtualizerItems(
		force = false,
		scrollTopOverride?: number,
		pinnedOverride?: boolean
	): void {
		if (!virtualize) return;
		const visible = filterVisibleEntries(msgs, chatSettings.deleted_message_display);
		virtualizer.syncItems(toVirtualItems(visible), findDividerAfterPosition(visible));
		syncVirtualRange(force, scrollTopOverride, pinnedOverride);
	}

	function pruneRevealedDeletedIndices(entries: readonly ChatTimelineEntry[]): void {
		if (revealedDeletedIndices.size === 0) return;
		const retained = new Set(
			entries.filter((entry) => isDeletedChatMessage(entry)).map((entry) => entry.index)
		);
		for (const index of revealedDeletedIndices) {
			if (!retained.has(index)) revealedDeletedIndices.delete(index);
		}
	}

	function toggleRevealDeleted(index: number): void {
		const shouldRestore = scrollController.beforeContentChange('moderation');
		if (revealedDeletedIndices.has(index)) revealedDeletedIndices.delete(index);
		else revealedDeletedIndices.add(index);
		if (virtualize) {
			virtualizer.invalidateHeight(index);
			syncVirtualizerItems(false);
		}
		if (shouldRestore) scrollController.afterContentChange();
	}

	function recordMountedElementHeights(elements: Iterable<HTMLElement>): boolean {
		if (!virtualize || destroyed || !chatDIV) return false;
		let changed = false;

		for (const el of elements) {
			if (!el.isConnected) continue;
			const height = el.getBoundingClientRect().height;
			if (height <= 0) continue;

			if (el === observedDividerEl || el.hasAttribute('data-chat-history-divider')) {
				if (virtualizer.recordDividerHeight(height) !== 0) changed = true;
				continue;
			}

			const key = Number(el.dataset.chatMessageIndex);
			if (!Number.isFinite(key)) continue;
			if (virtualizer.recordHeight(key, height) !== 0) changed = true;
		}

		return changed;
	}

	function measureMountedElements(elements: Iterable<HTMLElement>): void {
		if (recordMountedElementHeights(elements)) applyVirtualSpacers();
	}

	function restoreVirtualPrependAnchor(): void {
		const anchor = pendingVirtualPrependAnchor;
		pendingVirtualPrependAnchor = null;
		if (!anchor || autoScrollPinned || !chatDIV || !messageListDIV) return;
		const el = messageListDIV.querySelector<HTMLElement>(
			`[data-chat-message-index="${anchor.key}"]`
		);
		if (!el) return;
		const drift =
			el.getBoundingClientRect().top - chatDIV.getBoundingClientRect().top - anchor.topOffset;
		if (Math.abs(drift) < 0.01) return;

		// Carry the fractional shift in the spacer so scrollTop moves by whole pixels.
		const spacer = historySpacerDIV?.getBoundingClientRect().height ?? 0;
		virtualOriginPhasePx =
			drift > 0
				? getPrependHistoryOriginSpacer(spacer, drift, window.devicePixelRatio)
				: getHistoryOriginSpacer(spacer, [-drift], window.devicePixelRatio);
		chatDIV.scrollTop = Math.max(0, chatDIV.scrollTop + drift + virtualOriginPhasePx - spacer);
	}

	function observeAndMeasureMountedRows(): void {
		if (!virtualize || destroyed || !messageListDIV) return;
		const mountedRows = new SvelteSet<HTMLElement>();
		for (const el of messageListDIV.querySelectorAll<HTMLElement>(CHAT_MESSAGE_SELECTOR)) {
			const key = Number(el.dataset.chatMessageIndex);
			if (Number.isFinite(key)) mountedRows.add(el);
		}
		for (const el of observedRowEls) {
			if (mountedRows.has(el)) continue;
			rowResizeObserver?.unobserve(el);
			observedRowEls.delete(el);
		}
		const newlyMounted: HTMLElement[] = [];
		for (const el of mountedRows) {
			if (observedRowEls.has(el)) continue;
			observedRowEls.add(el);
			rowResizeObserver?.observe(el);
			newlyMounted.push(el);
		}

		const dividerEl =
			messageListDIV.querySelector<HTMLElement>(HISTORY_DIVIDER_SELECTOR) ?? undefined;
		if (observedDividerEl && observedDividerEl !== dividerEl) {
			rowResizeObserver?.unobserve(observedDividerEl);
			observedDividerEl = undefined;
		}
		if (dividerEl && observedDividerEl !== dividerEl) {
			observedDividerEl = dividerEl;
			rowResizeObserver?.observe(dividerEl);
			newlyMounted.push(dividerEl);
		}

		if (newlyMounted.length > 0) measureMountedElements(newlyMounted);
		restoreVirtualPrependAnchor();
	}

	function cancelPendingRowResizes(): void {
		if (rowResizeFrame !== undefined) {
			cancelAnimationFrame(rowResizeFrame);
			rowResizeFrame = undefined;
		}
		pendingResizeTargets.clear();
		pendingViewportWidthChanged = false;
		pendingViewportHeightChanged = false;
	}

	function flushRowResizes(): void {
		rowResizeFrame = undefined;
		if (!virtualize || destroyed) {
			pendingResizeTargets.clear();
			pendingViewportWidthChanged = false;
			pendingViewportHeightChanged = false;
			return;
		}

		const viewportWidthChanged = pendingViewportWidthChanged;
		const viewportHeightChanged = pendingViewportHeightChanged;
		const targets = [...pendingResizeTargets];
		pendingResizeTargets.clear();
		pendingViewportWidthChanged = false;
		pendingViewportHeightChanged = false;

		if (viewportWidthChanged) {
			virtualizer.invalidateAllHeights();
			flushSync(() => {
				measureMountedElements(observedRowEls);
				if (observedDividerEl) measureMountedElements([observedDividerEl]);
				syncVirtualRange(true);
			});
			return;
		}

		if (targets.length > 0 || viewportHeightChanged) {
			flushSync(() => {
				if (targets.length > 0) measureMountedElements(targets);
				if (viewportHeightChanged) syncVirtualRange(true);
			});
		}
	}

	function scheduleRowResizeFlush(): void {
		if (destroyed || rowResizeFrame !== undefined) return;
		rowResizeFrame = requestAnimationFrame(flushRowResizes);
	}

	function handleRowResizes(entries: ResizeObserverEntry[]): void {
		if (!virtualize || destroyed) return;
		const targets: HTMLElement[] = [];
		let needsFlush = false;

		for (const entry of entries) {
			if (entry.target === chatDIV && chatDIV) {
				const width = chatDIV.clientWidth;
				const height = chatDIV.clientHeight;
				if (width > 0 && lastViewportWidth > 0 && Math.abs(width - lastViewportWidth) >= 1) {
					pendingViewportWidthChanged = true;
					needsFlush = true;
				}
				if (height > 0 && Math.abs(height - lastViewportHeight) >= 1) {
					pendingViewportHeightChanged = true;
					needsFlush = true;
				}
				if (width > 0) lastViewportWidth = width;
				if (height > 0) lastViewportHeight = height;
				continue;
			}
			if (entry.target instanceof HTMLElement) {
				targets.push(entry.target);
			}
		}

		// Record mounted row heights synchronously (in-memory only, no DOM/state writes) so
		// scroll-restore frames see up-to-date offsets, and only queue rAF if spacers or range need DOM updates.
		if (targets.length > 0 && recordMountedElementHeights(targets)) {
			if (
				Math.abs(virtualTopSpacerHeight - virtualizer.topSpacerPx) >= 0.01 ||
				Math.abs(virtualBottomSpacerHeight - virtualizer.bottomSpacerPx) >= 0.01
			) {
				for (const target of targets) pendingResizeTargets.add(target);
				needsFlush = true;
			}
		}

		if (needsFlush) scheduleRowResizeFlush();
	}

	function readSelectionKeys(): VirtualSelectionKeys | null {
		const list = messageListDIV;
		if (!list) return null;
		const selection = window.getSelection();
		if (!selection || selection.isCollapsed || selection.rangeCount === 0) return null;
		const rowIndexOf = (node: Node | null): number | null => {
			const el = node instanceof Element ? node : (node?.parentElement ?? null);
			const row = el?.closest<HTMLElement>(CHAT_MESSAGE_SELECTOR);
			if (!row || !list.contains(row)) return null;
			const parsed = Number(row.dataset.chatMessageIndex);
			return Number.isFinite(parsed) ? parsed : null;
		};
		const anchorIdx = rowIndexOf(selection.anchorNode);
		const focusIdx = rowIndexOf(selection.focusNode);
		if (anchorIdx === null && focusIdx === null) return null;
		const a = anchorIdx ?? focusIdx!;
		const b = focusIdx ?? anchorIdx!;
		return { min: Math.min(a, b), max: Math.max(a, b) };
	}

	function handleSelectionChange(): void {
		if (!virtualize || destroyed) return;
		const next = readSelectionKeys();
		const same = selectionPin?.min === next?.min && selectionPin?.max === next?.max;
		if (same) return;
		selectionPin = next;
		syncVirtualRange(next === null);
	}

	function applyAnchorDriftCorrection(
		anchor: { key: string; topOffset: number },
		prevSpacerPx: number
	): void {
		if (!chatDIV || !messageListDIV) return;
		const el = messageListDIV.querySelector<HTMLElement>(
			`[data-chat-message-index="${anchor.key}"]`
		);
		if (!el) return;
		const drift =
			el.getBoundingClientRect().top - chatDIV.getBoundingClientRect().top - anchor.topOffset;
		if (Math.abs(drift) < 0.01) return;

		const nextSpacer =
			drift > 0
				? getPrependHistoryOriginSpacer(prevSpacerPx, drift, window.devicePixelRatio)
				: getHistoryOriginSpacer(prevSpacerPx, [-drift], window.devicePixelRatio);
		const spacerDelta = nextSpacer - prevSpacerPx;
		if (Math.abs(spacerDelta) > 0.001) {
			flushSync(() => {
				if (virtualize) virtualOriginPhasePx = nextSpacer;
				else historySpacerHeight = nextSpacer;
			});
		}
		chatDIV.scrollTop = Math.max(0, chatDIV.scrollTop + drift + spacerDelta);
	}

	function preserveAnchorAroundUpdate(apply: () => void, prependedVisibleCount = 0): void {
		if (destroyed || !chatDIV || autoScrollPinned) {
			apply();
			if (virtualize) syncVirtualizerItems(true);
			return;
		}

		const anchor = captureFirstVisibleRowAnchor();
		const prevSpacerPx = virtualize
			? virtualOriginPhasePx
			: (historySpacerDIV?.getBoundingClientRect().height ?? historySpacerHeight);
		const prevScrollTop = chatDIV.scrollTop;

		pendingVirtualPrependAnchor = null;
		flushSync(() => {
			apply();
			if (virtualize) {
				const visible = filterVisibleEntries(msgs, chatSettings.deleted_message_display);
				virtualizer.syncItems(toVirtualItems(visible), findDividerAfterPosition(visible));
				const addedVirtualPx =
					prependedVisibleCount > 0 ? virtualizer.offsetOfPosition(prependedVisibleCount) : 0;
				const estimatedScrollTop = Math.max(0, prevScrollTop + addedVirtualPx);
				syncVirtualRange(true, estimatedScrollTop, false);
				pendingVirtualPrependAnchor = null;
			}
		});

		if (virtualize) {
			observeAndMeasureMountedRows();
			flushSync(() => applyVirtualSpacers());
		}

		if (anchor) {
			applyAnchorDriftCorrection(anchor, prevSpacerPx);
		} else if (prependedVisibleCount > 0 && virtualize) {
			const addedVirtualPx = virtualizer.offsetOfPosition(prependedVisibleCount);
			chatDIV.scrollTop = Math.max(0, prevScrollTop + addedVirtualPx);
		}

		if (virtualize) {
			syncVirtualRange(false);
		}
		scrollController.syncAfterPrepend();
	}

	function resetPaginationState(
		supported: boolean,
		cursor: number | null,
		more: boolean,
		filledLimit: boolean,
		totalCount: number | null = null,
		deletedCount: number | null = null
	): void {
		paginationGeneration += 1;
		persistenceSupported = supported;
		oldestCursor = cursor;
		hasMore = more;
		loadingOlder = false;
		loadError = null;
		loadedAnyOlderPage = false;
		initialFilledLimit = filledLimit;
		persistedTotalCount = totalCount;
		persistedDeletedCount = deletedCount;
		viewportOverflows = true;
		nextPrependIndex = 0;
		positionParityOffset = 0;
	}

	function canTriggerOlderLoad(): boolean {
		if (
			destroyed ||
			!onLoadOlder ||
			!persistenceSupported ||
			!chatSettings.history_persistence_enabled ||
			!hasMore ||
			loadingOlder ||
			loadError !== null ||
			autoScrollPinned ||
			resumeTrimActive ||
			!chatDIV
		) {
			return false;
		}
		const thresholdPx = scrollbackTriggerThresholdPx(chatDIV.clientHeight, historyTriggerPx);
		return chatDIV.scrollTop <= thresholdPx;
	}

	function maybeLoadOlderHistory(): void {
		if (!canTriggerOlderLoad()) return;
		void loadOlderHistory();
	}

	function retryLoadOlder(): void {
		if (
			destroyed ||
			!onLoadOlder ||
			!persistenceSupported ||
			!chatSettings.history_persistence_enabled ||
			loadingOlder
		) {
			return;
		}
		void loadOlderHistory();
	}

	async function loadOlderHistory(): Promise<void> {
		if (
			destroyed ||
			!onLoadOlder ||
			!persistenceSupported ||
			!chatSettings.history_persistence_enabled ||
			loadingOlder
		) {
			return;
		}

		const beforeCursor = resolveBeforeCursor(oldestCursor, msgs[0]);
		if (!beforeCursor) {
			preserveAnchorAroundUpdate(() => {
				hasMore = false;
				loadError = null;
			});
			return;
		}

		const requestGeneration = paginationGeneration;
		const previousCursor = oldestCursor;
		const limit = Math.max(1, Math.trunc(historyPageSize || DEFAULT_HISTORY_PAGE_SIZE));

		preserveAnchorAroundUpdate(() => {
			loadingOlder = true;
			loadError = null;
		});
		messageHistory.update();

		let page: ChatHistoryPage;
		try {
			page = await onLoadOlder(beforeCursor, limit);
		} catch (error) {
			if (destroyed || requestGeneration !== paginationGeneration) return;
			const message = error instanceof Error && error.message ? error.message : String(error);
			preserveAnchorAroundUpdate(() => {
				loadingOlder = false;
				loadError = message || 'Could not load older messages.';
			});
			messageHistory.update();
			return;
		}

		if (
			destroyed ||
			requestGeneration !== paginationGeneration ||
			!chatSettings.history_persistence_enabled
		) {
			return;
		}

		timestamps.receive(page.timestamp_format, page.entries);
		const prepared = preparePrependedEntries(page.entries, msgs, nextPrependIndex);
		const prependedVisibleCount = filterVisibleEntries(
			prepared.entries,
			chatSettings.deleted_message_display
		).length;
		const nextCursor = page.next_cursor ?? null;
		const cursorAdvanced =
			prepared.entries.length > 0 || (nextCursor !== null && nextCursor !== previousCursor);
		const nextHasMore = Boolean(page.has_more) && cursorAdvanced;

		preserveAnchorAroundUpdate(() => {
			loadingOlder = false;
			loadError = null;
			oldestCursor = nextCursor;
			hasMore = nextHasMore;
			if (prepared.entries.length > 0) {
				nextPrependIndex = prepared.nextPrependIndex;
				loadedAnyOlderPage = true;
				if (prependedVisibleCount > 0) {
					positionParityOffset = (positionParityOffset + prependedVisibleCount) & 1;
				}
				msgs = [...prepared.entries, ...msgs];
			}
		}, prependedVisibleCount);

		messageHistory.update();
		scheduleHistoryTranslations();
		if (prepared.entries.length > 0) {
			onContentChange?.(visibleMsgs.length);
		}

		// If a page contained only hidden deleted messages (or left the viewport near top),
		// continue loading so the user does not stall on an invisible page.
		if (
			nextHasMore &&
			chatDIV &&
			((!autoScrollPinned &&
				(prependedVisibleCount === 0 ||
					chatDIV.scrollTop <=
						scrollbackTriggerThresholdPx(chatDIV.clientHeight, historyTriggerPx))) ||
				(autoScrollPinned && visibleMsgs.length === 0))
		) {
			queueMicrotask(() => {
				if (autoScrollPinned && visibleMsgs.length === 0) void loadOlderHistory();
				else maybeLoadOlderHistory();
			});
		}
	}

	export function applyFrame(frame: FeedFrame): void {
		switch (frame.event.type) {
			case 'snapshot':
			case 'reset': {
				messageHistory.reset();
				pendingTranslations.clear();
				cancelResumeTrim();
				timestamps.reset();
				timestamps.receive(frame.timestamp_format, frame.event.messages);
				const pagination = frame.event.pagination ?? null;
				const limitThreshold = Math.max(
					1,
					Math.trunc(initialHistoryLimit ?? chatSettings.message_limit)
				);
				resetPaginationState(
					pagination !== null,
					pagination?.oldest_cursor ?? null,
					pagination?.has_more ?? false,
					frame.event.messages.length >= limitThreshold,
					pagination?.total_count ?? null,
					pagination?.deleted_count ?? null
				);
				if (!initialHistoryLoaded) {
					historyBoundary = { cursor: frame.cursor, hasHistory: frame.event.messages.length > 0 };
					initialHistoryLoaded = true;
				} else if (frame.event.type === 'reset' && frame.event.messages.length === 0) {
					historyBoundary = { cursor: frame.cursor, hasHistory: false };
				}
				const wasPinned = scrollController.beforeReset();
				msgs = historyTranslations.reset(
					msgs,
					frame.event.messages,
					frame.cursor,
					translateDeletedMessages
				);
				pruneRevealedDeletedIndices(msgs);
				if (virtualize) {
					virtualOriginPhasePx = 0;
					syncVirtualizerItems(true, undefined, wasPinned);
				}
				scrollController.afterReset(wasPinned);
				scheduleHistoryTranslations();
				onContentChange?.(visibleMsgs.length);
				break;
			}
			case 'message':
				timestamps.receive(frame.timestamp_format, [frame.event.message]);
				addMessage(frame.event.message);
				break;
			case 'translation':
				applyTranslation(frame.event.update);
				break;
			case 'moderation':
				applyModeration(frame.event.event);
				break;
		}
	}

	export function clear(): void {
		cancelResumeTrim();
		cancelPendingRowResizes();
		resetPaginationState(false, null, false, false);
		timestamps.reset();
		messageHistory.reset();
		pendingTranslations.clear();
		historyTranslations.clear();
		revealedDeletedIndices.clear();
		historyBoundary = null;
		initialHistoryLoaded = false;
		unreadMessageCount = 0;
		historySpacerHeight = 0;
		virtualOriginPhasePx = 0;
		selectionPin = null;
		msgs = [];
		if (virtualize) {
			virtualizer.reset();
			virtualStart = 0;
			virtualEnd = 0;
			virtualTopSpacerHeight = 0;
			virtualBottomSpacerHeight = 0;
		}
		scrollController.resumeToBottom();
		onContentChange?.(0);
	}

	export function measureContentHeight(): number {
		return Math.ceil(messageListDIV?.scrollHeight ?? 0);
	}

	const addMessage = (message: ChatTimelineEntry) => {
		if (persistedTotalCount !== null) {
			persistedTotalCount += 1;
			if (persistedDeletedCount !== null && isDeletedChatMessage(message)) {
				persistedDeletedCount += 1;
			}
		}
		if (
			(!autoScrollPinned || scrollController.interacting) &&
			!(chatSettings.deleted_message_display === 'remove' && isDeletedChatMessage(message))
		) {
			unreadMessageCount += 1;
		}
		messageHistory.enqueue(message);
	};

	const appendMessages = (messages: ChatTimelineEntry[]) => {
		const shouldRestore = scrollController.beforeContentChange('append');
		const appended = messages.map((message) =>
			attachPendingTranslation(message, pendingTranslations, translateDeletedMessages)
		);
		msgs = [...msgs, ...appended];
		if (virtualize) syncVirtualizerItems(false);

		if (shouldRestore) scrollController.afterContentChange();
		scheduleHistoryTranslations();
		onContentChange?.(visibleMsgs.length);
	};

	const trimMessageHistory = (count: number, replacesAll: boolean) => {
		const shouldRestore = scrollController.beforeContentChange('trim');
		const removedEntries = msgs.slice(0, count);
		const removedVisibleCount =
			chatSettings.deleted_message_display === 'remove'
				? filterVisibleEntries(removedEntries, 'remove').length
				: count;
		let adjustedScrollTop: number | undefined;
		if (virtualize && replacesAll) {
			virtualOriginPhasePx = 0;
		} else if (virtualize) {
			const removedHeight = virtualizer.measurePrefixHeight(removedVisibleCount);
			virtualOriginPhasePx = getHistoryOriginSpacer(
				virtualOriginPhasePx,
				[removedHeight],
				window.devicePixelRatio
			);
			if (!autoScrollPinned && chatDIV) {
				adjustedScrollTop = Math.max(0, chatDIV.scrollTop - removedHeight);
			}
		} else {
			historySpacerHeight = measurePrefixHistoryOriginSpacer(
				historySpacerDIV,
				messageListDIV?.querySelectorAll<HTMLElement>(CHAT_MESSAGE_SELECTOR) ?? [],
				removedVisibleCount,
				window.devicePixelRatio
			);
		}
		msgs = msgs.slice(count);
		if (removedVisibleCount > 0) {
			positionParityOffset = (positionParityOffset + removedVisibleCount) & 1;
		}
		if (count > 0 && persistenceSupported && chatSettings.history_persistence_enabled) {
			hasMore = true;
			oldestCursor = null;
		}
		for (const entry of removedEntries) revealedDeletedIndices.delete(entry.index);
		historyTranslations.retain(msgs);
		if (virtualize) syncVirtualizerItems(true, adjustedScrollTop);
		if (shouldRestore) scrollController.afterContentChange();
		scheduleHistoryTranslations();
		onContentChange?.(visibleMsgs.length);
	};

	const applyModeration = (event: ModerationEvent) => {
		const options = { clearOnChatCleared: chatSettings.clear_chat_on_chat_cleared };
		let pendingAffectedIds: string[] = [];
		let pendingNewlyDeleted = 0;
		messageHistory.transformPending((pending) => {
			const pendingResult = applyModerationToEntries(pending, event, options);
			pendingAffectedIds = pendingResult.affectedMessageIds;
			pendingNewlyDeleted = pendingResult.newlyDeletedCount;
			if (!pendingResult.changed) return pending as ChatTimelineEntry[];
			if (pendingResult.clearedChannel) {
				unreadMessageCount = Math.max(0, unreadMessageCount - pendingResult.removedEntries.length);
			} else if (chatSettings.deleted_message_display === 'remove') {
				unreadMessageCount = Math.max(0, unreadMessageCount - pendingResult.newlyDeletedCount);
			}
			return pendingResult.entries;
		});

		const result = applyModerationToEntries(msgs, event, options);
		const totalNewlyDeleted = pendingNewlyDeleted + result.newlyDeletedCount;
		if (totalNewlyDeleted > 0 && persistedDeletedCount !== null) {
			persistedDeletedCount += totalNewlyDeleted;
		}
		const shouldDropTranslations =
			event.action.type === 'chat_cleared' ? options.clearOnChatCleared : !translateDeletedMessages;

		if (shouldDropTranslations) {
			const droppedIds = new SvelteSet<string>([
				...pendingAffectedIds,
				...result.affectedMessageIds
			]);
			if (event.action.type === 'message_deleted') {
				droppedIds.add(event.action.message_id);
			}
			if (droppedIds.size > 0) {
				for (const id of droppedIds) pendingTranslations.delete(id);
				historyTranslations.drop((id) => droppedIds.has(id));
			}
		}

		if (!result.changed) return;

		if (result.clearedChannel) {
			const clearedAll = result.entries.length === 0;
			const shouldRestore = clearedAll ? false : scrollController.beforeContentChange('moderation');
			msgs = result.entries;
			pruneRevealedDeletedIndices(msgs);
			historyTranslations.retain(msgs);
			if (clearedAll) {
				resetPaginationState(persistenceSupported, null, false, false);
				historyBoundary = null;
				historySpacerHeight = 0;
				virtualOriginPhasePx = 0;
				selectionPin = null;
				unreadMessageCount = 0;
				if (virtualize) {
					virtualizer.reset();
					virtualStart = 0;
					virtualEnd = 0;
					virtualTopSpacerHeight = 0;
					virtualBottomSpacerHeight = 0;
				}
				scrollController.resumeToBottom();
			} else {
				if (virtualize) {
					virtualizer.invalidateAllHeights();
					syncVirtualizerItems(true);
				}
				if (shouldRestore) scrollController.afterContentChange();
			}
			scheduleHistoryTranslations();
			onContentChange?.(visibleMsgs.length);
			return;
		}

		const shouldRestore = scrollController.beforeContentChange('moderation');
		msgs = result.entries;
		if (virtualize) {
			for (const index of result.affectedIndices) virtualizer.invalidateHeight(index);
			syncVirtualizerItems(chatSettings.deleted_message_display === 'remove');
		}
		if (shouldRestore) scrollController.afterContentChange();
		scheduleHistoryTranslations();
		onContentChange?.(visibleMsgs.length);
	};

	const applyTranslation = (update: ChannelMessageTranslationUpdate) => {
		const message = msgs.find(
			(entry) => entry.kind === 'chat' && entry.message_id === update.message_id
		);
		const pendingMessage = !message
			? messageHistory
					.pendingMessages()
					.find((entry) => entry.kind === 'chat' && entry.message_id === update.message_id)
			: undefined;
		const target = message ?? pendingMessage;
		if (target?.kind === 'chat' && target.deleted && !translateDeletedMessages) {
			pendingTranslations.delete(update.message_id);
			historyTranslations.drop((id) => id === update.message_id);
			return;
		}
		if (!target && ignoreUnknownTranslations) return;
		if (message?.kind === 'chat' && historyTranslations.isHistorical(message)) {
			historyTranslations.defer(message, update.translation);
			scheduleHistoryTranslations();
			return;
		}
		const result = applyTranslationUpdate(
			msgs,
			update,
			pendingTranslations,
			translateDeletedMessages
		);
		if (!result.changed) return;

		const shouldRestore = scrollController.beforeContentChange('translation');

		msgs = result.messages;
		if (virtualize && message) {
			virtualizer.invalidateHeight(message.index);
			syncVirtualizerItems(false);
		}
		if (shouldRestore) scrollController.afterContentChange();
		onContentChange?.(visibleMsgs.length);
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
		const mountedIndexes = new Set(rows.map((row) => row.dataset.chatMessageIndex ?? ''));
		const offscreen = new Set(
			[...pendingRows]
				.filter((row) => isRowOutsideViewport(row.getBoundingClientRect(), viewport))
				.map((row) => row.dataset.chatMessageIndex)
		);
		const flushedIndexes: number[] = [];
		const result = historyTranslations.flush(
			msgs,
			(message) => {
				const key = String(message.index);
				const canReveal = (virtualize && !mountedIndexes.has(key)) || offscreen.has(key);
				if (canReveal) flushedIndexes.push(message.index);
				return canReveal;
			},
			translateDeletedMessages
		);
		if (result.changed) {
			const shouldRestore = scrollController.beforeContentChange('translation');
			msgs = result.messages;
			if (virtualize) {
				for (const index of flushedIndexes) {
					if (!mountedIndexes.has(String(index))) virtualizer.invalidateHeight(index);
				}
				syncVirtualizerItems(false);
			}
			if (shouldRestore) scrollController.afterContentChange();
			onContentChange?.(visibleMsgs.length);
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
		if (virtualize) syncVirtualRange(false);
		maybeLoadOlderHistory();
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
	data-chat-retained-count={msgs.length}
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
			style="height: {effectiveHistorySpacerHeight}px;"
		></div>
		{#if showPaginationHeader}
			<div bind:this={paginationHeaderDIV} data-chat-history-status class="px-2 py-1.5 text-xs">
				{#if loadingOlder}
					<div
						class="text-muted-foreground flex items-center justify-center gap-1.5"
						role="status"
						aria-live="polite"
						data-chat-history-loading
					>
						<LoaderCircle class="size-3.5 motion-safe:animate-spin" aria-hidden="true" />
						<span>Loading older messages…</span>
					</div>
				{:else if loadError !== null}
					<div
						class="text-muted-foreground flex items-center justify-center gap-2"
						role="alert"
						data-chat-history-error
					>
						<span>Couldn't load older messages.</span>
						<button
							type="button"
							data-chat-history-retry
							class="text-foreground focus-visible:outline-foreground cursor-pointer font-medium underline underline-offset-2 focus-visible:rounded-sm focus-visible:outline-1 focus-visible:outline-offset-2"
							onclick={retryLoadOlder}
						>
							Retry
						</button>
					</div>
				{:else if showLoadOlderFallback}
					<div class="text-muted-foreground flex items-center justify-center">
						<button
							type="button"
							data-chat-history-load-older
							class="text-foreground focus-visible:outline-foreground cursor-pointer font-medium underline underline-offset-2 focus-visible:rounded-sm focus-visible:outline-1 focus-visible:outline-offset-2"
							onclick={retryLoadOlder}
						>
							Load older messages
						</button>
					</div>
				{:else if showBeginningOfHistory}
					<div
						class="text-muted-foreground flex items-center gap-3 py-0.5"
						role="status"
						data-chat-history-start
					>
						<span aria-hidden="true" class="bg-border/60 h-px flex-1"></span>
						<span>Beginning of history</span>
						<span aria-hidden="true" class="bg-border/60 h-px flex-1"></span>
					</div>
				{/if}
			</div>
		{/if}
		{#if virtualize && virtualTopSpacerHeight > 0}
			<div
				aria-hidden="true"
				data-chat-virtual-top-spacer
				style="height: {virtualTopSpacerHeight}px;"
			></div>
		{/if}
		{#if visibleMsgs.length === 0 && empty}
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
						? (renderOffset + messagePosition + positionParityOffset) % 2 === 0
						: msg.channel_sequence % 2 === 0}
					{@const isDeleted = Boolean(msg.deleted)}
					{@const deletedMode = chatSettings.deleted_message_display}
					{@const isRevealedMarker =
						isDeleted && deletedMode === 'marker' && revealedDeletedIndices.has(msg.index)}
					{@const isCollapsedMarker = isDeleted && deletedMode === 'marker' && !isRevealedMarker}
					{@const isDimmed = isDeleted && (deletedMode === 'muted' || isRevealedMarker)}
					{@const mentionHighlighted =
						chatSettings.highlight_mentions && Boolean(msg.mentions_current_user) && !isDeleted}
					<div
						data-chat-message-index={msg.index}
						data-chat-mention-highlight={mentionHighlighted ? 'true' : undefined}
						data-chat-message-deleted={isDeleted ? 'true' : undefined}
						data-chat-deleted-mode={isDeleted ? deletedMode : undefined}
						data-chat-deleted-revealed={isRevealedMarker ? 'true' : undefined}
						class={cn(
							'block w-full px-2 py-1 text-sm',
							mentionHighlighted
								? 'bg-content-mention'
								: chatSettings.alternate_backgrounds &&
										(altEven ? 'bg-content-primary' : 'bg-content-secondary')
						)}
					>
						<div class="min-w-0 text-wrap wrap-anywhere">
							<span class={cn(isDimmed && 'opacity-55')}>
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
								{#if isCollapsedMarker}
									<span class="text-muted-foreground italic" data-chat-deleted-marker>
										&lt;message deleted&gt;
									</span>
								{:else}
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
									{#if isDimmed}
										<span class="text-muted-foreground ml-1 text-xs italic" data-chat-deleted-label>
											(deleted)
										</span>
									{/if}
								{/if}
							</span>
							{#if isDeleted && deletedMode === 'marker'}
								<button
									type="button"
									data-chat-deleted-toggle
									aria-expanded={isRevealedMarker ? 'true' : 'false'}
									class="text-muted-foreground hover:text-foreground ml-1.5 cursor-pointer text-xs underline underline-offset-2 focus-visible:outline-1 focus-visible:outline-offset-1"
									onclick={() => toggleRevealDeleted(msg.index)}
								>
									{isRevealedMarker ? 'Hide' : 'Show'}
								</button>
							{/if}
						</div>
						{#if msg.translation && !isCollapsedMarker}
							<div
								data-chat-translation
								transition:slide={{
									easing: quadInOut,
									duration: historyTranslations.isHistorical(msg) || reducedMotion.active ? 0 : 40
								}}
								class={cn('min-w-0 text-wrap wrap-anywhere', isDimmed && 'opacity-55')}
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
				{#if showHistoryDivider && showDividerAfter(visibleMsgs, renderOffset + messagePosition, historyBoundary, chatSettings.show_history_divider)}
					<HistoryDivider />
				{/if}
			{/each}
			{#if virtualize && virtualBottomSpacerHeight > 0}
				<div
					aria-hidden="true"
					data-chat-virtual-bottom-spacer
					style="height: {virtualBottomSpacerHeight}px;"
				></div>
			{/if}
		{/if}
	</div>
</div>
<ChatBottomDock
	{showJumpToBottom}
	{unreadMessageCount}
	{compactJumpButton}
	onJumpToBottom={jumpToBottom}
	{notices}
	{onDismissNotice}
	{onPauseNotice}
	{onResumeNotice}
/>
