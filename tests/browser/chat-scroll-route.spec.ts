import assert from 'node:assert/strict';
import { setTimeout as delay } from 'node:timers/promises';
import type { CDPSession, Page } from '@playwright/test';
import {
	attachPageErrorCapture,
	capturedBaseURL,
	test,
	waitForExpression,
	waitForSettledAnimations
} from '../support/browser/fixtures';

// Per-action DOM trace snapshots across 500 rows push consecutive resizes past PAUSED_REFLOW_SETTLE_MS (250ms).
test.use({ trace: 'off' });

type EvaluateFn = <T = unknown>(expression: string) => Promise<T>;

interface RouteMetadata {
	count: number;
	first: string | undefined;
	last: string | undefined;
	spacer: number;
	listHeight: number;
	viewportWidth: number;
	distance: number;
	paused: boolean;
	error: string | null;
}

async function checkNoticeScroll(page: Page, session: CDPSession, evaluate: EvaluateFn) {
	const state = () => evaluate<RouteMetadata>('window.routeFixture.metadata()');
	const show = async (message: string) => {
		await evaluate('window.routeFixture.showError(' + JSON.stringify(message) + ')');
		await waitForExpression(
			page,
			`document.querySelector('[data-chat-input-error]')?.textContent?.trim() === ${JSON.stringify(message.trim())}`
		);
		await waitForSettledAnimations(page, '[data-chat-bottom-dock], [data-chat-bottom-dock] *');
		return state();
	};
	const expire = async () => {
		await page.clock.fastForward(3500);
		assert.notEqual((await state()).error, null, 'Notice expired before 5s timeout');
		await page.clock.fastForward(2000);
		await waitForExpression(page, `!document.querySelector('[data-chat-input-error]')`, 8000);
		return state();
	};
	const short = 'Message cannot be empty';
	const long =
		'Your previous message is still sending. Please wait before submitting another. '.repeat(3);

	for (const motion of ['no-preference', 'reduce'] as const) {
		await session.send('Emulation.setEmulatedMedia', {
			features: [{ name: 'prefers-reduced-motion', value: motion }]
		});
		for (const message of [short, long]) {
			const shown = await show(message);
			assert(
				Math.abs(shown.distance) < 1 && !shown.paused,
				`${motion}: notice lost live following: ${JSON.stringify(shown)}`
			);
		}
		const hidden = await expire();
		assert(
			Math.abs(hidden.distance) < 1 && !hidden.paused,
			`${motion}: expiry lost live following`
		);
		await evaluate('window.routeFixture.pause()');
		const anchor = await evaluate<{ key: string; top: number }>('window.routeFixture.anchor()');
		const checkAnchor = async () => {
			assert((await state()).paused, `${motion}: notice resumed paused chat`);
			const top = await evaluate<number>(
				'window.routeFixture.anchorTop(' + JSON.stringify(anchor.key) + ')'
			);
			assert(Math.abs(top - anchor.top) < 0.001, `${motion}: notice moved paused anchor`);
		};
		for (const message of [short, long]) {
			await show(message);
			await checkAnchor();
			assert(
				await evaluate<boolean>(`(() => {
					const button = document.querySelector('button[aria-label^="Jump to"]');
					const notice = document.querySelector('[data-chat-input-error]');
					const input = document.querySelector('[aria-label="Chat message"]');
					const error = notice.getBoundingClientRect();
					const rect = button.getBoundingClientRect();
					const inputRect = input.getBoundingClientRect();
					const overlaps =
						rect.left < error.right - 0.5 &&
						rect.right > error.left + 0.5 &&
						rect.top < error.bottom - 0.5 &&
						rect.bottom > error.top + 0.5;
					const orderedCorrectly =
						error.right <= rect.left + 1 || error.top >= rect.bottom - 1;
					return (
						!overlaps &&
						orderedCorrectly &&
						Math.abs(rect.height - error.height) < 1 &&
						rect.bottom <= inputRect.top + 1 &&
						error.bottom <= inputRect.top + 1 &&
						document.elementFromPoint(rect.x + rect.width / 2, rect.y + rect.height / 2)?.closest('button') === button &&
						document.elementFromPoint(error.x + error.width / 2, error.y + error.height / 2)?.closest('[data-chat-input-error]') === notice
					);
				})()`),
				'Paused control and floating notice are non-overlapping, unobscured, and clickable'
			);
		}
		await expire();
		await checkAnchor();
		await show(short);
		await evaluate('window.routeFixture.resume()');
		await delay(200);
		const resumed = await state();
		assert(
			!resumed.paused && Math.abs(resumed.distance) < 1,
			'Jump works with an active error: ' + JSON.stringify(resumed)
		);
		await expire();
	}
	await session.send('Emulation.setEmulatedMedia', { features: [] });
}

