import { SvelteSet } from 'svelte/reactivity';
import { acquireSyncedState } from 'tauri-svelte-synced-store';
import {
	commands,
	type ChatRoomRef,
	type NotificationChannelTarget,
	type SessionNotification,
	type SessionNotificationsState
} from '#lib/bindings.ts';
import { appErrors } from '#lib/errors/controller.ts';

export type NotificationFilter = 'all' | 'mentions' | 'go_live';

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
	goLive: number;
} {
	let mentions = 0;
	let goLive = 0;
	for (const item of items) {
		if (item.kind === 'mention') mentions += 1;
		else goLive += 1;
	}
	return { all: items.length, mentions, goLive };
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
		} else if (filter === 'go_live' && item.kind === 'go_live') {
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

export const DESKTOP_NOTIFICATION_ACTION_EVENT = 'desktop_notification_action';

export async function takePendingNotificationChannel(): Promise<NotificationChannelTarget | null> {
	try {
		return await commands.takePendingNotificationChannel();
	} catch (error) {
		appErrors.capture(error, {
			source: 'notifications.desktop_click',
			title: 'Could not open notification channel'
		});
		return null;
	}
}

export interface DesktopNotificationNavigationOptions {
	listen: (event: string, handler: () => void) => Promise<() => void>;
	takePending: () => Promise<NotificationChannelTarget | null>;
	openChannel: (target: NotificationChannelTarget) => void;
}

export function bindDesktopNotificationNavigation({
	listen,
	takePending,
	openChannel
}: DesktopNotificationNavigationOptions): () => void {
	let disposed = false;
	let draining = false;
	let drainAgain = false;
	let unlisten: (() => void) | null = null;

	async function drain() {
		if (disposed) return;
		if (draining) {
			drainAgain = true;
			return;
		}
		draining = true;
		try {
			do {
				drainAgain = false;
				const target = await takePending();
				if (disposed) return;
				if (target) {
					openChannel(target);
				}
			} while (drainAgain && !disposed);
		} finally {
			draining = false;
		}
	}

	void listen(DESKTOP_NOTIFICATION_ACTION_EVENT, () => {
		void drain();
	})
		.then((stop) => {
			if (disposed) {
				stop();
				return;
			}
			unlisten = stop;
			void drain();
		})
		.catch((error) => {
			if (disposed) return;
			appErrors.capture(error, {
				source: 'notifications.desktop_click',
				title: 'Could not listen for desktop notification clicks'
			});
		});

	return () => {
		disposed = true;
		unlisten?.();
		unlisten = null;
	};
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
