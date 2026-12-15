import { describe, expect, it, vi } from 'vitest';
import type { SessionNotification, SessionNotificationsState } from '$lib/bindings';
import { createSyncedStoreMock, MockChannel } from '../../support/unit/synced-store-mock';

const native = vi.hoisted(() => ({
	mock: null as ReturnType<typeof createSyncedStoreMock> | null,
	markReadCalls: [] as number[],
	clearCalls: 0,
	visibilityCalls: [] as Array<{ provider: string; login: string } | null>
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
		const result = await native.mock.invoke(command, args as never);
		if (result === undefined) throw new Error(`Unexpected command ${command}`);
		return result;
	}
}));

import {
	clearSessionNotifications,
	countNotificationsByKind,
	countUnreadNotifications,
	filterSessionNotifications,
	formatAvatarUnreadBadge,
	formatMenuUnreadBadge,
	isNotificationUnread,
	markSessionNotificationsRead,
	setLiveChatVisibility
} from '$lib/stores/notifications.svelte';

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

function makeWentLive(sequence: number): SessionNotification {
	return {
		kind: 'went_live',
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
			items: [makeMention(1), makeWentLive(2), makeMention(3), makeMention(4)]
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
		const items = [makeMention(1), makeWentLive(2), makeMention(3)];
		expect(countNotificationsByKind(items)).toEqual({ all: 3, mentions: 2, wentLive: 1 });
		expect(filterSessionNotifications(items, 'all').map((item) => item.sequence)).toEqual([
			3, 2, 1
		]);
		expect(filterSessionNotifications(items, 'mentions').map((item) => item.sequence)).toEqual([
			3, 1
		]);
		expect(filterSessionNotifications(items, 'went_live').map((item) => item.sequence)).toEqual([
			2
		]);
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
	});
});
