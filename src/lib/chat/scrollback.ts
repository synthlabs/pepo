import type { ChatTimelineEntry, DeletedMessageDisplayMode, HistoryCursor } from '#lib/bindings.ts';

export const DEFAULT_HISTORY_PAGE_SIZE = 100;
export const MIN_SCROLLBACK_TRIGGER_PX = 300;

export interface TimelineHistoryMeta {
	loadedCount: number;
	totalCount: number | null;
	hasMore: boolean;
	loadingOlder: boolean;
	persistenceActive: boolean;
}

export interface EffectiveHistoryTotalState {
	persistenceActive: boolean;
	persistedTotalCount: number | null;
	persistedDeletedCount: number | null;
	deletedDisplayMode: DeletedMessageDisplayMode;
	hasMore: boolean;
	loadingOlder: boolean;
	visibleCount: number;
}

export interface PreparePrependedResult {
	entries: ChatTimelineEntry[];
	nextPrependIndex: number;
}

export interface BeginningOfHistoryState {
	hasLoader: boolean;
	persistenceSupported: boolean;
	persistenceEnabled: boolean;
	loadingOlder: boolean;
	loadError: string | null;
	hasMore: boolean;
	visibleCount: number;
	loadedAnyOlderPage: boolean;
	initialFilledLimit: boolean;
}

export function scrollbackTriggerThresholdPx(viewportHeight: number, overridePx?: number): number {
	if (overridePx !== undefined && Number.isFinite(overridePx) && overridePx >= 0) {
		return overridePx;
	}
	const safeViewport = Number.isFinite(viewportHeight) && viewportHeight > 0 ? viewportHeight : 0;
	return Math.max(MIN_SCROLLBACK_TRIGGER_PX, safeViewport);
}

export function resolveBeforeCursor(
	oldestCursor: number | null,
	oldestEntry: ChatTimelineEntry | undefined
): HistoryCursor | null {
	if (oldestCursor !== null && Number.isFinite(oldestCursor)) {
		return { type: 'entry_id', entry_id: oldestCursor };
	}
	if (!oldestEntry) return null;
	return {
		type: 'message',
		kind: oldestEntry.kind,
		message_id: oldestEntry.message_id,
		ts: oldestEntry.ts,
		broadcaster_id: oldestEntry.broadcaster_user_id || null
	};
}

export function preparePrependedEntries(
	incoming: readonly ChatTimelineEntry[],
	existing: readonly ChatTimelineEntry[],
	nextPrependIndex: number
): PreparePrependedResult {
	if (incoming.length === 0) {
		return { entries: [], nextPrependIndex };
	}

	const existingKeys = new Set<string>(
		existing.map((entry) => `${entry.kind}:${entry.message_id}`)
	);
	const seenIncoming = new Set<string>();
	const unique: ChatTimelineEntry[] = [];
	for (const entry of incoming) {
		const key = `${entry.kind}:${entry.message_id}`;
		if (existingKeys.has(key) || seenIncoming.has(key)) continue;
		seenIncoming.add(key);
		unique.push(entry);
	}

	if (unique.length === 0) {
		return { entries: [], nextPrependIndex };
	}

	const baseIndex = nextPrependIndex - unique.length;
	const firstExistingChat = existing.find((entry) => entry.kind === 'chat');
	const incomingChatCount = unique.reduce(
		(count, entry) => count + (entry.kind === 'chat' ? 1 : 0),
		0
	);
	let nextChatSequence = firstExistingChat
		? firstExistingChat.channel_sequence - incomingChatCount
		: 0;

	const prepared = unique.map((entry, offset): ChatTimelineEntry => {
		const index = baseIndex + offset;
		if (entry.kind === 'chat') {
			const channel_sequence = nextChatSequence;
			nextChatSequence += 1;
			return { ...entry, index, channel_sequence };
		}
		return { ...entry, index };
	});

	return {
		entries: prepared,
		nextPrependIndex: baseIndex
	};
}

export function shouldShowBeginningOfHistory(state: BeginningOfHistoryState): boolean {
	return (
		state.hasLoader &&
		state.persistenceSupported &&
		state.persistenceEnabled &&
		!state.loadingOlder &&
		state.loadError === null &&
		!state.hasMore &&
		state.visibleCount > 0 &&
		(state.loadedAnyOlderPage || state.initialFilledLimit)
	);
}

export function computeEffectiveHistoryTotal(state: EffectiveHistoryTotalState): number | null {
	if (!state.persistenceActive || state.persistedTotalCount === null) return null;
	if (!state.hasMore && !state.loadingOlder) return state.visibleCount;
	const baseTotal =
		state.deletedDisplayMode === 'remove' && state.persistedDeletedCount !== null
			? Math.max(0, state.persistedTotalCount - state.persistedDeletedCount)
			: state.persistedTotalCount;
	return Math.max(state.visibleCount, baseTotal);
}

export function formatHistoryCount(loadedCount: number, totalCount: number | null): string {
	if (totalCount !== null && totalCount > loadedCount) {
		return `${loadedCount.toLocaleString()} / ${totalCount.toLocaleString()}`;
	}
	return loadedCount.toLocaleString();
}
