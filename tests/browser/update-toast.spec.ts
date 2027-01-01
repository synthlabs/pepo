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
		await waitForAnimations('[data-sonner-toast], [data-update-toast], [data-update-toast] *');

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
		await waitForAnimations('[data-sonner-toast], [data-update-toast], [data-update-toast] *');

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
			`document.querySelector('[data-update-status]')?.textContent?.trim() === 'Downloading update… 100%'`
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
		assert.match(countdownState.status, /^Restarting in \ds…$/);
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

	const durations = await evaluate<{
		notesSlot: string;
		iconLayer: string;
		toastAnimation: string;
		toastTransition: string;
	}>(`(() => {
		const toast = document.querySelector('[data-update-toast]');
		const li = toast.closest('[data-sonner-toast]');
		const liStyle = getComputedStyle(li);
		return {
			notesSlot: getComputedStyle(toast.querySelector('[data-update-slot="notes"]')).transitionDuration,
			iconLayer: getComputedStyle(toast.querySelector('.icon-morph-layer')).transitionDuration,
			toastAnimation: liStyle.animationName,
			toastTransition: liStyle.transitionDuration
		};
	})()`);
	assert.equal(durations.notesSlot, '0s');
	assert.equal(durations.iconLayer, '0s');
	assert.equal(durations.toastAnimation, 'none');
	assert.equal(durations.toastTransition, '0s');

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

test('startup update prompt survives navigation without duplicates and runs Windows update flow', async ({
	app
}) => {
	const { page, evaluate, waitFor, waitForAnimations } = app;
	await page.addInitScript(() => {
		Object.defineProperty(navigator, 'platform', {
			configurable: true,
			get: () => 'Win32'
		});
	});
	await app.viewport(960, 720);
	await page.goto('/?harness=update-toast&mode=startup&available=0.2.38', {
		waitUntil: 'domcontentloaded'
	});
	await waitFor('window.updateNative?.ready === true');
	await waitFor(`!!document.querySelector('[data-update-toast]')`);
	await waitForAnimations('[data-sonner-toast], [data-update-toast], [data-update-toast] *');

	const initial = await evaluate<{
		count: number;
		phase: string | null;
		status: string;
		route: string | null;
		checkCalls: number;
		leasesStarted: number;
		leasesEnded: number;
		opacity: string;
		width: number;
		height: number;
		inViewport: boolean;
	}>(`(() => {
		const toasts = document.querySelectorAll('[data-update-toast]');
		const toast = toasts[0];
		const rect = toast.getBoundingClientRect();
		const li = toast.closest('[data-sonner-toast]');
		return {
			count: toasts.length,
			phase: toast.getAttribute('data-update-phase'),
			status: toast.querySelector('[data-update-status]').textContent.trim(),
			route: document.querySelector('[data-startup-route]')?.getAttribute('data-startup-route') ?? null,
			checkCalls: window.updateNative.checkCalls,
			leasesStarted: window.updateNative.backgroundLeasesStarted,
			leasesEnded: window.updateNative.backgroundLeasesEnded,
			opacity: getComputedStyle(li ?? toast).opacity,
			width: Math.round(rect.width),
			height: Math.round(rect.height),
			inViewport: rect.left >= 0 && rect.top >= 0 && rect.right <= window.innerWidth && rect.bottom <= window.innerHeight
		};
	})()`);
	assert.equal(initial.count, 1);
	assert.equal(initial.phase, 'available');
	assert.equal(initial.status, 'Update 0.2.38 available');
	assert.equal(initial.route, '/');
	assert.equal(initial.checkCalls, 1);
	assert.equal(initial.leasesStarted, 1);
	assert.equal(initial.leasesEnded, 1);
	assert.equal(initial.opacity, '1');
	assert.ok(
		initial.width >= 400,
		`Expected visible update toast width >=400, got ${initial.width}`
	);
	assert.ok(initial.height > 30, `Expected visible update toast height >30, got ${initial.height}`);
	assert.equal(initial.inViewport, true);

	await evaluate(`window.__startupUpdateToast = document.querySelector('[data-update-toast]')`);

	// Startup navigation (/ -> /app -> /app/chat/twitch/demo) must keep the same single prompt visible.
	for (const nextRoute of ['/app', '/app/chat/twitch/demo']) {
		await evaluate(`window.updateNative.navigate('${nextRoute}')`);
		await waitFor(
			`document.querySelector('[data-startup-route]')?.getAttribute('data-startup-route') === '${nextRoute}'`
		);
		const afterNav = await evaluate<{
			count: number;
			sameNode: boolean;
			status: string;
			checkCalls: number;
		}>(`(() => {
			const toasts = document.querySelectorAll('[data-update-toast]');
			return {
				count: toasts.length,
				sameNode: toasts[0] === window.__startupUpdateToast,
				status: toasts[0]?.querySelector('[data-update-status]')?.textContent?.trim() ?? '',
				checkCalls: window.updateNative.checkCalls
			};
		})()`);
		assert.equal(afterNav.count, 1);
		assert.equal(afterNav.sameNode, true);
		assert.equal(afterNav.status, 'Update 0.2.38 available');
		assert.equal(afterNav.checkCalls, 1);
	}

	// Clicking Update starts the Windows flow: download -> countdown -> install (no relaunchAfterUpdate).
	await page.locator('[data-update-action]').click();
	await waitFor(
		`document.querySelector('[data-update-toast]')?.getAttribute('data-update-phase') === 'downloading'`
	);
	assert.equal(await evaluate<number>(`window.updateNative.downloadCalls`), 1);
	assert.equal(await evaluate<number>(`window.updateNative.installCalls`), 0);

	await evaluate(`
		window.updateNative.emitDownload({ event: 'Started', data: { contentLength: 100 } });
		window.updateNative.emitDownload({ event: 'Progress', data: { chunkLength: 100 } });
		window.updateNative.emitDownload({ event: 'Finished' });
		window.updateNative.completeDownload();
	`);

	await waitFor(
		`document.querySelector('[data-update-toast]')?.getAttribute('data-update-phase') === 'restarting'`
	);
	assert.equal(await evaluate<number>(`window.updateNative.installCalls`), 0);

	await waitFor(`window.updateNative.installCalls === 1`, 10000);
	assert.equal(await evaluate<number>(`window.updateNative.relaunchCalls`), 0);
});

