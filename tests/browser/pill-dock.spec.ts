import assert from 'node:assert/strict';
import { test } from '../support/browser/fixtures';

test('pill dock supports top and bottom wrap polarity, hybrid overflow compaction, progressive multi-expand, shedding, and reduced motion', async ({
	app
}) => {
	const { page, evaluate, waitFor, waitForAnimations, cdp } = app;
	await app.viewport(1100, 720);
	await page.goto('/?harness=pill-dock', { waitUntil: 'domcontentloaded' });
	await waitFor('window.pillDockHarness?.ready === true');
	await evaluate("window.pillDockHarness.setTheme('dark')");
	await cdp('Emulation.setEmulatedMedia', {
		features: [{ name: 'prefers-reduced-motion', value: 'no-preference' }]
	});

	// 1. Top vs bottom wrap polarity under narrow width: highest-priority pill stays closest to its anchor edge.
	const wrapSpecs = [
		{ id: 'secondary', kind: 'event', priority: 50, label: 'Secondary pill', normalWidthPx: 220 },
		{ id: 'primary', kind: 'event', priority: 100, label: 'Primary pill', normalWidthPx: 220 }
	];
	await evaluate(`
		window.pillDockHarness.setFrameWidth(320);
		window.pillDockHarness.setTopItems(${JSON.stringify(wrapSpecs)});
		window.pillDockHarness.setBottomItems(${JSON.stringify(wrapSpecs)});
	`);
	await waitFor(`(() => {
		const items = document.querySelectorAll('[data-chat-dock-item]');
		return items.length === 4 && [...items].every(item => item.offsetHeight > 0);
	})()`);
	await waitForAnimations('[data-chat-dock], [data-chat-dock] *');

	const wrapGeometry = await evaluate<{
		topPrimaryTop: number;
		topSecondaryTop: number;
		bottomPrimaryBottom: number;
		bottomSecondaryBottom: number;
	}>(`(() => {
		const topPrimary = document.querySelector('[data-chat-top-dock] [data-chat-dock-item-id="primary"]').getBoundingClientRect();
		const topSecondary = document.querySelector('[data-chat-top-dock] [data-chat-dock-item-id="secondary"]').getBoundingClientRect();
		const bottomPrimary = document.querySelector('[data-chat-bottom-dock] [data-chat-dock-item-id="primary"]').getBoundingClientRect();
		const bottomSecondary = document.querySelector('[data-chat-bottom-dock] [data-chat-dock-item-id="secondary"]').getBoundingClientRect();
		return {
			topPrimaryTop: topPrimary.top,
			topSecondaryTop: topSecondary.top,
			bottomPrimaryBottom: bottomPrimary.bottom,
			bottomSecondaryBottom: bottomSecondary.bottom
		};
	})()`);
	assert.ok(
		wrapGeometry.topPrimaryTop < wrapGeometry.topSecondaryTop - 10,
		`Top dock should keep highest-priority pill on top row: ${JSON.stringify(wrapGeometry)}`
	);
	assert.ok(
		wrapGeometry.bottomPrimaryBottom > wrapGeometry.bottomSecondaryBottom + 10,
		`Bottom dock should keep highest-priority pill on bottom row: ${JSON.stringify(wrapGeometry)}`
	);

	// 2. Hybrid overflow compaction: at 560px (>= 480px so not narrow), three 200px pills overflow
	// and step the lowest-priority pill down to compact while higher-priority pills stay normal.
	const overflowSpecs = [
		{
			id: 'poll',
			kind: 'poll',
			priority: 100,
			label: 'Channel Poll',
			compactLabel: 'Poll',
			normalWidthPx: 200,
			compactWidthPx: 76,
			compactable: true,
			expandable: true,
			sheddable: true
		},
		{
			id: 'hype',
			kind: 'hype',
			priority: 80,
			label: 'Hype Train Lv 3',
			compactLabel: 'Lv 3',
			normalWidthPx: 200,
			compactWidthPx: 76,
			compactable: true,
			expandable: true,
			sheddable: true
		},
		{
			id: 'raid',
			kind: 'raid',
			priority: 40,
			label: 'Incoming Raid',
			compactLabel: 'Raid',
			normalWidthPx: 200,
			compactWidthPx: 76,
			compactable: true,
			sheddable: false
		}
	];
	await evaluate(`
		window.pillDockHarness.setBottomItems([]);
		window.pillDockHarness.setFrameWidth(660);
		window.pillDockHarness.setTopItems(${JSON.stringify(overflowSpecs)});
	`);
	await waitFor(
		`document.querySelector('[data-chat-top-dock] [data-chat-dock-item-id="raid"]')?.dataset.chatDockItemState === 'normal'`
	);
	await waitForAnimations('[data-chat-top-dock], [data-chat-top-dock] *');

	// Narrow to 560px (> 480px narrow threshold, < 612px total normal width) -> only 'raid' compacts via overflow.
	await evaluate(`window.pillDockHarness.setFrameWidth(560);`);
	await waitFor(
		`document.querySelector('[data-chat-top-dock] [data-chat-dock-item-id="raid"]')?.dataset.chatDockItemState === 'compact'`
	);
	await waitForAnimations('[data-chat-top-dock], [data-chat-top-dock] *');
	const overflowStates = await evaluate<Record<string, string>>(`(() => {
		const out = {};
		for (const el of document.querySelectorAll('[data-chat-top-dock] [data-chat-dock-item]')) {
			out[el.dataset.chatDockItemId] = el.dataset.chatDockItemState;
		}
		return out;
	})()`);
	assert.deepEqual(overflowStates, { poll: 'normal', hype: 'normal', raid: 'compact' });

	// 3. Progressive multi-expand: accordion (1) at 600px, multi-expand (2) at 900px, auto-collapse on shrink.
	await evaluate(`window.pillDockHarness.setFrameWidth(600);`);
	await waitForAnimations('[data-chat-top-dock], [data-chat-top-dock] *');

	await page.locator('[data-chat-top-dock] [data-pill-id="poll"]').click();
	await waitFor(
		`document.querySelector('[data-chat-top-dock] [data-chat-dock-item-id="poll"]')?.dataset.chatDockItemState === 'expanded'`
	);
	await waitForAnimations('[data-chat-top-dock], [data-chat-top-dock] *');
	const accordionFirst = await evaluate<Record<string, string>>(`(() => {
		const out = {};
		for (const el of document.querySelectorAll('[data-chat-top-dock] [data-chat-dock-item]')) {
			out[el.dataset.chatDockItemId] = el.dataset.chatDockItemState;
		}
		return out;
	})()`);
	assert.deepEqual(accordionFirst, { poll: 'expanded', hype: 'compact', raid: 'compact' });

	// Clicking hype at 600px collapses poll and expands hype.
	await page.locator('[data-chat-top-dock] [data-pill-id="hype"]').click();
	await waitFor(
		`document.querySelector('[data-chat-top-dock] [data-chat-dock-item-id="hype"]')?.dataset.chatDockItemState === 'expanded' && document.querySelector('[data-chat-top-dock] [data-chat-dock-item-id="poll"]')?.dataset.chatDockItemState === 'compact'`
	);
	await waitForAnimations('[data-chat-top-dock], [data-chat-top-dock] *');

	// Widening to 900px allows both hype and poll to be expanded simultaneously.
	await evaluate(`window.pillDockHarness.setFrameWidth(900);`);
	await page.locator('[data-chat-top-dock] [data-pill-id="poll"]').click();
	await waitFor(
		`document.querySelector('[data-chat-top-dock]')?.dataset.chatDockExpandedCount === '2'`
	);
	await waitForAnimations('[data-chat-top-dock], [data-chat-top-dock] *');

	// Shrinking back to 600px automatically collapses oldest expanded ('hype') and keeps 'poll'.
	await evaluate(`window.pillDockHarness.setFrameWidth(600);`);
	await waitFor(
		`document.querySelector('[data-chat-top-dock]')?.dataset.chatDockExpandedCount === '1'`
	);
	await waitForAnimations('[data-chat-top-dock], [data-chat-top-dock] *');
	const afterShrink = await evaluate<Record<string, string>>(`(() => {
		const out = {};
		for (const el of document.querySelectorAll('[data-chat-top-dock] [data-chat-dock-item]')) {
			out[el.dataset.chatDockItemId] = el.dataset.chatDockItemState;
		}
		return out;
	})()`);
	assert.deepEqual(afterShrink, { poll: 'expanded', hype: 'compact', raid: 'compact' });

	// Pressing Escape collapses expanded pill.
	await page.keyboard.press('Escape');
	await waitFor(
		`document.querySelector('[data-chat-top-dock] [data-chat-dock-item-id="poll"]')?.dataset.chatDockItemState === 'normal'`
	);
	await waitForAnimations('[data-chat-top-dock], [data-chat-top-dock] *');

	// Outside click collapses expanded pill too.
	await page.locator('[data-chat-top-dock] [data-pill-id="poll"]').click();
	await waitFor(
		`document.querySelector('[data-chat-top-dock] [data-chat-dock-item-id="poll"]')?.dataset.chatDockItemState === 'expanded'`
	);
	await page.locator('[data-outside-area]').click();
	await waitFor(
		`document.querySelector('[data-chat-top-dock] [data-chat-dock-item-id="poll"]')?.dataset.chatDockItemState === 'normal'`
	);

	// 4. Hidden override sheds sheddable pills while retaining non-sheddable pills.
	await evaluate(`window.pillDockHarness.setTopDensity('hidden');`);
	await waitFor(
		`document.querySelectorAll('[data-chat-top-dock] [data-chat-dock-item]').length === 1`
	);
	const remainingId = await evaluate<string>(
		`document.querySelector('[data-chat-top-dock] [data-chat-dock-item]')?.dataset.chatDockItemId`
	);
	assert.equal(remainingId, 'raid');

	// 5. Reduced motion produces zero positive-duration animations on restore and expand.
	await cdp('Emulation.setEmulatedMedia', {
		features: [{ name: 'prefers-reduced-motion', value: 'reduce' }]
	});
	await evaluate(`window.pillDockHarness.setTopDensity(undefined);`);
	await waitFor(
		`document.querySelectorAll('[data-chat-top-dock] [data-chat-dock-item]').length === 3`
	);
	await page.locator('[data-chat-top-dock] [data-pill-id="poll"]').click();
	await waitFor(
		`document.querySelector('[data-chat-top-dock] [data-chat-dock-item-id="poll"]')?.dataset.chatDockItemState === 'expanded'`
	);
	const runningPositiveAnimations = await evaluate<number>(
		`[...document.querySelectorAll('[data-chat-top-dock], [data-chat-top-dock] *')].flatMap(el => el.getAnimations()).filter(animation => animation.effect.getTiming().duration > 0).length`
	);
	assert.equal(runningPositiveAnimations, 0);
});
