import { afterEach, describe, expect, it, vi } from 'vitest';
import type { ChatFeedContext, ChatRoomInfo, FeedFrame } from '$lib/bindings';
import {
	openRoomFeed,
	openUserHistoryFeed,
	type RoomFeedTransport,
	type UserHistoryFeedTransport
} from '$lib/chat/feed';
import { UserDirectory } from '$lib/chat/users.svelte';

function fixture() {
	const receivers: ((frame: FeedFrame) => void)[] = [];
	const complete: ((info: ChatRoomInfo) => void)[] = [];
	const transport: RoomFeedTransport = {
		context: vi.fn(async () => ({ epoch: 'page' })),
		subscribe: vi.fn((_channel, _request, receive) => {
			receivers.push(receive);
			return new Promise<ChatRoomInfo>((resolve) => complete.push(resolve));
		}),
		acknowledge: vi.fn(async () => {}),
		unsubscribe: vi.fn(async () => {})
	};
	return { transport, receivers, complete };
}
function frame(cursor: number): FeedFrame {
	return { cursor, event: { type: 'snapshot', messages: [] } };
}
async function open(f: ReturnType<typeof fixture>, channel = 'a', receive = vi.fn()) {
	const room = openRoomFeed({ provider: 'twitch', login: channel }, receive, f.transport);
	await Promise.resolve();
	return room;
}
const requestMatcher = { epoch: 'page', revision: expect.any(Number) };

afterEach(() => {
	vi.useRealTimers();
});
describe('room feed lifetime and backpressure', () => {
	it('applies background metadata before delivery, acknowledges it, and ignores disposed updates', async () => {
		vi.useFakeTimers();
		const f = fixture();
		const users = new UserDirectory();
		const receive = vi.fn(() => expect(users.get(null, 'maya')?.display_name).toBe('마야'));
		const room = openRoomFeed({ provider: 'twitch', login: 'a' }, receive, f.transport, users);
		await Promise.resolve();
		const update: FeedFrame = {
			cursor: 1,
			event: { type: 'users' },
			users: {
				type: 'delta',
				removed: [],
				upserts: [{ user_id: '1', login: 'maya', display_name: '마야', color: '#123456' }]
			}
		};
		f.receivers[0](update);
		expect(receive).toHaveBeenCalledExactlyOnceWith(update);
		await vi.advanceTimersByTimeAsync(16);
		expect(f.transport.acknowledge).toHaveBeenCalledWith(requestMatcher, 1);
		room.dispose();
		f.receivers[0]({ cursor: 2, event: { type: 'users' }, users: { type: 'snapshot', users: [] } });
		expect(users.get(null, 'maya')?.display_name).toBe('마야');
	});
	it('delivers typed removal effects independently of timeline notices and acknowledges them', async () => {
		vi.useFakeTimers();
		const f = fixture();
		const receive = vi.fn();
		const room = await open(f, 'a', receive);
		const removal: FeedFrame = {
			cursor: 1,
			event: {
				type: 'moderation',
				event: {
					notification_id: 'notification-id',
					ts: '2026-11-14T21:23:10Z',
					broadcaster_user_id: '123',
					broadcaster_user_login: 'a',
					broadcaster_user_name: 'A',
					action: {
						type: 'message_deleted',
						message_id: 'deleted-message-id',
						target: { user_id: '456', login: 'viewer', display_name: 'Viewer' }
					}
				}
			}
		};
		f.receivers[0](removal);
		expect(receive).toHaveBeenCalledExactlyOnceWith(removal);
		await vi.advanceTimersByTimeAsync(16);
		expect(f.transport.acknowledge).toHaveBeenCalledExactlyOnceWith(requestMatcher, 1);
		room.dispose();
	});
	it('installs its receiver before readiness and acknowledges cumulatively', async () => {
		vi.useFakeTimers();
		const f = fixture();
		const receive = vi.fn();
		const room = await open(f, 'a', receive);
		f.receivers[0](frame(1));
		f.receivers[0](frame(2));
		expect(receive).toHaveBeenCalledTimes(2);
		expect(f.transport.acknowledge).not.toHaveBeenCalled();
		await vi.advanceTimersByTimeAsync(16);
		expect(f.transport.acknowledge).toHaveBeenCalledExactlyOnceWith(requestMatcher, 2);
		room.dispose();
	});
	it('acknowledges busy streams before their window fills', async () => {
		const f = fixture();
		const room = await open(f);
		for (let cursor = 1; cursor <= 32; cursor++) f.receivers[0](frame(cursor));
		expect(f.transport.acknowledge).toHaveBeenCalledWith(requestMatcher, 32);
		room.dispose();
	});
	it('uses increasing revisions and ignores old delivery during A to B to A navigation', async () => {
		const f = fixture();
		const receives = [vi.fn(), vi.fn(), vi.fn()];
		const a = await open(f, 'a', receives[0]);
		a.dispose();
		const b = await open(f, 'b', receives[1]);
		b.dispose();
		const nextA = await open(f, 'a', receives[2]);
		f.receivers.forEach((receive, index) => receive(frame(index + 1)));
		expect(receives[0]).not.toHaveBeenCalled();
		expect(receives[1]).not.toHaveBeenCalled();
		expect(receives[2]).toHaveBeenCalledOnce();
		const requests = vi.mocked(f.transport.subscribe).mock.calls.map((call) => call[1]);
		expect(requests[0].revision).toBeLessThan(requests[1].revision);
		expect(requests[1].revision).toBeLessThan(requests[2].revision);
		expect(f.transport.unsubscribe).toHaveBeenCalledTimes(2);
		nextA.dispose();
	});
	it('cancels acknowledgement timers and disposes only once', async () => {
		vi.useFakeTimers();
		const f = fixture();
		const room = await open(f);
		f.receivers[0](frame(1));
		room.dispose();
		room.dispose();
		await vi.advanceTimersByTimeAsync(100);
		expect(f.transport.acknowledge).not.toHaveBeenCalled();
		expect(f.transport.unsubscribe).toHaveBeenCalledOnce();
	});
	it('cleans up its subscription on renderer reload', async () => {
		const f = fixture();
		const room = await open(f);
		window.dispatchEvent(new Event('beforeunload'));
		expect(f.transport.unsubscribe).toHaveBeenCalledOnce();
		room.dispose();
	});
	it('ignores stale frames without acknowledging them', async () => {
		vi.useFakeTimers();
		const f = fixture();
		const receive = vi.fn();
		const room = await open(f, 'a', receive);
		f.receivers[0](frame(2));
		f.receivers[0](frame(1));
		await vi.advanceTimersByTimeAsync(16);
		expect(receive).toHaveBeenCalledOnce();
		expect(f.transport.acknowledge).toHaveBeenCalledWith(requestMatcher, 2);
		room.dispose();
	});
	it('cancels before context arrives without starting a subscription', async () => {
		const f = fixture();
		let resolve!: (context: ChatFeedContext) => void;
		vi.mocked(f.transport.context).mockImplementation(
			() =>
				new Promise((done) => {
					resolve = done;
				})
		);
		const room = openRoomFeed({ provider: 'twitch', login: 'a' }, vi.fn(), f.transport);
		room.dispose();
		resolve({ epoch: 'page' });
		await expect(room.ready).rejects.toThrow('subscription canceled');
		expect(f.transport.subscribe).not.toHaveBeenCalled();
		expect(f.transport.unsubscribe).toHaveBeenCalledExactlyOnceWith(requestMatcher);
	});
	it('keeps the original revision when context responses arrive in reverse order', async () => {
		const f = fixture();
		const contexts: ((context: ChatFeedContext) => void)[] = [];
		vi.mocked(f.transport.context).mockImplementation(
			() => new Promise((resolve) => contexts.push(resolve))
		);
		const first = openRoomFeed({ provider: 'twitch', login: 'a' }, vi.fn(), f.transport);
		const second = openRoomFeed({ provider: 'twitch', login: 'b' }, vi.fn(), f.transport);
		contexts[1]({ epoch: 'page' });
		await Promise.resolve();
		contexts[0]({ epoch: 'page' });
		await Promise.resolve();
		const calls = vi.mocked(f.transport.subscribe).mock.calls;
		expect(calls[0][0]).toEqual({ provider: 'twitch', login: 'b' });
		expect(calls[1][0]).toEqual({ provider: 'twitch', login: 'a' });
		expect(calls[0][1].revision).toBeGreaterThan(calls[1][1].revision);
		first.dispose();
		second.dispose();
	});
	it('returns subscription failures through readiness without delivering an error frame', async () => {
		const f = fixture();
		const receive = vi.fn();
		vi.mocked(f.transport.subscribe).mockRejectedValue(new Error('channel not found'));
		const room = openRoomFeed({ provider: 'twitch', login: 'unknown' }, receive, f.transport);
		await expect(room.ready).rejects.toThrow('channel not found');
		expect(receive).not.toHaveBeenCalled();
		room.dispose();
	});
});