test('startup detection after navigation shows prompt and Dismiss closes without installing', async ({
	app
}) => {
	const { page, evaluate, waitFor, waitForAnimations } = app;
	await app.viewport(960, 720);
	await page.goto('/?harness=update-toast&mode=startup&available=0.2.38&deferCheck=1', {
		waitUntil: 'domcontentloaded'
	});
	await waitFor('window.updateNative?.ready === true');
	await waitFor('window.updateNative.checkCalls === 1');

	// Complete startup navigation while the update check is still in flight.
	await evaluate(`window.updateNative.navigate('/app')`);
	await waitFor(
		`document.querySelector('[data-startup-route]')?.getAttribute('data-startup-route') === '/app'`
	);
	assert.equal(
		await evaluate<number>(`document.querySelectorAll('[data-update-toast]').length`),
		0
	);

	// Update resolves after navigation -> prompt appears once on /app.
	await evaluate(`window.updateNative.resolveCheck('0.2.38')`);
	await waitFor(`!!document.querySelector('[data-update-toast]')`);
	await waitForAnimations('[data-sonner-toast], [data-update-toast], [data-update-toast] *');
	assert.equal(
		await evaluate<number>(`document.querySelectorAll('[data-update-toast]').length`),
		1
	);
	assert.equal(
		await evaluate<string>(`document.querySelector('[data-update-status]').textContent.trim()`),
		'Update 0.2.38 available'
	);

	// Dismiss closes the prompt and frees the update handle without downloading or installing.
	await page.locator('[data-update-dismiss]').click();
	await waitFor(`document.querySelectorAll('[data-update-toast]').length === 0`);
	assert.equal(await evaluate<number>(`window.updateNative.closeCalls`), 1);
	assert.equal(await evaluate<number>(`window.updateNative.downloadCalls`), 0);
	assert.equal(await evaluate<number>(`window.updateNative.installCalls`), 0);
});

test('startup check shows no prompt when current and skips non-main windows', async ({ app }) => {
	const { page, evaluate, waitFor } = app;
	await app.viewport(960, 720);

	await page.goto('/?harness=update-toast&mode=startup&available=none', {
		waitUntil: 'domcontentloaded'
	});
	await waitFor(
		'window.updateNative?.ready === true && window.updateNative.checkCompleted === true'
	);
	await evaluate(`window.updateNative.navigate('/app')`);
	await waitFor(
		`document.querySelector('[data-startup-route]')?.getAttribute('data-startup-route') === '/app'`
	);
	await page.waitForTimeout(100);
	assert.equal(
		await evaluate<number>(`document.querySelectorAll('[data-update-toast]').length`),
		0
	);
	assert.equal(await evaluate<number>(`window.updateNative.checkCalls`), 1);

	await page.goto('/?harness=update-toast&mode=startup&available=0.2.38&window=user-card-1', {
		waitUntil: 'domcontentloaded'
	});
	await waitFor('window.updateNative?.ready === true');
	await page.waitForTimeout(100);
	assert.equal(await evaluate<number>(`window.updateNative.checkCalls`), 0);
	assert.equal(
		await evaluate<number>(`document.querySelectorAll('[data-update-toast]').length`),
		0
	);
});

