import { describe, expect, it, vi } from 'vitest';
import type { UserCardState } from '#lib/bindings.ts';
import { UserCardSession } from '#lib/chat/user-card-session.ts';

function state(revision: number): UserCardState {
	return {
		provider: 'twitch',
		user_id: '1',
		login: 'maya',
		display_name: 'Maya',
		color: '#9146ff',
		profile_image_url: null,
		profile_url: 'https://www.twitch.tv/maya',
		badges: null,
		channel_id: 'room',
		channel_login: 'room',
		profile_status: 'loading',
		error: null,
		pinned: false,
		chrome: 'compact',
		native_frame: false,
		revision
	};
}

describe('user card session', () => {
	it('subscribes before reading and rejects an older snapshot after a newer event', async () => {
		let receive!: (state: UserCardState) => void;
		const publish = vi.fn();
		const ready = vi.fn(async () => {});
		const unlisten = vi.fn();
		const session = new UserCardSession(
			{
				listen: async (listener) => {
					receive = listener;
					return unlisten;
				},
				snapshot: async () => {
					receive(state(2));
					return state(1);
				},
				ready
			},
			publish
		);
		await session.start();
		expect(publish).toHaveBeenCalledExactlyOnceWith(state(2));
		expect(ready).toHaveBeenCalledOnce();
		session.stop();
		receive(state(3));
		expect(publish).toHaveBeenCalledTimes(1);
		expect(unlisten).toHaveBeenCalledOnce();
	});

	it('cleans up a listener that resolves after the window unmounts', async () => {
		let finish!: (unlisten: () => void) => void;
		const unlisten = vi.fn();
		const snapshot = vi.fn(async () => state(1));
		const ready = vi.fn(async () => {});
		const session = new UserCardSession(
			{
				listen: () =>
					new Promise((resolve) => {
						finish = resolve;
					}),
				snapshot,
				ready
			},
			vi.fn()
		);
		const pending = session.start();
		session.stop();
		finish(unlisten);
		await pending;
		expect(unlisten).toHaveBeenCalledOnce();
		expect(snapshot).not.toHaveBeenCalled();
		expect(ready).not.toHaveBeenCalled();
	});

	it('stays idle when snapshot is null (standby) and invokes ready once on first state event', async () => {
		let receive!: (state: UserCardState) => void;
		const publish = vi.fn();
		const ready = vi.fn(async () => {});
		const onError = vi.fn();
		const unlisten = vi.fn<() => void>();
		const session = new UserCardSession(
			{
				listen: async (listener) => {
					receive = listener;
					return unlisten;
				},
				snapshot: async () => null,
				ready,
				onError
			},
			publish
		);
		await session.start();
		expect(publish).not.toHaveBeenCalled();
		expect(ready).not.toHaveBeenCalled();

		receive(state(1));
		await Promise.resolve();
		expect(publish).toHaveBeenCalledExactlyOnceWith(state(1));
		expect(ready).toHaveBeenCalledOnce();

		receive(state(2));
		await Promise.resolve();
		expect(publish).toHaveBeenCalledTimes(2);
		expect(ready).toHaveBeenCalledOnce();
		expect(onError).not.toHaveBeenCalled();
	});

	it('routes deferred standby ready failures to onError without unhandled rejection', async () => {
		let receive!: (state: UserCardState) => void;
		const failure = new Error('window closed');
		const onError = vi.fn();
		const unlisten = vi.fn<() => void>();
		const session = new UserCardSession(
			{
				listen: async (listener) => {
					receive = listener;
					return unlisten;
				},
				snapshot: async () => null,
				ready: async () => {
					throw failure;
				},
				onError
			},
			vi.fn()
		);
		await session.start();
		receive(state(1));
		await new Promise((resolve) => setTimeout(resolve, 0));
		expect(onError).toHaveBeenCalledExactlyOnceWith(failure);
	});
});
