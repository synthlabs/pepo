import { describe, expect, it, vi } from 'vitest';
import {
	bindNotificationSoundFallback,
	DESKTOP_NOTIFICATION_SOUND_EVENT,
	playFallbackNotificationSound,
	type NotificationAudioContext
} from '#lib/notifications/sound.ts';

describe('notification sound fallback', () => {
	it('synthesizes a two-note chime when AudioContext is available and resumes suspended contexts', () => {
		const resume = vi.fn(async () => {});
		const starts: number[] = [];
		const stops: number[] = [];
		const frequencies: number[] = [];
		const ctx: NotificationAudioContext = {
			currentTime: 10,
			state: 'suspended',
			destination: {},
			resume,
			createOscillator: () => ({
				type: 'sine',
				frequency: {
					setValueAtTime: (value) => frequencies.push(value)
				},
				connect: vi.fn(),
				start: (when = 0) => starts.push(when),
				stop: (when = 0) => stops.push(when)
			}),
			createGain: () => ({
				gain: {
					setValueAtTime: vi.fn(),
					linearRampToValueAtTime: vi.fn(),
					exponentialRampToValueAtTime: vi.fn()
				},
				connect: vi.fn()
			})
		};

		playFallbackNotificationSound(() => ctx);

		expect(resume).toHaveBeenCalledTimes(1);
		expect(frequencies).toHaveLength(2);
		expect(starts).toHaveLength(2);
		expect(stops).toHaveLength(2);
		expect(stops[0]).toBeGreaterThan(starts[0]);
		expect(stops[1]).toBeGreaterThan(starts[1]);
	});

	it('no-ops cleanly when AudioContext is unavailable or throws', () => {
		expect(() => playFallbackNotificationSound(() => null)).not.toThrow();
		expect(() =>
			playFallbackNotificationSound(() => {
				throw new Error('blocked');
			})
		).not.toThrow();
	});

	it('binds the Tauri sound event and cleans up on both active and early unmount', async () => {
		const listener: { trigger: (() => void) | null } = { trigger: null };
		const unlisten = vi.fn();
		const play = vi.fn();
		const stop = bindNotificationSoundFallback({
			listen: async (event, handler) => {
				expect(event).toBe(DESKTOP_NOTIFICATION_SOUND_EVENT);
				listener.trigger = handler;
				return unlisten;
			},
			play
		});
		await Promise.resolve();

		listener.trigger?.();
		expect(play).toHaveBeenCalledTimes(1);

		stop();
		expect(unlisten).toHaveBeenCalledTimes(1);
		listener.trigger?.();
		expect(play).toHaveBeenCalledTimes(1);

		let resolveEarly!: (fn: () => void) => void;
		const earlyUnlisten = vi.fn();
		const stopEarly = bindNotificationSoundFallback({
			listen: () =>
				new Promise<() => void>((resolve) => {
					resolveEarly = resolve;
				}),
			play
		});
		stopEarly();
		resolveEarly(earlyUnlisten);
		await Promise.resolve();
		expect(earlyUnlisten).toHaveBeenCalledTimes(1);
	});
});
