import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
	DEFAULT_SAVED_DWELL_MS,
	DEFAULT_SPINNER_DELAY_MS,
	DEFAULT_WORKING_BEAT_MS,
	SettingsStatusController,
	type SettingsStatusInput
} from '#lib/settings/status-controller.svelte.ts';

function snapshot(overrides: Partial<SettingsStatusInput> = {}): SettingsStatusInput {
	return {
		ready: true,
		saving: false,
		result: 'idle',
		saveKind: 'edit',
		saveSequence: 0,
		...overrides
	};
}

describe('settings status controller', () => {
	beforeEach(() => {
		vi.useFakeTimers();
		vi.setSystemTime(new Date('2026-12-03T12:00:00.000Z'));
	});

	afterEach(() => {
		vi.useRealTimers();
	});

	it('stays quiet on mount when already ready and saved, and snaps immediately on persisted error', () => {
		const idleOnMount = new SettingsStatusController();
		idleOnMount.sync(snapshot({ result: 'saved', saveSequence: 4 }));
		expect(idleOnMount.phase).toBe('idle');
		expect(idleOnMount.open).toBe(false);
		expect(idleOnMount.inlineLabel).toBe('');
		idleOnMount.dispose();

		const errorOnMount = new SettingsStatusController();
		errorOnMount.sync(snapshot({ result: 'error', saveSequence: 2 }));
		expect(errorOnMount.phase).toBe('error');
		expect(errorOnMount.open).toBe(true);
		expect(errorOnMount.inlineLabel).toBe('Save failed');
		expect(errorOnMount.detailLabel).toBe('Save failed. Previous value restored.');
		errorOnMount.dispose();
	});

	it('skips the spinner on fast saves (<300ms), shows Saved, and collapses after dwell', () => {
		const controller = new SettingsStatusController();
		controller.sync(snapshot());

		controller.sync(snapshot({ saving: true }));
		vi.advanceTimersByTime(DEFAULT_SPINNER_DELAY_MS - 1);
		expect(controller.phase).toBe('idle');

		controller.sync(snapshot({ saving: false, result: 'saved', saveSequence: 1 }));
		expect(controller.phase).toBe('saved');
		expect(controller.open).toBe(true);
		expect(controller.inlineLabel).toBe('Saved');
		expect(controller.detailLabel).toBe('Settings saved');
		expect(controller.confirmCycle).toBe(1);

		vi.advanceTimersByTime(DEFAULT_SAVED_DWELL_MS - 1);
		expect(controller.phase).toBe('saved');

		vi.advanceTimersByTime(1);
		expect(controller.phase).toBe('idle');
		expect(controller.open).toBe(false);
		controller.dispose();
	});

	it('shows Saving at 300ms for slow saves and honors remaining-elapsed working beat before Saved', () => {
		const controller = new SettingsStatusController();
		controller.sync(snapshot());

		controller.sync(snapshot({ saving: true }));
		vi.advanceTimersByTime(DEFAULT_SPINNER_DELAY_MS - 1);
		expect(controller.phase).toBe('idle');

		vi.advanceTimersByTime(1);
		expect(controller.phase).toBe('saving');
		expect(controller.inlineLabel).toBe('Saving…');
		expect(controller.detailLabel).toBe('Saving settings…');

		// Save finishes 150ms after spinner appeared; 700ms of working beat remains.
		vi.advanceTimersByTime(150);
		controller.sync(snapshot({ saving: false, result: 'saved', saveSequence: 1 }));
		expect(controller.phase).toBe('saving');

		vi.advanceTimersByTime(DEFAULT_WORKING_BEAT_MS - 151);
		expect(controller.phase).toBe('saving');

		vi.advanceTimersByTime(1);
		expect(controller.phase).toBe('saved');
		expect(controller.confirmCycle).toBe(1);

		vi.advanceTimersByTime(DEFAULT_SAVED_DWELL_MS);
		expect(controller.phase).toBe('idle');
		controller.dispose();
	});

	it('adds zero extra delay when a slow save already exceeded the working beat', () => {
		const controller = new SettingsStatusController();
		controller.sync(snapshot());

		controller.sync(snapshot({ saving: true }));
		vi.advanceTimersByTime(DEFAULT_SPINNER_DELAY_MS + DEFAULT_WORKING_BEAT_MS + 100);
		expect(controller.phase).toBe('saving');

		controller.sync(snapshot({ saving: false, result: 'saved', saveSequence: 1 }));
		expect(controller.phase).toBe('saved');
		controller.dispose();
	});

	it('re-triggers confirmCycle and resets hold timer on repeat fast saves while Saved is open', () => {
		const controller = new SettingsStatusController();
		controller.sync(snapshot());

		controller.sync(snapshot({ saving: true }));
		controller.sync(snapshot({ saving: false, result: 'saved', saveSequence: 1 }));
		expect(controller.phase).toBe('saved');
		expect(controller.confirmCycle).toBe(1);

		vi.advanceTimersByTime(1500);
		expect(controller.phase).toBe('saved');

		// Second fast edit while still showing Saved.
		controller.sync(snapshot({ saving: true, result: 'saved', saveSequence: 1 }));
		vi.advanceTimersByTime(50);
		controller.sync(snapshot({ saving: false, result: 'saved', saveSequence: 2 }));
		expect(controller.phase).toBe('saved');
		expect(controller.confirmCycle).toBe(2);

		// Should stay open for a full fresh dwell from the second save.
		vi.advanceTimersByTime(DEFAULT_SAVED_DWELL_MS - 1);
		expect(controller.phase).toBe('saved');

		vi.advanceTimersByTime(1);
		expect(controller.phase).toBe('idle');
		controller.dispose();
	});

	it('keeps Saving active seamlessly if a second edit arrives during the working beat', () => {
		const controller = new SettingsStatusController();
		controller.sync(snapshot());

		controller.sync(snapshot({ saving: true }));
		vi.advanceTimersByTime(DEFAULT_SPINNER_DELAY_MS + 100);
		expect(controller.phase).toBe('saving');

		controller.sync(snapshot({ saving: false, result: 'saved', saveSequence: 1 }));
		vi.advanceTimersByTime(200);
		expect(controller.phase).toBe('saving');

		// Second edit arrives before working beat completes.
		controller.sync(snapshot({ saving: true, result: 'saved', saveSequence: 1 }));
		vi.advanceTimersByTime(600);
		// Still saving because edit #2 hasn't settled yet.
		expect(controller.phase).toBe('saving');

		// Edit #2 finishes; total elapsed in saving is 900ms (> 850ms), so it advances immediately.
		controller.sync(snapshot({ saving: false, result: 'saved', saveSequence: 2 }));
		expect(controller.phase).toBe('saved');
		controller.dispose();
	});

	it('uses distinct Defaults restored copy for reset saves and switches back to Saved on edits', () => {
		const controller = new SettingsStatusController();
		controller.sync(snapshot());

		controller.sync(snapshot({ saving: true }));
		controller.sync(
			snapshot({ saving: false, result: 'saved', saveKind: 'reset', saveSequence: 1 })
		);
		expect(controller.phase).toBe('saved');
		expect(controller.inlineLabel).toBe('Defaults restored');
		expect(controller.detailLabel).toBe('Defaults restored');

		controller.sync(
			snapshot({ saving: true, result: 'saved', saveKind: 'reset', saveSequence: 1 })
		);
		controller.sync(
			snapshot({ saving: false, result: 'saved', saveKind: 'edit', saveSequence: 2 })
		);
		expect(controller.phase).toBe('saved');
		expect(controller.inlineLabel).toBe('Saved');
		expect(controller.detailLabel).toBe('Settings saved');
		controller.dispose();
	});

	it('aborts pending beats immediately on error, persists failure, and clears on later success', () => {
		const controller = new SettingsStatusController();
		controller.sync(snapshot());

		// Enter saving phase, then fail mid-save.
		controller.sync(snapshot({ saving: true }));
		vi.advanceTimersByTime(DEFAULT_SPINNER_DELAY_MS + 50);
		expect(controller.phase).toBe('saving');

		controller.sync(snapshot({ saving: false, result: 'error', saveSequence: 1 }));
		expect(controller.phase).toBe('error');
		expect(controller.inlineLabel).toBe('Save failed');
		expect(controller.detailLabel).toBe('Save failed. Previous value restored.');

		// Error persists indefinitely.
		vi.advanceTimersByTime(10_000);
		expect(controller.phase).toBe('error');

		// Later fast edit succeeds and clears error immediately.
		controller.sync(snapshot({ saving: true, result: 'error', saveSequence: 1 }));
		controller.sync(snapshot({ saving: false, result: 'saved', saveSequence: 2 }));
		expect(controller.phase).toBe('saved');
		expect(controller.inlineLabel).toBe('Saved');

		vi.advanceTimersByTime(DEFAULT_SAVED_DWELL_MS);
		expect(controller.phase).toBe('idle');
		controller.dispose();
	});

	it('defers Loading indicator by 300ms and honors working beat once shown', () => {
		const fast = new SettingsStatusController();
		fast.sync(snapshot({ ready: false }));
		vi.advanceTimersByTime(DEFAULT_SPINNER_DELAY_MS - 1);
		expect(fast.phase).toBe('idle');
		fast.sync(snapshot({ ready: true }));
		vi.advanceTimersByTime(1000);
		expect(fast.phase).toBe('idle');
		fast.dispose();

		const slow = new SettingsStatusController();
		slow.sync(snapshot({ ready: false }));
		vi.advanceTimersByTime(DEFAULT_SPINNER_DELAY_MS);
		expect(slow.phase).toBe('loading');
		expect(slow.inlineLabel).toBe('Loading…');

		vi.advanceTimersByTime(200);
		slow.sync(snapshot({ ready: true }));
		expect(slow.phase).toBe('loading');

		vi.advanceTimersByTime(DEFAULT_WORKING_BEAT_MS - 200);
		expect(slow.phase).toBe('idle');
		slow.dispose();
	});

	it('cancels all active timers cleanly on dispose', () => {
		const controller = new SettingsStatusController();
		controller.sync(snapshot());
		controller.sync(snapshot({ saving: true }));
		controller.sync(snapshot({ saving: false, result: 'saved', saveSequence: 1 }));
		expect(controller.phase).toBe('saved');

		controller.dispose();
		vi.advanceTimersByTime(10_000);
		expect(controller.phase).toBe('saved');
	});
});
