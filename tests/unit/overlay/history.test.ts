import { describe, expect, it, vi } from 'vitest';
import {
	OverlayHistoryBridge,
	readOverlayHistoryToken,
	type OverlayHistoryAdapter
} from '#lib/overlay/history.ts';

function createFakeHistory() {
	const entries: Array<{ url: string; state: App.PageState }> = [
		{ url: '/app/chat/twitch/maya', state: {} }
	];
	let index = 0;
	let observe: (state: App.PageState) => void;
	const adapter: OverlayHistoryAdapter = {
		async push(state) {
			entries.splice(index + 1);
			entries.push({ url: entries[index].url, state });
			index = entries.length - 1;
			return true;
		},
		back() {
			if (index <= 0) return;
			index -= 1;
			const targetState = entries[index].state;
			queueMicrotask(() => observe(targetState));
		}
	};

	return {
		adapter,
		bind(bridge: OverlayHistoryBridge) {
			observe = (state) => bridge.observe(state);
		},
		get entries() {
			return entries;
		},
		get index() {
			return index;
		},
		get current() {
			return entries[index];
		},
		pushRoute(url: string) {
			entries.splice(index + 1);
			entries.push({ url, state: {} });
			index = entries.length - 1;
		},
		userBack() {
			if (index <= 0) return false;
			index -= 1;
			observe(entries[index].state);
			return true;
		},
		userForward() {
			if (index >= entries.length - 1) return false;
			index += 1;
			observe(entries[index].state);
			return true;
		}
	};
}

async function flushMicrotasks(count = 8) {
	for (let i = 0; i < count; i++) {
		await Promise.resolve();
	}
}

