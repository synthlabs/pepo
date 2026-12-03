import assert from 'node:assert/strict';
import { test } from '../support/browser/fixtures';

for (const theme of ['dark', 'light'] as const) {
	test(`update toast morphs in place, holds stage beats, and completes countdown without hover pause (${theme})`, async ({
		app
	}) => {
		const { page, evaluate, waitFor, waitForAnimations } = app;
		await app.viewport(960, 720);
		await page.goto('/?harness=update-toast', { waitUntil: 'domcontentloaded' });
		await waitFor('window.updateNative?.ready === true');
		await evaluate(`window.updateNative.setTheme('${theme}')`);

		// Use compact beats/countdown for fast, deterministic browser verification.
		await evaluate(
			`window.updateNative.triggerCheck({ downloadBeatMs: 320, installBeatMs: 280, countdownMs: 700, countdownTickMs: 25, restartingBeatMs: 180 })`
		);
		await waitFor(`!!document.querySelector('[data-update-toast]')`);
		await waitForAnimations('[data-update-toast], [data-update-toast] *');

		// Capture DOM node identity to prove single-instance in-place morphing.
		await evaluate(`window.__initialUpdateToast = document.querySelector('[data-update-toast]')`);

		const initial = await evaluate<{
			phase: string | null;
			status: string;
			availableOpen: string | null;
			notesOpen: string | null;
			width: number;
			height: number;
		}>(`(() => {
			const toast = document.querySelector('[data-update-toast]');
			const rect = toast.getBoundingClientRect();
			return {
				phase: toast.getAttribute('data-update-phase'),
				status: toast.querySelector('[data-update-status]').textContent.trim(),
				availableOpen: toast.querySelector('[data-update-slot="available"]').getAttribute('data-open'),
				notesOpen: toast.querySelector('[data-update-slot="notes"]').getAttribute('data-open'),
				width: Math.round(rect.width),
				height: Math.round(rect.height)
			};
		})()`);
		assert.equal(initial.phase, 'available');
		assert.equal(initial.status, 'Update 0.2.35 available');
		assert.equal(initial.availableOpen, 'true');
		assert.equal(initial.notesOpen, 'false');
		assert.ok(
			initial.width >= 400,
			`Expected widened update toast (>=400px), got ${initial.width}`
		);

		// Click Update and intentionally leave pointer over the toast to verify countdown never stalls.
		await page.locator('[data-update-action]').click();
		await waitFor(
			`document.querySelector('[data-update-toast]')?.getAttribute('data-update-phase') === 'downloading'`
		);
		await waitForAnimations('[data-update-toast], [data-update-toast] *');

		const sameNodeAfterStart = await evaluate<boolean>(
			`document.querySelector('[data-update-toast]') === window.__initialUpdateToast`
		);
		assert.equal(sameNodeAfterStart, true);

		const downloading = await evaluate<{
			availableOpen: string | null;
			notesOpen: string | null;
			notesWidth: number;
		}>(`(() => {
			const toast = document.querySelector('[data-update-toast]');
			const notesSlot = toast.querySelector('[data-update-slot="notes"]');
			return {
				availableOpen: toast.querySelector('[data-update-slot="available"]').getAttribute('data-open'),
				notesOpen: notesSlot.getAttribute('data-open'),
				notesWidth: Math.round(notesSlot.getBoundingClientRect().width)
			};
		})()`);
		assert.equal(downloading.availableOpen, 'false');
		assert.equal(downloading.notesOpen, 'true');
		assert.ok(
			downloading.notesWidth > 60,
			`Expected Release notes slot expanded, got ${downloading.notesWidth}`
		);

		// Download progress updates percentage cleanly without wrapping to two lines.
		await evaluate(`
			window.updateNative.emitDownload({ event: 'Started', data: { contentLength: 200 } });
			window.updateNative.emitDownload({ event: 'Progress', data: { chunkLength: 200 } });
		`);
		await waitFor(
			`document.querySelector('[data-update-status]')?.textContent?.trim() === 'Downloading update... 100%'`
		);
		const downloadingHeight = await evaluate<number>(
			`Math.round(document.querySelector('[data-update-toast]').getBoundingClientRect().height)`
		);
		assert.equal(
			downloadingHeight,
			initial.height,
			`Expected single-line toast height (${initial.height}px) during download, got ${downloadingHeight}px`
		);

		// Complete download -> transitions to installing while keeping Release notes open.
		await evaluate(`
			window.updateNative.emitDownload({ event: 'Finished' });
			window.updateNative.completeDownload();
		`);
		await waitFor(
			`document.querySelector('[data-update-toast]')?.getAttribute('data-update-phase') === 'installing'`
		);
		assert.equal(
			await evaluate(
				`document.querySelector('[data-update-slot="notes"]').getAttribute('data-open')`
			),
			'true'
		);

		// Complete install -> holds installing beat briefly, then enters unpaused countdown.
		await evaluate(`window.updateNative.completeInstall()`);
		assert.equal(
			await evaluate(
				`document.querySelector('[data-update-toast]').getAttribute('data-update-phase')`
			),
			'installing'
		);

		await waitFor(
			`document.querySelector('[data-update-toast]')?.getAttribute('data-update-phase') === 'restarting'`
		);
		const countdownState = await evaluate<{
			status: string;
			notesOpen: string | null;
			height: number;
		}>(`(() => {
			const toast = document.querySelector('[data-update-toast]');
			return {
				status: toast.querySelector('[data-update-status]').textContent.trim(),
				notesOpen: toast.querySelector('[data-update-slot="notes"]').getAttribute('data-open'),
				height: Math.round(toast.getBoundingClientRect().height)
			};
		})()`);
		assert.match(countdownState.status, /^Restarting in \ds\.\.\.$/);
		assert.equal(countdownState.notesOpen, 'true');
		assert.equal(countdownState.height, initial.height);

		// Clicking Release notes while hovered/focused opens the URL without stalling the countdown.
		await page.locator('[data-update-release-notes]').click();
		await waitFor(`window.updateNative.openedUrls.length === 1`);
		assert.equal(
			await evaluate<string>(`window.updateNative.openedUrls[0]`),
			'https://github.com/synthlabs/pepo/releases/latest'
		);

		// Countdown finishes automatically even with hover/focus still on the toast.
		await waitFor(`window.updateNative.relaunchCalls === 1`);
	});
}

