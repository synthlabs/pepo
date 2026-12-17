import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ChatNoticeDockController } from '#lib/chat/notices.svelte.ts';

describe('ChatNoticeDockController', () => {
	beforeEach(() => {
		vi.useFakeTimers();
		vi.setSystemTime(new Date('2026-12-15T12:00:00Z'));
	});

	afterEach(() => {
		vi.useRealTimers();
	});

	it('deduplicates notices by key while allowing distinct keys to coexist', () => {
		const controller = new ChatNoticeDockController();
		const firstId = controller.push('Message cannot be empty', { key: 'composer', tone: 'error' });
		const roomId = controller.push('Room unavailable', { key: 'room', tone: 'error' });

		expect(controller.items).toHaveLength(2);
		expect(controller.items.map((item) => item.key)).toEqual(['composer', 'room']);

		const replacedId = controller.push('Message too long', { key: 'composer', tone: 'error' });
		expect(replacedId).toBe(firstId);
		expect(roomId).not.toBe(firstId);
		expect(controller.items).toHaveLength(2);
		expect(controller.items[0].message).toBe('Message too long');

		controller.dispose();
	});

	it('auto-dismisses after timeout and pauses/resumes remaining time on hover and focus', () => {
		const controller = new ChatNoticeDockController();
		const id = controller.push('Message cannot be empty', { timeoutMs: 5000 })!;

		vi.advanceTimersByTime(3000);
		expect(controller.items).toHaveLength(1);

		controller.pause(id, 'hover');
		controller.pause(id, 'focus');
		vi.advanceTimersByTime(10_000);
		expect(controller.items).toHaveLength(1);

		// Still paused by focus after hover ends.
		controller.resume(id, 'hover');
		vi.advanceTimersByTime(5000);
		expect(controller.items).toHaveLength(1);

		// Resumes remaining ~2000ms once focus also leaves.
		controller.resume(id, 'focus');
		vi.advanceTimersByTime(1500);
		expect(controller.items).toHaveLength(1);

		vi.advanceTimersByTime(600);
		expect(controller.items).toHaveLength(0);

		controller.dispose();
	});

	it('ticks cooldown countdowns and clears once expired or cleared by tone', () => {
		const controller = new ChatNoticeDockController();
		controller.push('Slow mode fallback', {
			key: 'composer',
			tone: 'cooldown',
			timeoutMs: 5000,
			countdown: { kind: 'slow_mode', retryAfterMs: 2200 }
		});

		expect(controller.items[0].message).toBe('Slow mode is active — wait 3s before sending again.');

		vi.advanceTimersByTime(1000);
		expect(controller.items[0].message).toBe('Slow mode is active — wait 2s before sending again.');

		vi.advanceTimersByTime(1300);
		expect(controller.items).toHaveLength(0);

		controller.push('Wait 12s before sending the same message again.', {
			key: 'composer',
			tone: 'cooldown',
			countdown: { kind: 'duplicate', retryAfterMs: 12_000 }
		});
		controller.push('Room unavailable', { key: 'room', tone: 'error' });
		controller.clearByTone('cooldown');

		expect(controller.items).toHaveLength(1);
		expect(controller.items[0].key).toBe('room');

		controller.dispose();
	});

	it('evicts the oldest notice when exceeding maxVisible and supports sticky notices', () => {
		const controller = new ChatNoticeDockController({ maxVisible: 2 });
		const stickyId = controller.push('Sticky status', {
			key: 'status',
			tone: 'info',
			timeoutMs: 0
		})!;

		controller.pause(stickyId, 'hover');
		controller.resume(stickyId, 'hover');
		vi.advanceTimersByTime(60_000);
		expect(controller.items).toHaveLength(1);

		controller.push('Second', { key: 'second' });
		controller.push('Third', { key: 'third' });

		expect(controller.items.map((item) => item.key)).toEqual(['second', 'third']);
		controller.dispose();
		expect(controller.items).toHaveLength(0);
	});
});
