import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
	NetworkHealth,
	TRANSIENT_WARNING_DELAY_MS,
	type NetworkHealthState
} from '#lib/network/health.ts';
import { DEFAULT_APP_SETTINGS, normalizeAppSettings } from '#lib/settings.ts';
import { applySettingsPatch } from '#lib/settings/autosave.ts';
import type { NetworkIssue } from '#lib/bindings.ts';

function issue(patch: Partial<NetworkIssue> = {}): NetworkIssue {
	return {
		id: 'ffz:timeout',
		feature: 'FFZ emotes',
		category: 'timeout',
		message: 'Timed out',
		failures: 17,
		affected: 17,
		cached: true,
		last_failure_at: 1000,
		retry_at: 16000,
		retryable: true,
		core: false,
		can_retry: true,
		...patch
	};
}

describe('network health', () => {
	const tracked: NetworkHealth[] = [];

	function createHealth() {
		const health = new NetworkHealth();
		tracked.push(health);
		return health;
	}

	beforeEach(() => {
		vi.useFakeTimers();
		vi.setSystemTime(new Date('2026-01-01T00:00:00.000Z'));
	});

	afterEach(() => {
		for (const health of tracked.splice(0)) health.dispose();
		vi.useRealTimers();
	});

	it('keeps the startup burst grouped and ignores a late initial snapshot without disturbing the grace timer', () => {
		const health = createHealth();
		const ffz = issue();
		health.receive({ revision: 17, issues: [ffz] });
		expect(health.issues()).toEqual([ffz]);
		expect(health.visibleIssues()).toEqual([]);

		vi.advanceTimersByTime(30_000);
		health.receive({ revision: 0, issues: [] });
		expect(health.issues()).toEqual([ffz]);
		expect(health.visibleIssues()).toEqual([]);

		vi.advanceTimersByTime(29_999);
		expect(health.visibleIssues()).toEqual([]);
		vi.advanceTimersByTime(1);
		expect(health.visibleIssues()).toEqual([ffz]);

		health.receive({ revision: 18, issues: [] });
		expect(health.issues()).toEqual([]);
		expect(health.visibleIssues()).toEqual([]);
	});

	it('does not lose update-check failures when native metadata recovers', () => {
		const health = createHealth();
		health.setExternal('external:updates', 'Update checks', 'Unavailable');
		health.receive({ revision: 1, issues: [issue()] });
		health.receive({ revision: 2, issues: [] });
		expect(health.issues().map((row) => row.id)).toEqual(['external:updates']);
		expect(health.visibleIssues()).toEqual([]);

		vi.advanceTimersByTime(TRANSIENT_WARNING_DELAY_MS);
		expect(health.visibleIssues().map((row) => row.id)).toEqual(['external:updates']);

		health.setExternal('external:updates', 'Update checks', null);
		expect(health.issues()).toEqual([]);
		expect(health.visibleIssues()).toEqual([]);
	});

	it('cancels the grace timer when native or external issues recover at 59 seconds', () => {
		const health = createHealth();
		const states: NetworkHealthState[] = [];
		health.subscribe((state) => states.push(state));

		health.receive({ revision: 1, issues: [issue()] });
		health.setExternal('external:updates', 'Update checks', 'Timed out');
		expect(health.issues()).toHaveLength(2);
		expect(health.visibleIssues()).toEqual([]);

		vi.advanceTimersByTime(59_000);
		expect(health.visibleIssues()).toEqual([]);

		health.receive({ revision: 2, issues: [] });
		health.setExternal('external:updates', 'Update checks', null);
		const notificationsAtRecovery = states.length;

		vi.advanceTimersByTime(10_000);
		expect(health.issues()).toEqual([]);
		expect(health.visibleIssues()).toEqual([]);
		expect(states).toHaveLength(notificationsAtRecovery);
	});

	it('reveals unresolved native and external issues at 60 seconds without another event', () => {
		const health = createHealth();
		const seenVisible: string[][] = [];
		health.subscribe((state) => seenVisible.push(state.visibleIssues.map((row) => row.id)));

		health.receive({ revision: 1, issues: [issue({ id: '7tv:timeout', feature: '7TV emotes' })] });
		health.setExternal('external:translation', 'Translation language list', 'Offline', true, {
			retryable: true
		});

		vi.advanceTimersByTime(59_999);
		expect(health.visibleIssues()).toEqual([]);

		vi.advanceTimersByTime(1);
		expect(health.visibleIssues().map((row) => row.id)).toEqual([
			'7tv:timeout',
			'external:translation'
		]);
		expect(seenVisible.at(-1)).toEqual(['7tv:timeout', 'external:translation']);
	});

	it('does not restart the 60-second clock on repeated failures for the same issue', () => {
		const health = createHealth();
		health.receive({ revision: 1, issues: [issue({ failures: 1, affected: 1 })] });
		health.setExternal('external:updates', 'Update checks', 'Attempt 1', false, {
			newAttempt: true
		});

		vi.advanceTimersByTime(20_000);
		health.receive({ revision: 2, issues: [issue({ failures: 2, affected: 2 })] });
		health.setExternal('external:updates', 'Update checks', 'Attempt 2', false, {
			newAttempt: true
		});

		vi.advanceTimersByTime(20_000);
		health.receive({ revision: 3, issues: [issue({ failures: 3, affected: 3 })] });

		vi.advanceTimersByTime(19_999);
		expect(health.visibleIssues()).toEqual([]);
		expect(health.issues().find((row) => row.id === 'ffz:timeout')?.failures).toBe(3);
		expect(health.issues().find((row) => row.id === 'external:updates')?.failures).toBe(2);

		vi.advanceTimersByTime(1);
		expect(health.visibleIssues().map((row) => [row.id, row.failures])).toEqual([
			['ffz:timeout', 3],
			['external:updates', 2]
		]);
	});

	it('clears visible warnings on recovery and gives a later recurrence a fresh 60-second window', () => {
		const health = createHealth();
		health.receive({ revision: 1, issues: [issue()] });
		health.setExternal('external:updates', 'Update checks', 'Offline');

		vi.advanceTimersByTime(TRANSIENT_WARNING_DELAY_MS);
		expect(health.visibleIssues().map((row) => row.id)).toEqual([
			'ffz:timeout',
			'external:updates'
		]);

		vi.advanceTimersByTime(5_000);
		health.receive({ revision: 2, issues: [] });
		health.setExternal('external:updates', 'Update checks', null);
		expect(health.visibleIssues()).toEqual([]);

		vi.advanceTimersByTime(5_000);
		health.receive({ revision: 3, issues: [issue({ failures: 1 })] });
		health.setExternal('external:updates', 'Update checks', 'Offline again');
		expect(health.visibleIssues()).toEqual([]);

		vi.advanceTimersByTime(59_000);
		expect(health.visibleIssues()).toEqual([]);

		vi.advanceTimersByTime(1_000);
		expect(health.visibleIssues().map((row) => row.id)).toEqual([
			'ffz:timeout',
			'external:updates'
		]);
	});

	it('keeps simultaneous overlapping issues independent across start times and recoveries', () => {
		const health = createHealth();
		const seven = issue({ id: '7tv:timeout', feature: '7TV emotes' });
		const bttv = issue({ id: 'bttv:timeout', feature: 'BTTV emotes' });

		health.receive({ revision: 1, issues: [seven] });
		vi.advanceTimersByTime(20_000);
		health.receive({ revision: 2, issues: [seven, bttv] });
		vi.advanceTimersByTime(15_000);
		health.setExternal('external:updates', 'Update checks', 'Timed out');

		// t = 59_999: all three active, none revealed yet
		vi.advanceTimersByTime(24_999);
		expect(health.issues()).toHaveLength(3);
		expect(health.visibleIssues()).toEqual([]);

		// t = 60_000: only 7TV reveals
		vi.advanceTimersByTime(1);
		expect(health.visibleIssues().map((row) => row.id)).toEqual(['7tv:timeout']);

		// t = 70_000: BTTV recovers before its 80s deadline; 7TV remains visible, updates still hidden
		vi.advanceTimersByTime(10_000);
		health.receive({ revision: 3, issues: [seven] });
		expect(health.visibleIssues().map((row) => row.id)).toEqual(['7tv:timeout']);

		// t = 80_000: BTTV stays absent, updates still waiting until 95s
		vi.advanceTimersByTime(10_000);
		expect(health.visibleIssues().map((row) => row.id)).toEqual(['7tv:timeout']);

		// t = 94_999: updates still hidden
		vi.advanceTimersByTime(14_999);
		expect(health.visibleIssues().map((row) => row.id)).toEqual(['7tv:timeout']);

		// t = 95_000: updates reveals alongside 7TV
		vi.advanceTimersByTime(1);
		expect(health.visibleIssues().map((row) => row.id)).toEqual([
			'7tv:timeout',
			'external:updates'
		]);
	});

	it('shows chat reconnects, auth problems and non-retryable failures immediately without leaking suppressed transient issues', () => {
		const health = createHealth();
		const transient = issue({ id: 'bttv:timeout', feature: 'BTTV emotes' });
		const chat = issue({
			id: 'Chat:connection',
			feature: 'Chat',
			category: 'connection',
			core: true,
			retryable: true
		});
		const auth = issue({
			id: 'Twitch authentication:connection',
			feature: 'Twitch authentication',
			category: 'connection',
			core: true,
			retryable: true
		});
		const permanent = issue({
			id: '7TV emotes:decode',
			feature: '7TV emotes',
			category: 'decode',
			core: false,
			retryable: false
		});

		health.receive({ revision: 1, issues: [transient, chat, auth, permanent] });
		health.setExternal('external:translation', 'Translation language list', 'Bad catalog', true, {
			retryable: false
		});

		expect(health.issues()).toHaveLength(5);
		expect(health.visibleIssues().map((row) => row.id)).toEqual([
			'Chat:connection',
			'Twitch authentication:connection',
			'7TV emotes:decode',
			'external:translation'
		]);

		vi.advanceTimersByTime(TRANSIENT_WARNING_DELAY_MS);
		expect(health.visibleIssues().map((row) => row.id)).toEqual([
			'bttv:timeout',
			'Chat:connection',
			'Twitch authentication:connection',
			'7TV emotes:decode',
			'external:translation'
		]);
	});

	it('reveals immediately when an issue escalates during its grace period', () => {
		const health = createHealth();
		const sevenTransient = issue({
			id: '7TV emotes:timeout',
			feature: '7TV emotes',
			retryable: true
		});
		const ffzTransient = issue({
			id: 'FFZ emotes:timeout',
			feature: 'FFZ emotes',
			retryable: true
		});

		health.receive({ revision: 1, issues: [sevenTransient, ffzTransient] });
		health.setExternal('external:translation', 'Translation language list', 'Retrying', true, {
			retryable: true
		});
		expect(health.visibleIssues()).toEqual([]);

		// Same-id external escalation (retryable -> non-retryable)
		vi.advanceTimersByTime(15_000);
		health.setExternal(
			'external:translation',
			'Translation language list',
			'Invalid manifest',
			true,
			{
				retryable: false
			}
		);
		expect(health.visibleIssues().map((row) => row.id)).toEqual(['external:translation']);

		// Same-feature secondary non-retryable incident
		vi.advanceTimersByTime(5_000);
		const sevenFatal = issue({
			id: '7TV emotes:decode',
			feature: '7TV emotes',
			category: 'decode',
			retryable: false
		});
		health.receive({ revision: 2, issues: [sevenTransient, sevenFatal, ffzTransient] });
		expect(health.visibleIssues().map((row) => row.id)).toEqual([
			'7TV emotes:decode',
			'external:translation'
		]);

		// Same-id native escalation (retryable -> non-retryable)
		vi.advanceTimersByTime(5_000);
		health.receive({
			revision: 3,
			issues: [sevenTransient, sevenFatal, { ...ffzTransient, retryable: false }]
		});
		expect(health.visibleIssues().map((row) => row.id)).toEqual([
			'7TV emotes:decode',
			'FFZ emotes:timeout',
			'external:translation'
		]);

		// Remaining retryable 7TV timeout still waits until 60s
		vi.advanceTimersByTime(34_999);
		expect(health.visibleIssues().map((row) => row.id)).toEqual([
			'7TV emotes:decode',
			'FFZ emotes:timeout',
			'external:translation'
		]);
		vi.advanceTimersByTime(1);
		expect(health.visibleIssues().map((row) => row.id)).toEqual([
			'7TV emotes:timeout',
			'7TV emotes:decode',
			'FFZ emotes:timeout',
			'external:translation'
		]);
	});

	it('clears pending reveal timers on dispose', () => {
		const health = createHealth();
		const listener = vi.fn();
		health.subscribe(listener);
		health.receive({ revision: 1, issues: [issue()] });
		const callsBeforeDispose = listener.mock.calls.length;

		health.dispose();
		vi.advanceTimersByTime(TRANSIENT_WARNING_DELAY_MS * 2);
		expect(listener).toHaveBeenCalledTimes(callsBeforeDispose);
	});

	it('preserves saved provider timeouts when changing recovery settings', () => {
		const saved = structuredClone(DEFAULT_APP_SETTINGS);
		saved.providers.http_connect_timeout_secs = 5;
		saved.providers.http_request_timeout_secs = 15;
		const updated = normalizeAppSettings(
			applySettingsPatch(saved, { network: { metadata_concurrency: 2 } })
		);
		expect(updated.providers.http_connect_timeout_secs).toBe(5);
		expect(updated.providers.http_request_timeout_secs).toBe(15);
		expect(updated.network.metadata_concurrency).toBe(2);
		expect(updated.network.request_timeout_secs).toBe(30);
	});
});