test('update toast uses Pepo entrance and exit animations within Sonner unmount window', async ({
	app
}) => {
	const { page, evaluate, waitFor, waitForAnimations } = app;
	await app.viewport(960, 720);
	await page.goto('/?harness=update-toast', { waitUntil: 'domcontentloaded' });
	await waitFor('window.updateNative?.ready === true');
	await evaluate(`window.updateNative.triggerCheck()`);
	await waitFor(`!!document.querySelector('[data-sonner-toast][data-mounted="true"]')`);

	const enter = await evaluate<{
		animationName: string;
		animationDuration: string;
		animationTimingFunction: string;
		initialHeight: number;
		offsetHeight: number;
	}>(`(() => {
		const li = document.querySelector('[data-sonner-toast]');
		const style = getComputedStyle(li);
		return {
			animationName: style.animationName,
			animationDuration: style.animationDuration,
			animationTimingFunction: style.animationTimingFunction,
			initialHeight: Math.round(parseFloat(li.style.getPropertyValue('--initial-height'))),
			offsetHeight: Math.round(li.offsetHeight)
		};
	})()`);
	assert.equal(enter.animationName, 'pepo-toast-enter-bottom, pepo-toast-fade-in');
	assert.equal(enter.animationDuration, '0.3s, 0.2s');
	assert.equal(enter.animationTimingFunction, 'cubic-bezier(0.16, 1, 0.3, 1), ease');
	assert.ok(
		Math.abs(enter.initialHeight - enter.offsetHeight) <= 1,
		`Expected unscaled --initial-height (${enter.initialHeight}px) to match offsetHeight (${enter.offsetHeight}px)`
	);

	await waitForAnimations('[data-sonner-toast], [data-update-toast], [data-update-toast] *');
	const settled = await evaluate<{ opacity: string; translate: string; scale: string }>(`(() => {
		const style = getComputedStyle(document.querySelector('[data-sonner-toast]'));
		return { opacity: style.opacity, translate: style.translate, scale: style.scale };
	})()`);
	assert.equal(settled.opacity, '1');
	assert.equal(settled.translate, 'none');
	assert.equal(settled.scale, 'none');

	await evaluate(`(() => {
		const li = document.querySelector('[data-sonner-toast]');
		window.__capturedToastExit = null;
		const observer = new MutationObserver(() => {
			if (li.getAttribute('data-removed') === 'true') {
				const style = getComputedStyle(li);
				window.__capturedToastExit = {
					animationName: style.animationName,
					animationDuration: style.animationDuration,
					animationTimingFunction: style.animationTimingFunction,
					pointerEvents: style.pointerEvents,
					transitionProperty: style.transitionProperty
				};
				observer.disconnect();
			}
		});
		observer.observe(li, { attributes: true, attributeFilter: ['data-removed'] });
	})()`);

	await page.locator('[data-update-dismiss]').click();
	await waitFor(`document.querySelectorAll('[data-update-toast]').length === 0`);

	const exit = await evaluate<{
		animationName: string;
		animationDuration: string;
		animationTimingFunction: string;
		pointerEvents: string;
		transitionProperty: string;
	} | null>(`window.__capturedToastExit`);
	assert.ok(exit, 'Expected exit animation styles to be captured on data-removed="true"');
	assert.equal(exit.animationName, 'pepo-toast-exit-bottom, pepo-toast-fade-out');
	assert.equal(exit.animationDuration, '0.18s, 0.15s');
	assert.equal(exit.animationTimingFunction, 'cubic-bezier(0.4, 0, 1, 1), ease');
	assert.equal(exit.pointerEvents, 'none');
	assert.equal(exit.transitionProperty, 'none');
});