async function checkControllerScroll(evaluate: EvaluateFn) {
	const width = await evaluate<number>('document.body.getBoundingClientRect().width');
	for (const target of [width - 208, width]) {
		const state = await evaluate<RouteMetadata>('window.routeFixture.resize(' + target + ', 1)');
		assert(Math.abs(state.viewportWidth - target) < 20, 'Fixture did not resize the chat viewport');
		assert(!state.paused && Math.abs(state.distance) < 1, 'Animated resize lost pinned arrivals');
	}
	const pinned = await evaluate<RouteMetadata>('window.routeFixture.metadata()');
	const translated = await evaluate<RouteMetadata>(
		'window.routeFixture.translate(' + JSON.stringify(pinned.last) + ')'
	);
	assert(translated.listHeight > pinned.listHeight, 'Fixture did not render the translation');
	assert(!translated.paused && Math.abs(translated.distance) < 1, 'Translation lost pinned bottom');
	await evaluate('window.routeFixture.pause()');
	const anchor = await evaluate<{ key: string; top: number }>('window.routeFixture.anchor()');
	const checkAnchor = async () => {
		const snap = await evaluate<{ paused: boolean; top: number }>(
			`({ paused: window.routeFixture.metadata().paused, top: window.routeFixture.anchorTop(${JSON.stringify(anchor.key)}) })`
		);
		assert(snap.paused, 'Reflow resumed paused chat');
		assert(
			Math.abs(snap.top - anchor.top) < 1,
			`Resize or translation moved the paused anchor (${snap.top} vs ${anchor.top})`
		);
	};
	const paused = await evaluate<RouteMetadata>('window.routeFixture.metadata()');
	const translatedAbove = await evaluate<RouteMetadata>(
		'window.routeFixture.translate(' + JSON.stringify(paused.first) + ')'
	);
	assert(
		translatedAbove.listHeight > paused.listHeight,
		'Fixture did not grow content above the anchor'
	);
	await checkAnchor();
	let previousHeight = translatedAbove.listHeight;
	for (const target of [width - 208, width]) {
		const state = await evaluate<RouteMetadata>('window.routeFixture.resize(' + target + ')');
		assert(
			state.listHeight !== previousHeight,
			'Fixture did not reflow messages during resizing: ' +
				JSON.stringify({ target, previousHeight, state })
		);
		previousHeight = state.listHeight;
		await checkAnchor();
	}
	await evaluate('window.routeFixture.resume()');
	const interrupted = await evaluate<RouteMetadata>('window.routeFixture.interruptRestore()');
	assert(interrupted.paused && interrupted.distance > 50, 'Queued restore overrode manual input');
	await delay(300);
	assert(
		(await evaluate<RouteMetadata>('window.routeFixture.metadata()')).paused,
		'Manual settle resumed chat'
	);
	await evaluate('window.routeFixture.resume()');
	await delay(200);
	const resumed = await evaluate<RouteMetadata>('window.routeFixture.metadata()');
	assert(
		!resumed.paused && Math.abs(resumed.distance) < 1,
		'Resume after interruption lost bottom: ' + JSON.stringify(resumed)
	);
	await evaluate('document.body.style.transition = ""');
}

