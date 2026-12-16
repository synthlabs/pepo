import assert from 'node:assert/strict';
import { test } from '../support/browser/fixtures';

const LUNA_NOTIFICATION = {
	latest_sequence: 1,
	last_read_sequence: 0,
	items: [
		{
			kind: 'went_live',
			sequence: 1,
			provider: 'twitch',
			timestamp: '2026-12-15T12:00:00Z',
			formatted_time: '12:00 PM',
			channel_id: '3',
			channel_login: 'luna',
			channel_display_name: 'Luna',
			profile_image_url: '',
			stream_id: 's-luna-back',
			title: 'Back nav check',
			game_name: 'Hollow Knight',
			started_at: '2026-12-15T12:00:00Z'
		}
	]
};

test('overlay Back unwinds direct menu paths, full nested path, focus restoration, and preserves underlying chat & history', async ({
	app
}) => {
	const { cdp, evaluate, waitFor } = app;
	const send = cdp as (method: string, params?: Record<string, unknown>) => Promise<unknown>;

	const pressKey = async (key: string, code = key) => {
		const virtualKeyCode = { Enter: 13, Space: 32, Escape: 27 }[code];
		for (const type of ['keyDown', 'keyUp']) {
			await send('Input.dispatchKeyEvent', {
				type,
				key,
				code,
				text: type === 'keyDown' && code === 'Enter' ? '\r' : undefined,
				windowsVirtualKeyCode: virtualKeyCode,
				nativeVirtualKeyCode: virtualKeyCode
			});
		}
	};

	const openAccountMenu = async () => {
		await evaluate(
			`document.querySelector('[data-sidebar="footer"] [data-account-menu-trigger]').focus()`
		);
		await pressKey('Enter');
		await waitFor(`!!document.querySelector('[data-account-menu-content][data-state="open"]')`);
		await app.waitForAnimations('[role="menu"]');
	};

	await app.viewport(1200, 800);
	const params = new URLSearchParams({ harness: 'settings', open: 'true', theme: 'dark' });

	// Start on Home (/app), then navigate to Maya chat room so Back has an underlying route to reach.
	await app.page.goto(`/app?${params}`, { waitUntil: 'domcontentloaded' });
	await waitFor(
		`!!document.querySelector('[data-sidebar="content"] a[href="/app/chat/twitch/maya"]')`
	);
	await evaluate(
		`document.querySelector('[data-sidebar="content"] a[href="/app/chat/twitch/maya"]').click()`
	);
	await waitFor(
		`location.pathname === '/app/chat/twitch/maya' && !!document.querySelector('[data-chat-input]')`
	);

	// Stamp DOM node and draft text to prove the underlying chat room stays mounted across all overlay navigation.
	await evaluate(`(() => {
		window.__chatFixtureEl = document.querySelector('[data-chat-fixture]');
		const input = document.querySelector('[data-chat-input]');
		input.value = 'unsent draft message';
	})()`);

	// 1) Direct Account menu -> Back closes menu without leaving the room.
	await openAccountMenu();
	await evaluate('history.back()');
	await waitFor(`!document.querySelector('[data-account-menu-content][data-state="open"]')`);
	assert.equal(await evaluate(`location.pathname`), '/app/chat/twitch/maya');
	assert.equal(await evaluate(`document.activeElement?.matches('[data-chat-input]')`), true);

	// 2) Direct Account menu -> Settings -> keyboard header Back -> Account menu (Settings focused) -> Back -> chat.
	await openAccountMenu();
	await evaluate(`document.querySelector('[data-account-menu-settings]').click()`);
	await waitFor(
		`!!document.querySelector('[data-content-overlay][data-overlay-panel="settings"][data-overlay-state="open"]')`
	);
	assert.equal(
		await evaluate(`document.querySelector('[data-overlay-back]')?.getAttribute('aria-label')`),
		'Back to account menu'
	);

	// Verify tooltip matches destination.
	const backCenter = await evaluate<{ x: number; y: number }>(`(() => {
		const r = document.querySelector('[data-overlay-back]').getBoundingClientRect();
		return { x: r.x + r.width / 2, y: r.y + r.height / 2 };
	})()`);
	await send('Input.dispatchMouseEvent', { type: 'mouseMoved', ...backCenter });
	await waitFor(`!!document.querySelector('[data-overlay-back-tooltip][data-state$="open"]')`);
	assert.equal(
		await evaluate(`document.querySelector('[data-overlay-back-tooltip]')?.textContent?.trim()`),
		'Back to account menu'
	);

	// Activate header Back with keyboard Enter.
	await evaluate(`document.querySelector('[data-overlay-back]').focus()`);
	await pressKey('Enter');
	await waitFor(`!document.querySelector('[data-content-overlay]')`);
	await waitFor(`!!document.querySelector('[data-account-menu-content][data-state="open"]')`);
	assert.equal(
		await evaluate(`document.activeElement?.hasAttribute('data-account-menu-settings')`),
		true,
		'Returning from Settings focuses Settings menu item'
	);
	await evaluate('history.back()');
	await waitFor(`!document.querySelector('[data-account-menu-content][data-state="open"]')`);
	assert.equal(await evaluate(`document.activeElement?.matches('[data-chat-input]')`), true);

	// 3) Full nested path: Menu -> Notifications (Went live tab) -> empty-state Settings CTA ->
	//    Translation -> Advanced translation -> unwind step-by-step -> Chat -> Home.
	await openAccountMenu();
	await evaluate(`document.querySelector('[data-account-menu-notifications]').click()`);
	await waitFor(
		`!!document.querySelector('[data-content-overlay][data-overlay-panel="notifications"][data-overlay-state="open"]')`
	);
	assert.equal(
		await evaluate(`document.querySelector('[data-overlay-back]')?.getAttribute('aria-label')`),
		'Back to account menu'
	);
	await evaluate(`document.querySelector('[data-notifications-filter="went_live"]').click()`);
	await waitFor(`!!document.querySelector('[data-notifications-empty-settings]')`);
	await evaluate(`document.querySelector('[data-notifications-empty-settings]').click()`);
	await waitFor(
		`!!document.querySelector('[data-content-overlay][data-overlay-panel="settings"][data-overlay-state="open"]')`
	);
	assert.equal(
		await evaluate(`document.querySelector('[data-overlay-back]')?.getAttribute('aria-label')`),
		'Back to Notifications'
	);

	// Enter Settings -> Translation -> Advanced translation.
	await evaluate(`document.querySelector('[data-settings-category="translation"]').click()`);
	await waitFor(`!!document.querySelector('[data-open-translation-models]')`);
	await evaluate(`document.querySelector('[data-open-translation-models]').click()`);
	await waitFor(
		`document.querySelector('#settings-category-title')?.textContent?.trim() === 'Advanced translation'`
	);
	assert.equal(
		await evaluate(`!!document.querySelector('[data-translation-back]')`),
		false,
		'Duplicate in-body Back to Translation button is removed'
	);
	assert.equal(
		await evaluate(`document.querySelector('[data-overlay-back]')?.getAttribute('aria-label')`),
		'Back to Translation'
	);

	// Step 1 Back (browser Back): Advanced translation -> Translation settings.
	await evaluate('history.back()');
	await waitFor(
		`document.querySelector('#settings-category-title')?.textContent?.trim() === 'Translation'`
	);
	assert.equal(
		await evaluate(`document.activeElement?.hasAttribute('data-open-translation-models')`),
		true
	);
	assert.equal(
		await evaluate(`document.querySelector('[data-overlay-back]')?.getAttribute('aria-label')`),
		'Back to Notifications'
	);

	// Step 2 Back (header Back button): Settings -> Notifications (Went live tab preserved + CTA focused).
	await evaluate(`document.querySelector('[data-overlay-back]').click()`);
	await waitFor(
		`!!document.querySelector('[data-content-overlay][data-overlay-panel="notifications"][data-overlay-state="open"]')`
	);
	assert.equal(
		await evaluate(
			`document.querySelector('[data-notifications-filter="went_live"]')?.getAttribute('aria-selected')`
		),
		'true'
	);
	assert.equal(
		await evaluate(`document.activeElement?.hasAttribute('data-notifications-empty-settings')`),
		true,
		'Returning from empty-state Settings CTA restores focus to the CTA'
	);

	// Also verify header Settings shortcut -> Back restores focus to [data-notifications-settings].
	await evaluate(`document.querySelector('[data-notifications-settings]').click()`);
	await waitFor(
		`!!document.querySelector('[data-content-overlay][data-overlay-panel="settings"][data-overlay-state="open"]')`
	);
	await evaluate('history.back()');
	await waitFor(
		`!!document.querySelector('[data-content-overlay][data-overlay-panel="notifications"][data-overlay-state="open"]')`
	);
	assert.equal(
		await evaluate(`document.activeElement?.hasAttribute('data-notifications-settings')`),
		true,
		'Returning from header Settings shortcut restores focus to header Settings button'
	);

	// Step 3 Back: Notifications -> Account menu (Notifications item focused).
	await evaluate('history.back()');
	await waitFor(`!document.querySelector('[data-content-overlay]')`);
	await waitFor(`!!document.querySelector('[data-account-menu-content][data-state="open"]')`);
	assert.equal(
		await evaluate(`document.activeElement?.hasAttribute('data-account-menu-notifications')`),
		true,
		'Returning from Notifications focuses Notifications menu item'
	);

	// Step 4 Back: Account menu -> Chat room (still mounted, draft intact, chat input focused).
	await evaluate('history.back()');
	await waitFor(`!document.querySelector('[data-account-menu-content][data-state="open"]')`);
	assert.equal(await evaluate(`location.pathname`), '/app/chat/twitch/maya');
	assert.equal(
		await evaluate(`window.__chatFixtureEl === document.querySelector('[data-chat-fixture]')`),
		true,
		'Underlying chat room remained mounted'
	);
	assert.equal(
		await evaluate(`document.querySelector('[data-chat-input]').value`),
		'unsent draft message',
		'Composer draft survived overlay trail'
	);
	assert.equal(await evaluate(`document.activeElement?.matches('[data-chat-input]')`), true);

	// Step 5 Back: Normal browser Back returns to Home (/app) in one step.
	await evaluate('history.back()');
	await waitFor(
		`location.pathname === '/app' && !!document.querySelector('img[alt="The project logo"]')`
	);
});