test('update toast respects prefers-reduced-motion while keeping beats and countdown functional', async ({
	app
}) => {
	const { page, evaluate, waitFor } = app;
	await page.emulateMedia({ reducedMotion: 'reduce' });
	await app.viewport(960, 720);
	await page.goto('/?harness=update-toast', { waitUntil: 'domcontentloaded' });
	await waitFor('window.updateNative?.ready === true');
	await evaluate(
		`window.updateNative.triggerCheck({ downloadBeatMs: 60, installBeatMs: 60, countdownMs: 200, countdownTickMs: 25, restartingBeatMs: 60 })`
	);
	await waitFor(`!!document.querySelector('[data-update-toast]')`);

	const durations = await evaluate<{ notesSlot: string; iconLayer: string }>(`(() => {
		const toast = document.querySelector('[data-update-toast]');
		return {
			notesSlot: getComputedStyle(toast.querySelector('[data-update-slot="notes"]')).transitionDuration,
			iconLayer: getComputedStyle(toast.querySelector('.update-icon-layer')).transitionDuration
		};
	})()`);
	assert.equal(durations.notesSlot, '0s');
	assert.equal(durations.iconLayer, '0s');

	await page.locator('[data-update-action]').click();
	await waitFor(
		`document.querySelector('[data-update-toast]')?.getAttribute('data-update-phase') === 'downloading'`
	);
	await evaluate(`window.updateNative.completeDownload()`);
	await waitFor(
		`document.querySelector('[data-update-toast]')?.getAttribute('data-update-phase') === 'installing'`
	);
	await evaluate(`window.updateNative.completeInstall()`);
	await waitFor(`window.updateNative.relaunchCalls === 1`);
});