test('update toast hides immediately on dismiss under data-reduce-motion="true"', async ({
	app
}) => {
	const { page, evaluate, waitFor } = app;
	await app.viewport(960, 720);
	await page.goto('/?harness=update-toast', { waitUntil: 'domcontentloaded' });
	await waitFor('window.updateNative?.ready === true');
	await evaluate(`document.documentElement.dataset.reduceMotion = 'true'`);
	await evaluate(`window.updateNative.triggerCheck()`);
	await waitFor(`!!document.querySelector('[data-sonner-toast][data-mounted="true"]')`);

	const enter = await evaluate<{
		animationName: string;
		transitionDuration: string;
		opacity: string;
	}>(`(() => {
		const style = getComputedStyle(document.querySelector('[data-sonner-toast]'));
		return {
			animationName: style.animationName,
			transitionDuration: style.transitionDuration,
			opacity: style.opacity
		};
	})()`);
	assert.equal(enter.animationName, 'none');
	assert.equal(enter.transitionDuration, '0s');
	assert.equal(enter.opacity, '1');

	await evaluate(`(() => {
		const li = document.querySelector('[data-sonner-toast]');
		window.__capturedReducedExit = null;
		const observer = new MutationObserver(() => {
			if (li.getAttribute('data-removed') === 'true') {
				const style = getComputedStyle(li);
				window.__capturedReducedExit = {
					animationName: style.animationName,
					opacity: style.opacity
				};
				observer.disconnect();
			}
		});
		observer.observe(li, { attributes: true, attributeFilter: ['data-removed'] });
	})()`);

	await page.locator('[data-update-dismiss]').click();
	await waitFor(`document.querySelectorAll('[data-update-toast]').length === 0`);

	const exit = await evaluate<{ animationName: string; opacity: string } | null>(
		`window.__capturedReducedExit`
	);
	assert.ok(exit, 'Expected reduced-motion exit state to be captured on data-removed="true"');
	assert.equal(exit.animationName, 'none');
	assert.equal(exit.opacity, '0');
});

test('clicking X during restart countdown cancels restart, keeps Release notes, and auto-dismisses', async ({
	app
}) => {
	const { page, evaluate, waitFor, waitForAnimations } = app;
	await app.viewport(960, 720);
	await page.goto('/?harness=update-toast', { waitUntil: 'domcontentloaded' });
	await waitFor('window.updateNative?.ready === true');

	await evaluate(
		`window.updateNative.triggerCheck({ downloadBeatMs: 60, installBeatMs: 60, countdownMs: 4000, countdownTickMs: 25, restartingBeatMs: 60, deferredDurationMs: 400 })`
	);
	await waitFor(`!!document.querySelector('[data-update-toast]')`);
	await waitForAnimations('[data-sonner-toast], [data-update-toast], [data-update-toast] *');
	await evaluate(`window.__deferUpdateToast = document.querySelector('[data-update-toast]')`);
	const initialHeight = await evaluate<number>(
		`Math.round(document.querySelector('[data-update-toast]').getBoundingClientRect().height)`
	);

	await page.locator('[data-update-action]').click();
	await waitFor(
		`document.querySelector('[data-update-toast]')?.getAttribute('data-update-phase') === 'downloading'`
	);
	await evaluate(`window.updateNative.completeDownload()`);
	await waitFor(
		`document.querySelector('[data-update-toast]')?.getAttribute('data-update-phase') === 'installing'`
	);
	await evaluate(`window.updateNative.completeInstall()`);
	await waitFor(
		`document.querySelector('[data-update-toast]')?.getAttribute('data-update-phase') === 'restarting'`
	);

	const beforeDefer = await evaluate<{
		deferOpen: string | null;
		notesOpen: string | null;
	}>(`(() => {
		const toast = document.querySelector('[data-update-toast]');
		return {
			deferOpen: toast.querySelector('[data-update-slot="defer"]').getAttribute('data-open'),
			notesOpen: toast.querySelector('[data-update-slot="notes"]').getAttribute('data-open')
		};
	})()`);
	assert.equal(beforeDefer.deferOpen, 'true');
	assert.equal(beforeDefer.notesOpen, 'true');

	// Click compact X button during countdown to defer restart.
	await page.locator('[data-update-defer]').click();
	await waitFor(
		`document.querySelector('[data-update-toast]')?.getAttribute('data-update-phase') === 'deferred'`
	);

	const deferred = await evaluate<{
		sameNode: boolean;
		status: string;
		deferOpen: string | null;
		notesOpen: string | null;
		progressActive: string | null;
		height: number;
	}>(`(() => {
		const toast = document.querySelector('[data-update-toast]');
		return {
			sameNode: toast === window.__deferUpdateToast,
			status: toast.querySelector('[data-update-status]').textContent.trim(),
			deferOpen: toast.querySelector('[data-update-slot="defer"]').getAttribute('data-open'),
			notesOpen: toast.querySelector('[data-update-slot="notes"]').getAttribute('data-open'),
			progressActive: toast.querySelector('.update-progress-track').getAttribute('data-active'),
			height: Math.round(toast.getBoundingClientRect().height)
		};
	})()`);
	assert.equal(deferred.sameNode, true);
	assert.equal(deferred.status, 'Update will finish on exit');
	assert.equal(deferred.deferOpen, 'false');
	assert.equal(deferred.notesOpen, 'true');
	assert.equal(deferred.progressActive, 'false');
	assert.equal(deferred.height, initialHeight);

	// Release notes stays usable during the deferred confirmation toast.
	await page.locator('[data-update-release-notes]').click();
	await waitFor(`window.updateNative.openedUrls.length === 1`);

	// Move pointer off the toast so Sonner's auto-close timer runs and dismisses it cleanly.
	await page.mouse.move(10, 10);
	await waitFor(`document.querySelectorAll('[data-update-toast]').length === 0`);
	assert.equal(await evaluate<number>(`window.updateNative.relaunchCalls`), 0);
	assert.equal(await evaluate<number>(`window.updateNative.closeCalls`), 1);
});