async function checkPinnedResizeGeometry(evaluate: EvaluateFn) {
	const trials = await evaluate<
		(RouteMetadata & {
			reads: { observer: number; outsideObserver: number };
			widths: number;
			heights: number;
			maxDistance: number;
		})[]
	>('window.routeFixture.measurePinnedResize()');
	for (const trial of trials) {
		const details = JSON.stringify(trial);
		assert.equal(trial.count, 500, 'Geometry trial requires 500 retained messages: ' + details);
		assert(trial.widths >= 3 && trial.heights >= 2, 'Trial did not animate and reflow: ' + details);
		assert(trial.reads.observer >= 3, 'Pinning did not read post-layout geometry: ' + details);
		assert(trial.reads.outsideObserver <= 1, 'Resize queued repeated geometry reads: ' + details);
		assert(trial.maxDistance < 1, 'A sampled resize lost the pinned bottom: ' + details);
		assert(!trial.paused && Math.abs(trial.distance) < 1, 'Resize lost live following: ' + details);
	}
}

test('chat route inline error notice scroll stability', async ({ browser }) => {
	const context = await browser.newContext({
		viewport: { width: 800, height: 600 },
		deviceScaleFactor: 1
	});
	const page = await context.newPage();
	const session = await context.newCDPSession(page);
	const { assertNoErrors } = await attachPageErrorCapture(page);
	const evaluate: EvaluateFn = <T = unknown>(expression: string) =>
		page.evaluate(expression) as Promise<T>;

	try {
		await page.clock.install();
		await page.goto(`${capturedBaseURL()}/?harness=chat-scroll-route`, {
			waitUntil: 'domcontentloaded'
		});
		await waitForExpression(page, 'window.fixtureReady ?? null', 20000);
		await checkNoticeScroll(page, session, evaluate);
		await assertNoErrors();
	} finally {
		await session.detach().catch(() => {});
		await context.close();
	}
});

