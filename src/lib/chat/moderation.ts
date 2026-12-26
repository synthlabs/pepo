import type {
	ChannelMessage,
	ChatTimelineEntry,
	DeletedMessageDisplayMode,
	ModerationEvent,
	ModerationUser
} from '#lib/bindings.ts';

export interface ModerationApplyOptions {
	clearOnChatCleared: boolean;
}

export interface ModerationApplyResult {
	entries: ChatTimelineEntry[];
	changed: boolean;
	affectedMessageIds: string[];
	affectedIndices: number[];
	removedEntries: ChatTimelineEntry[];
	newlyDeletedCount: number;
	clearedChannel: boolean;
}

export function isDeletedChatMessage(entry: ChatTimelineEntry): boolean {
	return entry.kind === 'chat' && Boolean(entry.deleted);
}

export function matchesModerationChannel(
	entry: Pick<ChatTimelineEntry, 'broadcaster_user_id' | 'broadcaster_user_login'>,
	event: Pick<ModerationEvent, 'broadcaster_user_id' | 'broadcaster_user_login'>
): boolean {
	if (event.broadcaster_user_id && entry.broadcaster_user_id) {
		return entry.broadcaster_user_id === event.broadcaster_user_id;
	}
	return (
		Boolean(event.broadcaster_user_login) &&
		Boolean(entry.broadcaster_user_login) &&
		entry.broadcaster_user_login.toLowerCase() === event.broadcaster_user_login.toLowerCase()
	);
}

export function matchesModerationUser(
	message: Pick<ChannelMessage, 'chatter_user_id' | 'chatter_user_login'>,
	target: Pick<ModerationUser, 'user_id' | 'login'>
): boolean {
	if (target.user_id && message.chatter_user_id) {
		return message.chatter_user_id === target.user_id;
	}
	const messageLogin = message.chatter_user_login;
	return Boolean(
		target.login && messageLogin && messageLogin.toLowerCase() === target.login.toLowerCase()
	);
}

export function applyModerationToEntries(
	entries: readonly ChatTimelineEntry[],
	event: ModerationEvent,
	options: ModerationApplyOptions
): ModerationApplyResult {
	const affectedMessageIds: string[] = [];
	const affectedIndices: number[] = [];
	const removedEntries: ChatTimelineEntry[] = [];
	let newlyDeletedCount = 0;

	if (event.action.type === 'chat_cleared') {
		if (!options.clearOnChatCleared) {
			return {
				entries: entries as ChatTimelineEntry[],
				changed: false,
				affectedMessageIds,
				affectedIndices,
				removedEntries,
				newlyDeletedCount: 0,
				clearedChannel: false
			};
		}

		const kept: ChatTimelineEntry[] = [];
		for (const entry of entries) {
			if (matchesModerationChannel(entry, event)) {
				removedEntries.push(entry);
				affectedMessageIds.push(entry.message_id);
				affectedIndices.push(entry.index);
			} else {
				kept.push(entry);
			}
		}

		if (removedEntries.length === 0) {
			return {
				entries: entries as ChatTimelineEntry[],
				changed: false,
				affectedMessageIds,
				affectedIndices,
				removedEntries,
				newlyDeletedCount: 0,
				clearedChannel: true
			};
		}

		return {
			entries: kept,
			changed: true,
			affectedMessageIds,
			affectedIndices,
			removedEntries,
			newlyDeletedCount: 0,
			clearedChannel: true
		};
	}

	let next: ChatTimelineEntry[] | null = null;
	for (let i = 0; i < entries.length; i++) {
		const entry = entries[i];
		if (entry.kind !== 'chat' || !matchesModerationChannel(entry, event)) continue;

		const matches =
			event.action.type === 'message_deleted'
				? entry.message_id === event.action.message_id
				: matchesModerationUser(entry, event.action.target);

		if (!matches) continue;

		affectedMessageIds.push(entry.message_id);
		affectedIndices.push(entry.index);

		if (!entry.deleted) {
			if (!next) next = entries.slice();
			next[i] = { ...entry, deleted: true };
			newlyDeletedCount += 1;
		}
	}

	return {
		entries: next ?? (entries as ChatTimelineEntry[]),
		changed: next !== null,
		affectedMessageIds,
		affectedIndices,
		removedEntries,
		newlyDeletedCount,
		clearedChannel: false
	};
}

export function filterVisibleEntries(
	entries: readonly ChatTimelineEntry[],
	mode: DeletedMessageDisplayMode
): ChatTimelineEntry[] {
	if (mode !== 'remove') return entries as ChatTimelineEntry[];
	let hasDeleted = false;
	for (const entry of entries) {
		if (isDeletedChatMessage(entry)) {
			hasDeleted = true;
			break;
		}
	}
	if (!hasDeleted) return entries as ChatTimelineEntry[];
	return entries.filter((entry) => !isDeletedChatMessage(entry));
}

export function hasVisibleTranslation(
	entry: ChatTimelineEntry,
	mode: DeletedMessageDisplayMode,
	revealedIndices: ReadonlySet<number>
): boolean {
	if (entry.kind !== 'chat' || !entry.translation) return false;
	if (!entry.deleted) return true;
	if (mode === 'remove') return false;
	if (mode === 'marker') return revealedIndices.has(entry.index);
	return true;
}