describe('OverlayHistoryBridge', () => {
	it('reads only valid public page state markers', () => {
		expect(readOverlayHistoryToken(null)).toBeNull();
		expect(readOverlayHistoryToken({})).toBeNull();
		expect(readOverlayHistoryToken({ pepoOverlayHistory: { token: 3 } })).toBe(3);
		expect(readOverlayHistoryToken({ pepoOverlayHistory: { token: 'invalid' } })).toBeNull();
	});

	it('maintains a single sentinel across multi-step Back and truncates forward history', async () => {
		const fake = createFakeHistory();
		fake.pushRoute('/app/chat/twitch/luna');
		expect(fake.index).toBe(1);

		let depth = 3;
		const onBack = vi.fn(() => {
			depth -= 1;
			return depth > 0;
		});

		const bridge = new OverlayHistoryBridge({ adapter: fake.adapter, onBack });
		fake.bind(bridge);
		expect(bridge.arm()).toBe(true);
		expect(bridge.armed).toBe(true);
		expect(fake.entries).toHaveLength(3);
		expect(fake.index).toBe(2);

		// Calling arm() again while already armed does not push duplicate history entries.
		expect(bridge.arm()).toBe(true);
		expect(fake.entries).toHaveLength(3);

		// First Back unwinds 3 -> 2 and re-arms sentinel in place (no forward entry).
		await flushMicrotasks();
		fake.userBack();
		expect(onBack).toHaveBeenCalledTimes(1);
		expect(depth).toBe(2);
		expect(bridge.armed).toBe(true);
		expect(fake.index).toBe(2);
		expect(fake.entries).toHaveLength(3);
		expect(fake.userForward()).toBe(false);

		// Second Back unwinds 2 -> 1 via requestBack() (header Back button path).
		expect(bridge.requestBack()).toBe(true);
		await flushMicrotasks();
		expect(onBack).toHaveBeenCalledTimes(2);
		expect(depth).toBe(1);
		expect(bridge.armed).toBe(true);
		expect(fake.index).toBe(2);

		// Final Back unwinds 1 -> 0 and settles cleanly on underlying route (index 1).
		await flushMicrotasks();
		fake.userBack();
		expect(onBack).toHaveBeenCalledTimes(3);
		expect(depth).toBe(0);
		expect(bridge.armed).toBe(false);
		expect(fake.index).toBe(1);
		expect(fake.current.url).toBe('/app/chat/twitch/luna');

		// Next Back navigates away from underlying route cleanly.
		await flushMicrotasks();
		fake.userBack();
		expect(onBack).toHaveBeenCalledTimes(3);
		expect(fake.index).toBe(0);
		expect(fake.current.url).toBe('/app/chat/twitch/maya');

		bridge.dispose();
	});

	it('disarms cleanly on direct dismissal and ignores Forward into a stale sentinel', async () => {
		const fake = createFakeHistory();
		const onBack = vi.fn(() => false);
		const bridge = new OverlayHistoryBridge({ adapter: fake.adapter, onBack });
		fake.bind(bridge);

		bridge.arm();
		expect(fake.index).toBe(1);

		await bridge.disarm();
		expect(bridge.armed).toBe(false);
		expect(fake.index).toBe(0);
		expect(onBack).not.toHaveBeenCalled();

		// Pressing Forward lands on stale sentinel (index 1) and bounces right back to index 0 without calling onBack.
		expect(fake.userForward()).toBe(true);
		await flushMicrotasks();
		expect(onBack).not.toHaveBeenCalled();
		expect(bridge.armed).toBe(false);
		expect(fake.index).toBe(0);

		bridge.dispose();
	});

	it('waits for disarm before running explicit navigation in afterDisarm', async () => {
		const fake = createFakeHistory();
		const onBack = vi.fn(() => false);
		const bridge = new OverlayHistoryBridge({ adapter: fake.adapter, onBack });
		fake.bind(bridge);

		bridge.arm();
		expect(fake.index).toBe(1);

		const navigated = vi.fn(() => {
			fake.pushRoute('/app/chat/twitch/luna');
		});
		bridge.afterDisarm(navigated);
		expect(navigated).not.toHaveBeenCalled();

		await flushMicrotasks();
		expect(navigated).toHaveBeenCalledOnce();
		expect(fake.entries.map((entry) => entry.url)).toEqual([
			'/app/chat/twitch/maya',
			'/app/chat/twitch/luna'
		]);
		expect(fake.index).toBe(1);

		// One Back press returns straight to /maya with zero stale sentinel entries.
		await flushMicrotasks();
		fake.userBack();
		expect(onBack).not.toHaveBeenCalled();
		expect(fake.index).toBe(0);
		expect(fake.current.url).toBe('/app/chat/twitch/maya');

		bridge.dispose();
	});

	it('skips stale sentinel left behind after an unmanaged route change', async () => {
		const fake = createFakeHistory();
		const onBack = vi.fn(() => false);
		const bridge = new OverlayHistoryBridge({ adapter: fake.adapter, onBack });
		fake.bind(bridge);

		bridge.arm();
		fake.pushRoute('/app/chat/twitch/luna');
		bridge.invalidate();

		// Back from /luna hits stale sentinel at index 1 and bounces cleanly to index 0 (/maya).
		await flushMicrotasks();
		fake.userBack();
		await flushMicrotasks();
		expect(onBack).not.toHaveBeenCalled();
		expect(fake.index).toBe(0);
		expect(fake.current.url).toBe('/app/chat/twitch/maya');

		bridge.dispose();
	});

	it('defers dismissal until the shallow push has succeeded', async () => {
		const push = Promise.withResolvers<boolean>();
		const back = vi.fn();
		const bridge = new OverlayHistoryBridge({
			adapter: { push: () => push.promise, back },
			onBack: () => false
		});
		bridge.arm();
		const done = bridge.disarm();
		expect(back).not.toHaveBeenCalled();
		push.resolve(true);
		await flushMicrotasks();
		expect(back).toHaveBeenCalledOnce();
		bridge.observe({});
		await done;
		expect(bridge.armed).toBe(false);
	});

	it('does not back out of the channel when a pending push fails or is invalidated', async () => {
		for (const invalidate of [true, false]) {
			const push = Promise.withResolvers<boolean>();
			const back = vi.fn();
			const bridge = new OverlayHistoryBridge({
				adapter: { push: () => push.promise, back },
				onBack: () => false
			});
			bridge.arm();
			const done = bridge.disarm();
			if (invalidate) {
				bridge.invalidate();
				push.resolve(true);
			} else push.reject(new Error('cancelled'));
			await done;
			expect(back).not.toHaveBeenCalled();
			expect(bridge.armed).toBe(false);
		}
	});

	it('serializes rapid Back requests through a single shallow entry', async () => {
		const fake = createFakeHistory();
		fake.pushRoute('/app/chat/twitch/luna');
		const onBack = vi.fn().mockReturnValueOnce(true).mockReturnValue(false);
		const bridge = new OverlayHistoryBridge({ adapter: fake.adapter, onBack });
		fake.bind(bridge);
		bridge.arm();
		bridge.requestBack();
		bridge.requestBack();
		await flushMicrotasks();
		expect(onBack).toHaveBeenCalledTimes(2);
		expect(fake.index).toBe(1);
		expect(fake.entries).toHaveLength(3);
	});
});