for (const scale of [1, 1.1, 1.25, 1.5, 1.75, 2] as const) {
	test(`chat route scroll controller and geometry (DPR ${scale})`, async ({ browser }) => {
		const context = await browser.newContext({
			viewport: { width: 800, height: 600 },
			deviceScaleFactor: scale
		});
		const page = await context.newPage();
		const session = await context.newCDPSession(page);
		const { assertNoErrors } = await attachPageErrorCapture(page);
		const evaluate: EvaluateFn = <T = unknown>(expression: string) =>
			page.evaluate(expression) as Promise<T>;

		try {
			await page.goto(`${capturedBaseURL()}/?harness=chat-scroll-route`, {
				waitUntil: 'domcontentloaded'
			});
			const initial = await waitForExpression<{
				clip: { x: number; y: number; width: number; height: number; scale: number };
				dpr: number;
			}>(page, 'window.fixtureReady ?? null', 20000);
			const capture = async () => {
				const shot = await session.send('Page.captureScreenshot', {
					format: 'png',
					fromSurface: true,
					captureBeyondViewport: false,
					clip: initial.clip
				});
				return evaluate<{ changedPixels: number; nonImageChangedPixels: number }>(
					'window.routeFixture.compare(' + JSON.stringify(shot.data) + ')'
				);
			};

			await capture();
			for (let pass = 0; pass < 24; pass++) {
				const state = await evaluate<RouteMetadata & { movement: number }>(
					'window.routeFixture.cleanup(' + [1, 3, 8, 5][pass % 4] + ')'
				);
				assert(
					state.movement < 0.001,
					'DPR ' + scale + ': cleanup frame moved ' + JSON.stringify(state)
				);
				assert(state.spacer <= 10, 'Spacer exceeded ten CSS pixels');
				const pixels = await capture();
				assert(
					pixels.changedPixels === 0 || (scale === 1.75 && pixels.nonImageChangedPixels === 0),
					'DPR ' + scale + ': retained pixels changed ' + JSON.stringify(pixels)
				);
			}

			if (scale === 1) {
				await session.send('Emulation.setDeviceMetricsOverride', {
					width: 800,
					height: 600,
					deviceScaleFactor: 1.25,
					mobile: false
				});
				await delay(100);
				assert(
					(await evaluate<{ movement: number }>('window.routeFixture.cleanup(3)')).movement < 0.001,
					'Scale change cleanup moved'
				);
				await session.send('Emulation.setDeviceMetricsOverride', {
					width: 800,
					height: 600,
					deviceScaleFactor: 1.234567,
					mobile: false
				});
				await delay(100);
				assert.equal(
					(await evaluate<{ spacer: number }>('window.routeFixture.cleanup(3)')).spacer,
					0,
					'Unsupported scale did not use zero spacer'
				);
				await session.send('Emulation.clearDeviceMetricsOverride');
				await delay(100);
			}

			await evaluate(
				'window.routeFixture.setChat({ message_limit: 500, message_gc_interval_ms: 250 })'
			);
			const live = await evaluate<RouteMetadata>('window.routeFixture.emit(130)');
			assert(live.count > 500, 'Live arrivals did not publish before cleanup');
			await delay(350);
			const collected = await evaluate<RouteMetadata>('window.routeFixture.metadata()');
			assert.equal(collected.count, 500);
			assert(Math.abs(collected.distance) < 1, 'Live following lost bottom');
			assert(
				(await evaluate<RouteMetadata>('window.routeFixture.pause()')).paused,
				'Wheel did not pause route'
			);

			const anchor = await evaluate<{ key: string; top: number }>('window.routeFixture.anchor()');
			assert.equal(
				(await evaluate<RouteMetadata>('window.routeFixture.emit(25)')).count,
				500,
				'Paused arrivals published immediately'
			);
			await delay(350);
			assert.equal(
				(await evaluate<RouteMetadata>('window.routeFixture.metadata()')).count,
				525,
				'Paused history was collected'
			);
			assert(
				Math.abs(
					(await evaluate<number>(
						'window.routeFixture.anchorTop(' + JSON.stringify(anchor.key) + ')'
					)) - anchor.top
				) < 0.001,
				'Paused anchor moved'
			);

			const resumed = await evaluate<RouteMetadata>('window.routeFixture.resume()');
			assert.equal(resumed.count, 500);
			assert(Math.abs(resumed.distance) < 1, 'Resume lost bottom');

			// Large paused backlog should jump immediately on click before chunked cleanup finishes.
			await evaluate('window.routeFixture.pause()');
			await evaluate('window.routeFixture.emit(300)');
			const backlogged = await evaluate<RouteMetadata>('window.routeFixture.waitCount(800)');
			assert.equal(backlogged.count, 800);
			const immediate = await evaluate<RouteMetadata>('window.routeFixture.resumeImmediate()');
			assert(
				Math.abs(immediate.distance) < 1,
				'Large backlog resume did not jump immediately: ' + JSON.stringify(immediate)
			);
			assert(
				immediate.count > 500,
				'Large backlog trimmed synchronously before first paint: ' + JSON.stringify(immediate)
			);
			const drained = await evaluate<RouteMetadata>('window.routeFixture.waitCount(500)');
			assert.equal(drained.count, 500);
			await waitForExpression(page, '!window.routeFixture.metadata().paused', 2000);
			const settled = await evaluate<RouteMetadata>('window.routeFixture.metadata()');
			assert(
				!settled.paused && Math.abs(settled.distance) < 1,
				'Chunked resume trim lost bottom: ' + JSON.stringify(settled)
			);

			await checkControllerScroll(evaluate);
			await checkPinnedResizeGeometry(evaluate);

			await evaluate('window.routeFixture.pause()');
			const pausedAnchor = await evaluate<{ key: string; top: number }>(
				'window.routeFixture.anchor()'
			);
			const checkPausedAnchor = async (count: number, stage: string) => {
				const state = await evaluate<RouteMetadata>(`window.routeFixture.waitCount(${count})`);
				assert(state.paused, `${stage} resumed chat`);
				const top = await evaluate<number>(
					'window.routeFixture.anchorTop(' + JSON.stringify(pausedAnchor.key) + ')'
				);
				assert(
					Math.abs(top - pausedAnchor.top) < 0.001,
					`${stage} moved anchor ${pausedAnchor.key} from ${pausedAnchor.top} to ${top}`
				);
			};
			await evaluate('window.routeFixture.emit(25)');
			await checkPausedAnchor(525, 'Paused batch after reflow');
			await evaluate('window.routeFixture.setChat({ pause_message_gc_while_paused: false })');
			await checkPausedAnchor(500, 'Opt-in paused cleanup');

			const replaced = await evaluate<RouteMetadata & { expectedLast: string }>(
				'window.routeFixture.replaceOnResume()'
			);
			assert.equal(replaced.count, 1);
			assert.equal(replaced.last, replaced.expectedLast);
			assert.equal(replaced.spacer, 0);
			await assertNoErrors();
		} finally {
			await session.detach().catch(() => {});
			await context.close();
		}
	});
}