test('overlay Back handles no-predecessor entry, direct dismissal without Forward reopen, explicit channel nav, and rapid Back', async ({
	app
}) => {
	const { cdp, evaluate, waitFor } = app;
	const send = cdp as (method: string, params?: Record<string, unknown>) => Promise<unknown>;

	const pressKey = async (key: string, code = key) => {
		const virtualKeyCode = { Enter: 13, Escape: 27 }[code];
		for (const type of ['keyDown', 'keyUp']) {
			await send('Input.dispatchKeyEvent', {
				type,
				key,
				code,
				text: type === 'keyDown' && code === 'Enter' ? '\r' : undefined,
				windowsVirtualKeyCode: virtualKeyCode,
				nativeVirtualKeyCode: virtualKeyCode
			});
		}
	};

	const openAccountMenu = async () => {
		await evaluate(
			`document.querySelector('[data-sidebar="footer"] [data-account-menu-trigger]').focus()`
		);
		await pressKey('Enter');
		await waitFor(`!!document.querySelector('[data-account-menu-content][data-state="open"]')`);
		await app.waitForAnimations('[role="menu"]');
	};

	await app.viewport(1200, 800);
	const params = new URLSearchParams({ harness: 'settings', open: 'true', theme: 'dark' });

	await app.page.goto(`/app?${params}`, { waitUntil: 'domcontentloaded' });
	await waitFor(
		`!!document.querySelector('[data-sidebar="content"] a[href="/app/chat/twitch/maya"]')`
	);
	await evaluate(
		`document.querySelector('[data-sidebar="content"] a[href="/app/chat/twitch/maya"]').click()`
	);
	await waitFor(
		`location.pathname === '/app/chat/twitch/maya' && !!document.querySelector('[data-chat-input]')`
	);

	// 1) Programmatic entry without predecessor hides header Back; history.back() dismisses straight to chat.
	await evaluate(`window.settingsNative.openOverlay('notifications')`);
	await waitFor(
		`!!document.querySelector('[data-content-overlay][data-overlay-panel="notifications"][data-overlay-state="open"]')`
	);
	assert.equal(await evaluate(`!!document.querySelector('[data-overlay-back]')`), false);

	// Opening Settings from no-predecessor Notifications shows "Back to Notifications",
	// Back returns to Notifications (Back hidden again), next Back dismisses directly to chat (no menu).
	await evaluate(`document.querySelector('[data-notifications-settings]').click()`);
	await waitFor(
		`!!document.querySelector('[data-content-overlay][data-overlay-panel="settings"][data-overlay-state="open"]')`
	);
	assert.equal(
		await evaluate(`document.querySelector('[data-overlay-back]')?.getAttribute('aria-label')`),
		'Back to Notifications'
	);
	await evaluate('history.back()');
	await waitFor(
		`!!document.querySelector('[data-content-overlay][data-overlay-panel="notifications"][data-overlay-state="open"]')`
	);
	assert.equal(await evaluate(`!!document.querySelector('[data-overlay-back]')`), false);
	await evaluate('history.back()');
	await waitFor(`!document.querySelector('[data-content-overlay]')`);
	assert.equal(
		await evaluate(`!!document.querySelector('[data-account-menu-content][data-state="open"]')`),
		false
	);
	assert.equal(await evaluate(`location.pathname`), '/app/chat/twitch/maya');
	assert.equal(await evaluate(`document.activeElement?.matches('[data-chat-input]')`), true);

	// 2) Direct dismissal (Escape) from nested path respects nested AlertDialog, clears trail,
	//    and Forward does NOT reopen closed overlays.
	await openAccountMenu();
	await evaluate(`document.querySelector('[data-account-menu-notifications]').click()`);
	await waitFor(
		`!!document.querySelector('[data-content-overlay][data-overlay-panel="notifications"][data-overlay-state="open"]')`
	);
	await evaluate(`document.querySelector('[data-notifications-settings]').click()`);
	await waitFor(
		`!!document.querySelector('[data-content-overlay][data-overlay-panel="settings"][data-overlay-state="open"]')`
	);
	await evaluate(`document.querySelector('[aria-label="Reset settings"] > button').click()`);
	await waitFor(`!!document.querySelector('[role="alertdialog"][data-state="open"]')`);
	await pressKey('Escape');
	await waitFor(`!document.querySelector('[role="alertdialog"][data-state="open"]')`);
	assert.equal(
		await evaluate(
			`!!document.querySelector('[data-content-overlay][data-overlay-panel="settings"]')`
		),
		true,
		'Nested AlertDialog consumes Escape first'
	);
	await pressKey('Escape');
	await waitFor(`!document.querySelector('[data-content-overlay]')`);
	assert.equal(await evaluate(`document.activeElement?.matches('[data-chat-input]')`), true);

	// Browser Forward must not reopen Settings or Notifications.
	await evaluate('history.forward()');
	await new Promise((resolveDelay) => setTimeout(resolveDelay, 120));
	assert.equal(await evaluate(`!!document.querySelector('[data-content-overlay]')`), false);
	assert.equal(await evaluate(`location.pathname`), '/app/chat/twitch/maya');

	// 3) Explicit channel navigation from Notifications row clears overlay trail cleanly (no duplicate Back step).
	await evaluate(`window.settingsNative.setNotifications(${JSON.stringify(LUNA_NOTIFICATION)})`);
	await openAccountMenu();
	await evaluate(`document.querySelector('[data-account-menu-notifications]').click()`);
	await waitFor(
		`!!document.querySelector('[data-content-overlay][data-overlay-panel="notifications"][data-overlay-state="open"]')`
	);
	await evaluate(`document.querySelector('[data-notification-sequence="1"]').click()`);
	await waitFor(
		`location.pathname === '/app/chat/twitch/luna' && !document.querySelector('[data-content-overlay]')`
	);

	// Single Back press goes straight from /luna to /maya with no stale overlay entries.
	await evaluate('history.back()');
	await waitFor(`location.pathname === '/app/chat/twitch/maya'`);
	assert.equal(await evaluate(`!!document.querySelector('[data-content-overlay]')`), false);

	// 4) Sidebar Home button while Settings is open over /maya clears trail and leaves clean Back to /maya.
	await openAccountMenu();
	await evaluate(`document.querySelector('[data-account-menu-settings]').click()`);
	await waitFor(
		`!!document.querySelector('[data-content-overlay][data-overlay-panel="settings"][data-overlay-state="open"]')`
	);
	await evaluate(`document.querySelector('[data-sidebar-home]').click()`);
	await waitFor(
		`location.pathname === '/app' && !document.querySelector('[data-content-overlay]')`
	);
	await evaluate('history.back()');
	await waitFor(`location.pathname === '/app/chat/twitch/maya'`);
	assert.equal(await evaluate(`!!document.querySelector('[data-content-overlay]')`), false);

	// 5) Rapid repeated Back while nested Settings -> Notifications -> Menu unwinds cleanly to chat.
	await openAccountMenu();
	await evaluate(`document.querySelector('[data-account-menu-notifications]').click()`);
	await waitFor(
		`!!document.querySelector('[data-content-overlay][data-overlay-panel="notifications"][data-overlay-state="open"]')`
	);
	await evaluate(`document.querySelector('[data-notifications-settings]').click()`);
	await waitFor(
		`!!document.querySelector('[data-content-overlay][data-overlay-panel="settings"]')`
	);
	await evaluate('history.back()');
	await waitFor(
		`!!document.querySelector('[data-content-overlay][data-overlay-panel="notifications"]')`
	);
	await evaluate('history.back()');
	await evaluate('history.back()');
	await waitFor(
		`!document.querySelector('[data-content-overlay]') && !document.querySelector('[data-account-menu-content][data-state="open"]')`
	);
	assert.equal(await evaluate(`location.pathname`), '/app/chat/twitch/maya');

	// Final normal Back navigates away from /maya back to /app in one step.
	await evaluate('history.back()');
	await waitFor(`location.pathname === '/app'`);
});

