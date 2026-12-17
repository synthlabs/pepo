import { describe, expect, it, vi } from 'vitest';
import type { SessionNotification, SessionNotificationsState } from '#lib/bindings.ts';
import { createSyncedStoreMock, MockChannel } from '../../support/unit/synced-store-mock';

const native = vi.hoisted(() => ({
	mock: null as ReturnType<typeof createSyncedStoreMock> | null,
	markReadCalls: [] as number[],
	clearCalls: 0,
	visibilityCalls: [] as Array<{ provider: string; login: string } | null>,
	pendingChannel: null as { provider: string; channel_login: string } | null
}));

vi.mock('@tauri-apps/api/core', () => ({
	Channel: MockChannel,
	invoke: async (command: string, args: Record<string, unknown>) => {
		if (!native.mock) {
			native.mock = createSyncedStoreMock();
		}
		if (command === 'mark_session_notifications_read') {
			native.markReadCalls.push(Number(args.upToSequence));
			return null;
		}
		if (command === 'clear_session_notifications') {
			native.clearCalls += 1;
			return null;
		}
		if (command === 'set_live_chat_visibility') {
			native.visibilityCalls.push(
				(args.room as { provider: string; login: string } | null) ?? null
			);
			return null;
		}
		if (command === 'take_pending_notification_channel') {
			const next = native.pendingChannel;
			native.pendingChannel = null;
			return next;
		}
		const result = await native.mock.invoke(command, args as never);
		if (result === undefined) throw new Error(`Unexpected command ${command}`);
		return result;
	}
}));

import {
	bindDesktopNotificationNavigation,
	clearSessionNotifications,
	countNotificationsByKind,
	countUnreadNotifications,
	DESKTOP_NOTIFICATION_ACTION_EVENT,
	filterSessionNotifications,
	formatAvatarUnreadBadge,
	formatMenuUnreadBadge,
	isNotificationUnread,
	markSessionNotificationsRead,
	setLiveChatVisibility,
	takePendingNotificationChannel
} from '#lib/stores/notifications.svelte.ts';

function makeMention(sequence: number): SessionNotification {
	return {
		kind: 'mention',
		sequence,
		provider: 'twitch',
		timestamp: '2026-12-13T12:00:00Z',
		formatted_time: '12:00 PM',
		channel_id: '1',
		channel_login: 'maya',
		channel_display_name: 'Maya',
		sender_id: '2',
		sender_login: 'alex',
		sender_name: 'Alex',
		sender_color: '#ff66aa',
		badges: [],
		message_id: `m-${sequence}`,
		text: 'hey @jerod',
		fragments: [{ Text: { index: 0, text: 'hey @jerod' } }]
	};
}

function makeGoLive(sequence: number): SessionNotification {
	return {
		kind: 'go_live',
		sequence,
		provider: 'twitch',
		timestamp: '2026-12-13T12:01:00Z',
		formatted_time: '12:01 PM',
		channel_id: '3',
		channel_login: 'luna',
		channel_display_name: 'Luna',
		profile_image_url: '',
		stream_id: `s-${sequence}`,
		title: 'Late night stream',
		game_name: 'Hollow Knight',
		started_at: '2026-12-13T12:01:00Z'
	};
}