for (const scale of [1, 1.25] as const) {
	test(`virtualized live chat and multiline composer resize emit zero ResizeObserver loop errors (DPR ${scale})`, async ({
		browser
	}) => {
		const context = await browser.newContext({
			viewport: { width: 520, height: 600 },
			deviceScaleFactor: scale
		});
		const page = await context.newPage();
		const { assertNoErrors } = await attachPageErrorCapture(page);
		const evaluate: EvaluateFn = <T = unknown>(expression: string) =>
			page.evaluate(expression) as Promise<T>;

		try {
			await page.goto(`${capturedBaseURL()}/?harness=chat-scroll-route`, {
				waitUntil: 'domcontentloaded'
			});
			await waitForExpression(page, 'window.fixtureReady ?? null', 20000);

			// Live arrivals interleaved with top-row translations while pinned.
			await evaluate(`(async () => {
				await window.routeFixture.setChat({ message_limit: 500, message_gc_interval_ms: 5000 });
				for (let round = 0; round < 10; round++) {
					const meta = window.routeFixture.metadata();
					if (meta.first) void window.routeFixture.translate(meta.first);
					await window.routeFixture.emit(4);
					await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
				}
				await new Promise((r) => setTimeout(r, 200));
			})()`);

			// Fractional root font-size live streaming while pinned.
			await evaluate(`(async () => {
				document.documentElement.style.fontSize = '15px';
				for (let round = 0; round < 15; round++) {
					await window.routeFixture.emit(4);
					await new Promise((r) => requestAnimationFrame(r));
				}
				await new Promise((r) => setTimeout(r, 150));
				document.documentElement.style.fontSize = '';
			})()`);

			// Multiline composer draft resized across wrapping/layout breakpoints alongside 500 virtualized rows.
			const input = page.locator('[data-chat-input]');
			await input.fill('a b c d e f g h i j k l m n o p q r s t u v w x y z '.repeat(4));
			for (const width of [520, 420, 340, 290, 460, 620, 380, 520]) {
				await page.setViewportSize({ width, height: 600 });
				await delay(25);
			}
			await delay(100);

			const settled = await evaluate<RouteMetadata>('window.routeFixture.metadata()');
			assert(
				!settled.paused && Math.abs(settled.distance) < 1,
				`Pinned bottom lost after live translations and composer resize: ${JSON.stringify(settled)}`
			);
			await assertNoErrors();
		} finally {
			await context.close();
		}
	});
}
