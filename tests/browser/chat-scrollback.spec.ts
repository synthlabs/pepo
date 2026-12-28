import assert from 'node:assert/strict';
import { capturedBaseURL, test, waitForExpression } from '../support/browser/fixtures';

interface ScrollbackMeta {
	virtualize: boolean;
	retainedCount: number;
	mountedCount: number;
	firstKey: string | null;
	lastKey: string | null;
	scrollTop: number;
	scrollHeight: number;
	clientHeight: number;
	distanceFromBottom: number;
	paused: boolean;
	loading: boolean;
	error: boolean;
	atStart: boolean;
	hasDivider: boolean;
	dividerPrevKey: string | null;
	loads: number;
	lastLoad: {
		cursor: { type: string; entry_id?: number; message_id?: string };
		limit: number;
		returned: number;
		error?: boolean;
	} | null;
}

for (const mode of [
	{ name: 'virtualized', virtualize: 1, scale: 1.5 },
	{ name: 'non-virtualized', virtualize: 0, scale: 1.5 }
] as const) {
	test(`room scrollback pagination keeps viewport anchored and trims on resume (${mode.name}, DPR ${mode.scale})`, async ({
		browser
	}) => {
		const context = await browser.newContext({
			viewport: { width: 720, height: 520 },
			deviceScaleFactor: mode.scale
		});
		const page = await context.newPage();
		const errors: string[] = [];
		page.on('pageerror', (error) => errors.push(error.message));
		const evaluate = <T = unknown>(expression: string): Promise<T> =>
			page.evaluate(expression) as Promise<T>;

		try {
			await page.goto(
				`${capturedBaseURL()}/?harness=chat-scrollback&virtualize=${mode.virtualize}`,
				{ waitUntil: 'domcontentloaded' }
			);
			const ready = await waitForExpression<ScrollbackMeta>(
				page,
				'window.fixtureReady ?? null',
				15000
			);
			assert.equal(ready.retainedCount, 120);
			assert.equal(ready.paused, false);
			assert.equal(ready.atStart, false);
			assert.equal(ready.hasDivider, true);
			assert.equal(ready.dividerPrevKey, '118');

			// Pause away from the top trigger zone first (scrollTop = 600 > 220) to verify no premature load.
			const mid = await evaluate<ScrollbackMeta>(
				'window.scrollbackFixture.scrollToTopPositionWithoutLoad(600)'
			);
			assert.equal(mid.paused, true);
			assert.equal(mid.loads, 0);

			// Scroll into the top trigger zone with a slow response so we capture the visible anchor right before prepend.
			await evaluate('window.scrollbackFixture.setLoadDelay(140)');
			await evaluate(
				`(() => {
					const feed = document.querySelector('[data-chat-timeline]');
					feed.dispatchEvent(new WheelEvent('wheel', { deltaY: -120, bubbles: true }));
					feed.scrollTop = 120;
					feed.dispatchEvent(new Event('scroll'));
				})()`
			);
			await waitForExpression(page, 'window.scrollbackFixture.metadata().loading === true', 5000);
			const beforeAnchor = await evaluate<{ key: string; top: number }>(
				'window.scrollbackFixture.captureAnchor()'
			);
			assert(beforeAnchor && beforeAnchor.key, 'Expected a visible anchor row before prepend');

			// Wait for page 1 (50 older rows) to prepend -> total 170 retained.
			const afterPage1 = await evaluate<ScrollbackMeta>(
				'window.scrollbackFixture.waitRetainedCount(170)'
			);
			const afterTop1 = await evaluate<number | null>(
				`window.scrollbackFixture.anchorTop(${JSON.stringify(beforeAnchor.key)})`
			);
			assert(afterTop1 !== null, `Anchor row ${beforeAnchor.key} disappeared after prepend`);
			const maxDrift = mode.virtualize ? 1 : 0.05;
			assert(
				Math.abs(afterTop1 - beforeAnchor.top) <= maxDrift,
				`${mode.name}: prepend shifted anchor ${beforeAnchor.key} from ${beforeAnchor.top} to ${afterTop1}`
			);
			assert.equal(afterPage1.paused, true);
			assert(
				afterPage1.scrollTop > 400,
				`${mode.name}: scrollTop did not advance to compensate for prepended rows (${afterPage1.scrollTop})`
			);
			assert.equal(afterPage1.lastLoad?.cursor.type, 'entry_id');
			assert.equal(afterPage1.lastLoad?.cursor.entry_id, 143);

			const parity1 = await evaluate<{ ok: boolean; mismatchIndex: number }>(
				'window.scrollbackFixture.checkAlternatingParity()'
			);
			assert.equal(
				parity1.ok,
				true,
				`${mode.name}: alternating row parity broke at index ${parity1.mismatchIndex}`
			);

			// Inject an error on page 2 -> inline Retry button -> manual retry loads page 2 (220 rows).
			await evaluate('window.scrollbackFixture.setLoadDelay(20)');
			await evaluate('window.scrollbackFixture.setFailNextLoad(true)');
			await evaluate('window.scrollbackFixture.scrollUpToTopZone(100)');
			const errored = await evaluate<ScrollbackMeta>('window.scrollbackFixture.waitForError()');
			assert.equal(errored.error, true);
			assert.equal(errored.retainedCount, 170);

			const errorAnchor = await evaluate<{ key: string; top: number }>(
				'window.scrollbackFixture.captureAnchor()'
			);
			await evaluate('window.scrollbackFixture.clickRetry()');
			const afterPage2 = await evaluate<ScrollbackMeta>(
				'window.scrollbackFixture.waitRetainedCount(220)'
			);
			const afterTop2 = await evaluate<number | null>(
				`window.scrollbackFixture.anchorTop(${JSON.stringify(errorAnchor.key)})`
			);
			assert(afterTop2 !== null, 'Anchor row missing after retry prepend');
			assert(
				Math.abs(afterTop2 - errorAnchor.top) <= maxDrift,
				`${mode.name}: retry prepend shifted anchor from ${errorAnchor.top} to ${afterTop2}`
			);
			assert.equal(afterPage2.error, false);

			// Scroll up to exhaust remaining 42 persisted rows -> total 262 + Beginning of history banner.
			await evaluate('window.scrollbackFixture.scrollUpToTopZone(80)');
			const atStart = await evaluate<ScrollbackMeta>('window.scrollbackFixture.waitForStart()');
			assert.equal(atStart.retainedCount, 262);
			assert.equal(atStart.atStart, true);

			// Suppress GC while scrolled up with older pages even when pause_message_gc_while_paused is false.
			await evaluate(
				'window.scrollbackFixture.updateSettings({ pause_message_gc_while_paused: false })'
			);
			await evaluate('window.scrollbackFixture.emitLive(5)');
			const stillRetained = await evaluate<ScrollbackMeta>(
				'window.scrollbackFixture.waitRetainedCount(267)'
			);
			assert.equal(stillRetained.retainedCount, 267);

			// Jump to live edge -> trims back to message_limit (120) and pins to bottom.
			await evaluate('window.scrollbackFixture.jumpToBottom()');
			await evaluate<ScrollbackMeta>('window.scrollbackFixture.waitRetainedCount(120)');
			await waitForExpression(page, '!window.scrollbackFixture.metadata().paused', 2000);
			const resumed = await evaluate<ScrollbackMeta>('window.scrollbackFixture.metadata()');
			assert.equal(resumed.retainedCount, 120);
			assert.equal(resumed.paused, false);
			assert(
				resumed.distanceFromBottom < 1,
				`${mode.name}: jump to bottom lost live edge (${resumed.distanceFromBottom})`
			);
			assert.equal(resumed.atStart, false);

			// Scroll back up after resume trim -> re-paginates cleanly using Message cursor!
			const loadsBeforeReScroll = resumed.loads;
			await evaluate('window.scrollbackFixture.scrollUpToTopZone(100)');
			const repaginated = await evaluate<ScrollbackMeta>(
				'window.scrollbackFixture.waitRetainedCount(170)'
			);
			assert.equal(repaginated.loads, loadsBeforeReScroll + 1);
			assert.equal(repaginated.lastLoad?.cursor.type, 'message');

			assert.deepEqual(errors, [], 'No uncaught frontend exceptions');
		} finally {
			await context.close();
		}
	});
}