describe('notifications store helpers', () => {
	it('counts unread items strictly above last_read_sequence and excludes individually seen mentions', () => {
		const state: SessionNotificationsState = {
			latest_sequence: 4,
			last_read_sequence: 0,
			seen_sequences: [3],
			items: [makeMention(1), makeGoLive(2), makeMention(3), makeMention(4)]
		};
		expect(isNotificationUnread(1, 0, state.seen_sequences)).toBe(true);
		expect(isNotificationUnread(2, 0, state.seen_sequences)).toBe(true);
		expect(isNotificationUnread(3, 0, state.seen_sequences)).toBe(false);
		expect(isNotificationUnread(4, 0, state.seen_sequences)).toBe(true);
		expect(countUnreadNotifications(state)).toBe(3);
		expect(countUnreadNotifications({ ...state, last_read_sequence: 2 })).toBe(1);
		expect(countUnreadNotifications({ ...state, last_read_sequence: 4, seen_sequences: [] })).toBe(
			0
		);
		expect(
			countUnreadNotifications({
				latest_sequence: 0,
				last_read_sequence: 0,
				seen_sequences: [],
				items: []
			})
		).toBe(0);
	});

	it('counts items by kind and filters newest-first', () => {
		const items = [makeMention(1), makeGoLive(2), makeMention(3)];
		expect(countNotificationsByKind(items)).toEqual({ all: 3, mentions: 2, goLive: 1 });
		expect(filterSessionNotifications(items, 'all').map((item) => item.sequence)).toEqual([
			3, 2, 1
		]);
		expect(filterSessionNotifications(items, 'mentions').map((item) => item.sequence)).toEqual([
			3, 1
		]);
		expect(filterSessionNotifications(items, 'go_live').map((item) => item.sequence)).toEqual([2]);
	});

	it('formats avatar (9+) and menu (99+) unread count badges', () => {
		expect(formatAvatarUnreadBadge(0)).toBeNull();
		expect(formatAvatarUnreadBadge(-2)).toBeNull();
		expect(formatAvatarUnreadBadge(1)).toBe('1');
		expect(formatAvatarUnreadBadge(9)).toBe('9');
		expect(formatAvatarUnreadBadge(10)).toBe('9+');

		expect(formatMenuUnreadBadge(0)).toBeNull();
		expect(formatMenuUnreadBadge(12)).toBe('12');
		expect(formatMenuUnreadBadge(99)).toBe('99');
		expect(formatMenuUnreadBadge(100)).toBe('99+');
	});

	it('invokes native read, clear, and live visibility commands', async () => {
		native.markReadCalls = [];
		native.clearCalls = 0;
		native.visibilityCalls = [];

		await markSessionNotificationsRead(0);
		expect(native.markReadCalls).toEqual([]);

		await markSessionNotificationsRead(7);
		expect(native.markReadCalls).toEqual([7]);

		await clearSessionNotifications();
		expect(native.clearCalls).toBe(1);

		await setLiveChatVisibility({ provider: 'twitch', login: 'maya' });
		await setLiveChatVisibility(null);
		expect(native.visibilityCalls).toEqual([{ provider: 'twitch', login: 'maya' }, null]);

		native.pendingChannel = { provider: 'twitch', channel_login: 'luna' };
		expect(await takePendingNotificationChannel()).toEqual({
			provider: 'twitch',
			channel_login: 'luna'
		});
		expect(await takePendingNotificationChannel()).toBeNull();
	});

	it('drains pending notification clicks on mount, handles live clicks, coalesces overlaps, and cleans up early unmounts', async () => {
		const opened: Array<{ provider: string; channel_login: string }> = [];
		const listeners = new Map<string, () => void>();
		const unlistenSpy = vi.fn();

		const queue: Array<{ provider: string; channel_login: string } | null> = [
			{ provider: 'twitch', channel_login: 'maya' },
			{ provider: 'twitch', channel_login: 'luna' },
			{ provider: 'twitch', channel_login: 'alex' }
		];

		const inFlight: { release: (() => void) | null } = { release: null };
		const takePending = vi.fn(async () => {
			const next = queue.shift() ?? null;
			if (next?.channel_login === 'luna') {
				await new Promise<void>((resolve) => {
					inFlight.release = resolve;
				});
			}
			return next;
		});

		const dispose = bindDesktopNotificationNavigation({
			listen: async (event, handler) => {
				listeners.set(event, handler);
				return () => {
					listeners.delete(event);
					unlistenSpy();
				};
			},
			takePending,
			openChannel: (target) => opened.push(target)
		});

		const flushMicrotasks = async () => {
			for (let pass = 0; pass < 6; pass++) {
				await Promise.resolve();
			}
		};

		await flushMicrotasks();
		expect(opened).toEqual([{ provider: 'twitch', channel_login: 'maya' }]);
		expect(listeners.has(DESKTOP_NOTIFICATION_ACTION_EVENT)).toBe(true);

		// Fire two click events while the first drain is still awaiting takePending.
		listeners.get(DESKTOP_NOTIFICATION_ACTION_EVENT)?.();
		listeners.get(DESKTOP_NOTIFICATION_ACTION_EVENT)?.();
		await flushMicrotasks();
		inFlight.release?.();
		await flushMicrotasks();
		expect(opened).toEqual([
			{ provider: 'twitch', channel_login: 'maya' },
			{ provider: 'twitch', channel_login: 'luna' },
			{ provider: 'twitch', channel_login: 'alex' }
		]);

		dispose();
		expect(unlistenSpy).toHaveBeenCalledTimes(1);

		// Early unmount before listen() resolves still calls the returned unlisten and skips draining.
		let resolveLateListen!: (stop: () => void) => void;
		const lateStop = vi.fn();
		const lateTake = vi.fn(async () => ({ provider: 'twitch', channel_login: 'late' }));
		const disposeEarly = bindDesktopNotificationNavigation({
			listen: () =>
				new Promise((resolve) => {
					resolveLateListen = resolve;
				}),
			takePending: lateTake,
			openChannel: (target) => opened.push(target)
		});
		disposeEarly();
		resolveLateListen(lateStop);
		await flushMicrotasks();
		expect(lateStop).toHaveBeenCalledTimes(1);
		expect(lateTake).not.toHaveBeenCalled();
	});
});