test('clicking X during download confirms immediately and finishes non-Windows install quietly', async ({
	app
}) => {
	const { page, evaluate, waitFor } = app;
	await app.viewport(960, 720);
	await page.goto('/?harness=update-toast', { waitUntil: 'domcontentloaded' });
	await waitFor('window.updateNative?.ready === true');

	await evaluate(
		`window.updateNative.triggerCheck({ downloadBeatMs: 300, installBeatMs: 300, countdownMs: 4000, deferredDurationMs: 250 })`
	);
	await waitFor(`!!document.querySelector('[data-update-toast]')`);

	await page.locator('[data-update-action]').click();
	await waitFor(
		`document.querySelector('[data-update-toast]')?.getAttribute('data-update-phase') === 'downloading'`
	);

	await page.locator('[data-update-defer]').click();
	await waitFor(
		`document.querySelector('[data-update-toast]')?.getAttribute('data-update-phase') === 'deferred'`
	);
	await page.mouse.move(10, 10);
	await waitFor(`document.querySelectorAll('[data-update-toast]').length === 0`);

	// Finish download and install in background after the confirmation toast has gone.
	await evaluate(`window.updateNative.completeDownload()`);
	await waitFor(`window.updateNative.installCalls === 1`);
	await evaluate(`window.updateNative.completeInstall()`);
	await waitFor(`window.updateNative.closeCalls === 1`);
	assert.equal(await evaluate<number>(`window.updateNative.relaunchCalls`), 0);
	assert.equal(
		await evaluate<number>(`document.querySelectorAll('[data-update-toast]').length`),
		0
	);
});

test('Windows deferred update installs with restartAfterInstall: false when the window closes', async ({
	app
}) => {
	const { page, evaluate, waitFor } = app;
	await app.viewport(960, 720);
	await page.goto('/?harness=update-toast', { waitUntil: 'domcontentloaded' });
	await waitFor('window.updateNative?.ready === true');

	await evaluate(
		`window.updateNative.triggerCheck({ isWindows: true, downloadBeatMs: 60, countdownMs: 4000, deferredDurationMs: 250 })`
	);
	await waitFor(`!!document.querySelector('[data-update-toast]')`);

	await page.locator('[data-update-action]').click();
	await waitFor(
		`document.querySelector('[data-update-toast]')?.getAttribute('data-update-phase') === 'downloading'`
	);

	// Defer mid-download on Windows; closing before download finishes must not stall or install.
	await page.locator('[data-update-defer]').click();
	await waitFor(
		`document.querySelector('[data-update-toast]')?.getAttribute('data-update-phase') === 'deferred'`
	);
	await page.mouse.move(10, 10);
	await waitFor(`document.querySelectorAll('[data-update-toast]').length === 0`);

	assert.equal(await evaluate<number>(`window.updateNative.closeHookRegisterCalls`), 0);
	await evaluate(`window.updateNative.completeDownload()`);
	await waitFor(`window.updateNative.closeHookRegisterCalls === 1`);
	assert.equal(await evaluate<number>(`window.updateNative.installCalls`), 0);

	// Triggering window close runs prepareForUpdateExit + install({ restartAfterInstall: false }).
	await evaluate(`(() => { window.__closePromise = window.updateNative.requestClose(); })()`);
	await waitFor(`window.updateNative.installCalls === 1`);
	assert.equal(await evaluate<number>(`window.updateNative.prepareExitCalls`), 1);
	assert.deepEqual(await evaluate<unknown[]>(`window.updateNative.installOptions`), [
		{ restartAfterInstall: false }
	]);

	await evaluate(`window.updateNative.completeInstall()`);
	await evaluate(`window.__closePromise`);
	assert.equal(await evaluate<number>(`window.updateNative.windowDestroyCalls`), 1);
	assert.equal(await evaluate<number>(`window.updateNative.relaunchCalls`), 0);
});