describe('user history feed lifetime and backpressure', () => {
	function historyFixture() {
		const receivers: ((frame: FeedFrame) => void)[] = [];
		const transport: UserHistoryFeedTransport = {
			context: vi.fn(async () => ({ epoch: 'card' })),
			subscribe: vi.fn(async (_scope, _target, _request, receive) => {
				receivers.push(receive);
			}),
			acknowledge: vi.fn(async () => {}),
			unsubscribe: vi.fn(async () => {})
		};
		return { transport, receivers };
	}

	it('forwards scope, target, user directory updates, acknowledgements, and disposal', async () => {
		vi.useFakeTimers();
		const f = historyFixture();
		const users = new UserDirectory();
		const receive = vi.fn();
		const scope = {
			type: 'channel' as const,
			provider: 'twitch',
			channel_id: 'c1',
			channel_login: 'room1'
		};
		const target = { user_id: 'u1', login: 'maya' };
		const feed = openUserHistoryFeed(scope, target, receive, f.transport, users);
		await feed.ready;
		expect(f.transport.subscribe).toHaveBeenCalledWith(
			scope,
			target,
			{ epoch: 'card', revision: expect.any(Number) },
			expect.any(Function)
		);
		const snapshot: FeedFrame = {
			cursor: 3,
			event: { type: 'snapshot', messages: [] },
			users: {
				type: 'snapshot',
				users: [{ user_id: 'u2', login: 'bob', display_name: 'Bob', color: '#00ff00' }]
			}
		};
		f.receivers[0](snapshot);
		expect(users.get('u2', 'bob')?.display_name).toBe('Bob');
		expect(receive).toHaveBeenCalledExactlyOnceWith(snapshot);
		await vi.advanceTimersByTimeAsync(16);
		expect(f.transport.acknowledge).toHaveBeenCalledExactlyOnceWith(
			{ epoch: 'card', revision: expect.any(Number) },
			3
		);
		feed.dispose();
		expect(f.transport.unsubscribe).toHaveBeenCalledOnce();
		f.receivers[0]({ cursor: 4, event: { type: 'snapshot', messages: [] } });
		expect(receive).toHaveBeenCalledOnce();
	});
});
