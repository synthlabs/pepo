import { SvelteSet } from 'svelte/reactivity';
import { acquireSyncedState } from 'tauri-svelte-synced-store';
import {
	commands,
	type ChatRoomRef,
	type SessionNotification,
	type SessionNotificationsState
} from '$lib/bindings';
import { appErrors } from '$lib/errors/controller';

export type NotificationFilter = 'all' | 'mentions' | 'went_live';

export const DEFAULT_SESSION_NOTIFICATIONS: SessionNotificationsState = {
	latest_sequence: 0,
	last_read_sequence: 0,
	seen_sequences: [],
	items: []
};

export function isNotificationUnread(
	sequence: number,
	lastReadSequence: number,
	seenSequences: readonly number[] | ReadonlySet<number> = []
): boolean {
	if (sequence <= lastReadSequence) return false;
	return Array.isArray(seenSequences)
		? !seenSequences.includes(sequence)
		: !(seenSequences as ReadonlySet<number>).has(sequence);
}

export function countUnreadNotifications(state: SessionNotificationsState): number {
	const seen = new SvelteSet(state.seen_sequences ?? []);
	let unread = 0;
	for (const item of state.items) {
		if (isNotificationUnread(item.sequence, state.last_read_sequence, seen)) {
			unread += 1;
		}
	}
	return unread;
}

export function countNotificationsByKind(items: readonly SessionNotification[]): {
	all: number;
	mentions: number;
	wentLive: number;
} {
	let mentions = 0;
	let wentLive = 0;
	for (const item of items) {
		if (item.kind === 'mention') mentions += 1;
		else wentLive += 1;
	}
	return { all: items.length, mentions, wentLive };
}

export function formatAvatarUnreadBadge(count: number): string | null {
	if (count <= 0) return null;
	return count > 9 ? '9+' : String(count);
}

export function formatMenuUnreadBadge(count: number): string | null {
	if (count <= 0) return null;
	return count > 99 ? '99+' : String(count);
}

export function filterSessionNotifications(
	items: readonly SessionNotification[],
	filter: NotificationFilter
): SessionNotification[] {
	const result: SessionNotification[] = [];
	for (let index = items.length - 1; index >= 0; index -= 1) {
		const item = items[index];
		if (filter === 'all') {
			result.push(item);
		} else if (filter === 'mentions' && item.kind === 'mention') {
			result.push(item);
		} else if (filter === 'went_live' && item.kind === 'went_live') {
			result.push(item);
		}
	}
	return result;
}

export const sessionNotifications = acquireSyncedState<SessionNotificationsState>(
	'session_notifications',
	structuredClone(DEFAULT_SESSION_NOTIFICATIONS),
	{ mode: 'delta' }
);

void sessionNotifications.initialized.catch((error) => {
	appErrors.capture(error, {
		source: 'synced-store.session_notifications',
		title: 'Could not sync notifications'
	});
});

export async function markSessionNotificationsRead(upToSequence: number): Promise<void> {
	if (upToSequence <= 0) return;
	try {
		const result = await commands.markSessionNotificationsRead(upToSequence);
		if (result.status === 'error') {
			appErrors.capture(result.error, {
				source: 'notifications.mark_read',
				title: 'Could not update notification read state'
			});
		}
	} catch (error) {
		appErrors.capture(error, {
			source: 'notifications.mark_read',
			title: 'Could not update notification read state'
		});
	}
}

export async function clearSessionNotifications(): Promise<void> {
	try {
		const result = await commands.clearSessionNotifications();
		if (result.status === 'error') {
			appErrors.capture(result.error, {
				source: 'notifications.clear',
				title: 'Could not clear notifications'
			});
		}
	} catch (error) {
		appErrors.capture(error, {
			source: 'notifications.clear',
			title: 'Could not clear notifications'
		});
	}
}

export async function setLiveChatVisibility(room: ChatRoomRef | null): Promise<void> {
	try {
		const result = await commands.setLiveChatVisibility(room);
		if (result.status === 'error') {
			appErrors.capture(result.error, {
				source: 'notifications.live_visibility',
				title: 'Could not update chat visibility'
			});
		}
	} catch (error) {
		appErrors.capture(error, {
			source: 'notifications.live_visibility',
			title: 'Could not update chat visibility'
		});
	}
}