test('overlay Back respects reduced motion and reopens mobile drawer + account menu on narrow viewports', async ({
	app
}) => {
	const { evaluate, page, waitFor } = app;

	// 1) Reduced motion immediate unwind.
	await page.emulateMedia({ reducedMotion: 'reduce' });
	await app.viewport(1200, 800);
	const params = new URLSearchParams({ harness: 'settings', open: 'true', theme: 'dark' });
	await page.goto(`/app/chat/twitch/maya?${params}`, { waitUntil: 'domcontentloaded' });
	await waitFor(`!!document.querySelector('[data-account-menu-trigger]')`);

	await page.locator('[data-account-menu-trigger]').click();
	await waitFor(`!!document.querySelector('[data-account-menu-notifications]')`);
	await evaluate(`document.querySelector('[data-account-menu-notifications]').click()`);
	await waitFor(
		`!!document.querySelector('[data-content-overlay][data-overlay-panel="notifications"][data-overlay-state="open"]')`
	);
	await evaluate(`document.querySelector('[data-notifications-settings]').click()`);
	await waitFor(
		`!!document.querySelector('[data-content-overlay][data-overlay-panel="settings"][data-overlay-state="open"]')`
	);

	await evaluate(`document.querySelector('[data-overlay-back]').click()`);
	await waitFor(
		`!!document.querySelector('[data-content-overlay][data-overlay-panel="notifications"][data-overlay-state="open"]')`
	);
	assert.equal(
		await evaluate(`document.activeElement?.hasAttribute('data-notifications-settings')`),
		true
	);

	await evaluate(`document.querySelector('[data-overlay-back]').click()`);
	await waitFor(
		`!document.querySelector('[data-content-overlay]') && !!document.querySelector('[data-account-menu-content][data-state="open"]')`
	);
	assert.equal(
		await evaluate(`document.activeElement?.hasAttribute('data-account-menu-notifications')`),
		true
	);

	await evaluate('history.back()');
	await waitFor(`!document.querySelector('[data-account-menu-content][data-state="open"]')`);
	assert.equal(await evaluate(`document.activeElement?.matches('[data-chat-input]')`), true);

	// 2) Narrow mobile viewport (< 768px): mobile drawer + account menu reopen on Back, then close together on next Back.
	await page.emulateMedia({ reducedMotion: 'no-preference' });
	await app.viewport(480, 800);
	await page.goto(`/app/chat/twitch/maya?${params}`, { waitUntil: 'domcontentloaded' });
	await waitFor(`!!document.querySelector('[data-sidebar="trigger"]')`);

	await page.locator('[data-sidebar="trigger"]').click();
	await waitFor(`!!document.querySelector('[data-sidebar="sidebar"][data-mobile="true"]')`);
	await page.locator('[data-account-menu-trigger]').click();
	await waitFor(`!!document.querySelector('[data-account-menu-settings]')`);
	await evaluate(`document.querySelector('[data-account-menu-settings]').click()`);
	await waitFor(
		`!!document.querySelector('[data-content-overlay][data-overlay-panel="settings"][data-overlay-state="open"]')`
	);
	await waitFor(`!document.querySelector('[data-sidebar="sidebar"][data-mobile="true"]')`);

	// Header Back button + title + status pill fit cleanly without horizontal overflow.
	const headerMetrics = await evaluate<{
		hasBack: boolean;
		overflows: boolean;
	}>(`(() => {
		const header = document.querySelector('[data-content-overlay] header');
		const back = header.querySelector('[data-overlay-back]');
		const close = header.querySelector('[data-overlay-close]');
		const headerRect = header.getBoundingClientRect();
		const closeRect = close.getBoundingClientRect();
		return {
			hasBack: !!back && back.getAttribute('aria-label') === 'Back to account menu',
			overflows: closeRect.right > headerRect.right + 1
		};
	})()`);
	assert.deepEqual(headerMetrics, { hasBack: true, overflows: false });

	// Back reopens the mobile sidebar drawer and account menu with Settings focused.
	await evaluate(`document.querySelector('[data-overlay-back]').click()`);
	await waitFor(
		`!document.querySelector('[data-content-overlay]') && !!document.querySelector('[data-sidebar="sidebar"][data-mobile="true"]') && !!document.querySelector('[data-account-menu-content][data-state="open"]')`
	);
	assert.equal(
		await evaluate(`document.activeElement?.hasAttribute('data-account-menu-settings')`),
		true,
		'Mobile Back from Settings focuses Settings menu item'
	);

	// Next Back closes both account menu and mobile drawer and restores chat input focus.
	await evaluate('history.back()');
	await waitFor(
		`!document.querySelector('[data-account-menu-content][data-state="open"]') && !document.querySelector('[data-sidebar="sidebar"][data-mobile="true"]')`
	);
	assert.equal(await evaluate(`document.activeElement?.matches('[data-chat-input]')`), true);
});
