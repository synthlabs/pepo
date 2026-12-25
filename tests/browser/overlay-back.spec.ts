import assert from 'node:assert/strict';
import { test } from '../support/browser/fixtures';

const LUNA_NOTIFICATION = {
	latest_sequence: 1,
	last_read_sequence: 0,
	items: [
		{
			kind: 'go_live',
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

	// 3) Full nested path: Menu -> Notifications (Live tab) -> empty-state Settings CTA ->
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
	await evaluate(`document.querySelector('[data-notifications-filter="go_live"]').click()`);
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

	// Step 2 Back (header Back button): Settings -> Notifications (Live tab preserved + CTA focused).
	await evaluate(`document.querySelector('[data-overlay-back]').click()`);
	await waitFor(
		`!!document.querySelector('[data-content-overlay][data-overlay-panel="notifications"][data-overlay-state="open"]')`
	);
	assert.equal(
		await evaluate(
			`document.querySelector('[data-notifications-filter="go_live"]')?.getAttribute('aria-selected')`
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

interface ReturnFrameSample {
	overlayPresent: boolean;
	overlayOpacity: number;
	overlayRect: { left: number; top: number; width: number; height: number } | null;
	menuOpen: boolean;
	menuPositioned: boolean;
	menuOpacity: number;
	menuScale: number;
	menuMorphingFromOverlay: string | null;
	menuAnimationName: string | null;
	menuRect: { left: number; top: number; width: number; height: number } | null;
	mobileSheetOpen: boolean;
}

test('returning to account menu maintains continuous visible surfaces across animation frames on desktop, reduced motion, and mobile', async ({
	app
}) => {
	const { evaluate, page, waitFor } = app;

	const installSampler = async () => {
		await evaluate(`(() => {
			const parseScale = (transform) => {
				if (!transform || transform === 'none') return 1;
				const match = transform.match(/^matrix\\(([^)]+)\\)$/);
				if (!match) return 1;
				const [a, b] = match[1].split(',').map((v) => parseFloat(v.trim()));
				return Math.hypot(a, b);
			};
			const snapshot = () => {
				const overlay = document.querySelector('[data-content-overlay]');
				const overlayStyle = overlay ? getComputedStyle(overlay) : null;
				const overlayRectRaw = overlay ? overlay.getBoundingClientRect() : null;
				const menu = document.querySelector('[data-account-menu-content][data-state="open"]');
				const menuStyle = menu ? getComputedStyle(menu) : null;
				const menuRectRaw = menu ? menu.getBoundingClientRect() : null;
				const menuPositioned = Boolean(
					menu &&
					menuRectRaw &&
					menuRectRaw.width > 0 &&
					menuRectRaw.height > 0 &&
					menuRectRaw.top >= -2 &&
					menuRectRaw.bottom <= window.innerHeight + 2 &&
					menuRectRaw.left >= -2
				);
				const sheet = document.querySelector('[data-sidebar="sidebar"][data-mobile="true"][data-state="open"]');
				return {
					overlayPresent: Boolean(overlay),
					overlayOpacity: overlayStyle ? parseFloat(overlayStyle.opacity) : 0,
					overlayRect: overlayRectRaw
						? {
								left: overlayRectRaw.left,
								top: overlayRectRaw.top,
								width: overlayRectRaw.width,
								height: overlayRectRaw.height
							}
						: null,
					menuOpen: Boolean(menu),
					menuPositioned,
					menuOpacity: menuStyle ? parseFloat(menuStyle.opacity) : 0,
					menuScale: menuStyle ? parseScale(menuStyle.transform) : 0,
					menuMorphingFromOverlay: menu ? menu.getAttribute('data-morphing-from-overlay') : null,
					menuAnimationName: menuStyle ? menuStyle.animationName : null,
					menuRect: menuRectRaw
						? {
								left: menuRectRaw.left,
								top: menuRectRaw.top,
								width: menuRectRaw.width,
								height: menuRectRaw.height
							}
						: null,
					mobileSheetOpen: Boolean(sheet)
				};
			};
			window.__returnFrames = [];
			window.__returnSampling = true;
			const tickFrame = () => {
				if (!window.__returnSampling) return;
				window.__returnFrames.push(snapshot());
				requestAnimationFrame(tickFrame);
			};
			window.__returnFrames.push(snapshot());
			requestAnimationFrame(tickFrame);
		})()`);
	};

	const stopSampler = async (): Promise<ReturnFrameSample[]> => {
		await evaluate('new Promise((resolve) => requestAnimationFrame(() => resolve()))');
		return evaluate<ReturnFrameSample[]>(`(() => {
			window.__returnSampling = false;
			return window.__returnFrames;
		})()`);
	};

	const openDesktopPanel = async (panel: 'settings' | 'notifications') => {
		await page.locator('[data-account-menu-trigger]').click();
		await waitFor(`!!document.querySelector('[data-account-menu-content][data-state="open"]')`);
		await app.waitForAnimations('[data-account-menu-content]');
		const itemSelector =
			panel === 'settings' ? '[data-account-menu-settings]' : '[data-account-menu-notifications]';
		await evaluate(`document.querySelector(${JSON.stringify(itemSelector)}).click()`);
		await waitFor(
			`!!document.querySelector('[data-content-overlay][data-overlay-panel="${panel}"][data-overlay-state="open"]')`
		);
	};

	const assertDesktopReturnContinuity = async (
		panel: 'settings' | 'notifications',
		trigger: 'header-back' | 'history-back',
		options: { reducedMotion?: boolean; label: string }
	) => {
		await installSampler();
		if (trigger === 'header-back') {
			await evaluate(`document.querySelector('[data-overlay-back]').click()`);
		} else {
			await evaluate('history.back()');
		}
		await waitFor(
			`!document.querySelector('[data-content-overlay]') && !!document.querySelector('[data-account-menu-content][data-state="open"]')`
		);
		await app.waitForAnimations('[data-account-menu-content]');
		const frames = await stopSampler();

		assert.equal(frames.length > 0, true, `${options.label}: captured animation frames`);

		const gapFrames = frames.filter(
			(frame) =>
				!(frame.overlayPresent && frame.overlayOpacity >= 0.95) &&
				!(frame.menuOpen && frame.menuPositioned && frame.menuOpacity >= 0.95)
		);
		assert.deepEqual(
			gapFrames,
			[],
			`${options.label}: expected zero blank/faded gap frames during return`
		);

		const firstMenuFrame = frames.find((frame) => frame.menuOpen && frame.menuPositioned);
		assert.ok(firstMenuFrame, `${options.label}: observed positioned account menu frame`);
		assert.equal(
			firstMenuFrame.menuOpacity >= 0.95,
			true,
			`${options.label}: account menu arrives opaque (got opacity=${firstMenuFrame.menuOpacity})`
		);
		assert.equal(
			firstMenuFrame.menuScale >= 0.99,
			true,
			`${options.label}: account menu skips scale(0.18) pop-in (got scale=${firstMenuFrame.menuScale})`
		);

		const finalMenuRect = frames.at(-1)?.menuRect;
		assert.ok(finalMenuRect, `${options.label}: captured final menu rect`);

		if (!options.reducedMotion) {
			assert.equal(
				firstMenuFrame.menuMorphingFromOverlay,
				'true',
				`${options.label}: marks menu shell as morphing-from-overlay`
			);
			assert.equal(
				firstMenuFrame.menuAnimationName,
				'none',
				`${options.label}: menu shell skips pop-in animation`
			);
			const undersizedOverlayFrames = frames.filter(
				(frame) =>
					frame.overlayPresent &&
					frame.overlayRect &&
					(frame.overlayRect.width < finalMenuRect.width - 2 ||
						frame.overlayRect.height < finalMenuRect.height - 2)
			);
			assert.deepEqual(
				undersizedOverlayFrames,
				[],
				`${options.label}: overlay never collapses past account menu dimensions to corner anchor`
			);
		}

		const expectedAttr =
			panel === 'settings' ? 'data-account-menu-settings' : 'data-account-menu-notifications';
		assert.equal(
			await evaluate(`document.activeElement?.hasAttribute(${JSON.stringify(expectedAttr)})`),
			true,
			`${options.label}: restores focus to ${expectedAttr}`
		);

		// Cleanly dismiss menu before next scenario.
		await evaluate('history.back()');
		await waitFor(`!document.querySelector('[data-account-menu-content][data-state="open"]')`);
		await app.waitForAnimations('[data-account-menu-content]');
	};

	const params = new URLSearchParams({ harness: 'settings', open: 'true', theme: 'dark' });

	// 1) Desktop normal motion: Settings & Notifications via both header Back and browser Back.
	await page.emulateMedia({ reducedMotion: 'no-preference' });
	await app.viewport(1200, 800);
	await page.goto(`/app/chat/twitch/maya?${params}`, { waitUntil: 'domcontentloaded' });
	await waitFor(`!!document.querySelector('[data-account-menu-trigger]')`);

	await openDesktopPanel('settings');
	await assertDesktopReturnContinuity('settings', 'header-back', {
		label: 'desktop settings header Back'
	});

	await openDesktopPanel('settings');
	await assertDesktopReturnContinuity('settings', 'history-back', {
		label: 'desktop settings history Back'
	});

	await openDesktopPanel('notifications');
	await assertDesktopReturnContinuity('notifications', 'header-back', {
		label: 'desktop notifications header Back'
	});

	await openDesktopPanel('notifications');
	await assertDesktopReturnContinuity('notifications', 'history-back', {
		label: 'desktop notifications history Back'
	});

	// 2) Desktop sidebar collapsed while Settings is open: live return anchor tracks collapsed sidebar.
	await openDesktopPanel('settings');
	await page.click('[data-sidebar="header"] [data-sidebar="trigger"]');
	await waitFor(`document.querySelector('[data-state="collapsed"][data-collapsible="icon"]')`);
	await app.waitForAnimations('[data-sidebar="panel"]');
	await assertDesktopReturnContinuity('settings', 'header-back', {
		label: 'desktop settings after sidebar collapse'
	});

	// Verify normal trigger click after Back still plays morph-popover-enter (not handoff mode).
	await page.locator('[data-account-menu-trigger]').click();
	await waitFor(`!!document.querySelector('[data-account-menu-content][data-state="open"]')`);
	const normalOpenState = await evaluate<{
		morphingFromAttr: string | null;
		animationName: string;
	}>(`(() => {
		const menu = document.querySelector('[data-account-menu-content]');
		return {
			morphingFromAttr: menu.getAttribute('data-morphing-from-overlay'),
			animationName: getComputedStyle(menu).animationName
		};
	})()`);
	assert.deepEqual(normalOpenState, {
		morphingFromAttr: null,
		animationName: 'morph-popover-enter'
	});
	await page.keyboard.press('Escape');
	await waitFor(`!document.querySelector('[data-account-menu-content]')`);

	// 3) Desktop reduced motion: zero blank frames and immediate clean handoff for Settings & Notifications.
	await page.emulateMedia({ reducedMotion: 'reduce' });
	await page.goto(`/app/chat/twitch/maya?${params}`, { waitUntil: 'domcontentloaded' });
	await waitFor(`!!document.querySelector('[data-account-menu-trigger]')`);

	await openDesktopPanel('settings');
	await assertDesktopReturnContinuity('settings', 'header-back', {
		reducedMotion: true,
		label: 'reduced-motion settings header Back'
	});

	await openDesktopPanel('notifications');
	await assertDesktopReturnContinuity('notifications', 'history-back', {
		reducedMotion: true,
		label: 'reduced-motion notifications history Back'
	});

	// 4) Mobile (< 768px) normal motion: overlapping mobile Sheet + overlay close has zero blank frames.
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

	await installSampler();
	await evaluate(`document.querySelector('[data-overlay-back]').click()`);
	await waitFor(
		`!document.querySelector('[data-content-overlay]') && !!document.querySelector('[data-sidebar="sidebar"][data-mobile="true"]') && !!document.querySelector('[data-account-menu-content][data-state="open"]')`
	);
	const mobileFrames = await stopSampler();
	const mobileGapFrames = mobileFrames.filter(
		(frame) =>
			!(frame.overlayPresent && frame.overlayOpacity > 0) &&
			!frame.mobileSheetOpen &&
			!(frame.menuOpen && frame.menuPositioned && frame.menuOpacity > 0)
	);
	assert.deepEqual(
		mobileGapFrames,
		[],
		'mobile Settings header Back maintains a visible surface on every frame'
	);
	assert.equal(
		await evaluate(`document.activeElement?.hasAttribute('data-account-menu-settings')`),
		true,
		'mobile Settings header Back focuses Settings menu item'
	);
});

interface PanelReturnFrameSample {
	panel: string | null;
	size: string | null;
	state: string | null;
	overlayPresent: boolean;
	cardOpacity: number;
	cardRect: { left: number; top: number; width: number; height: number } | null;
	collapseAnim: {
		fromRect: { left: number; top: number; width: number; height: number };
		toRect: { left: number; top: number; width: number; height: number };
		progress: number;
	} | null;
	scrimKind: string | null;
	scrimOpacity: number;
	innerOpacity: number;
}

test('returning from Settings to Notifications collapses smoothly with continuous card, scrim fade-out, live layout tracking, reduced motion, mobile, and rapid Back', async ({
	app
}) => {
	const { evaluate, page, waitFor } = app;

	const installPanelSampler = async () => {
		await evaluate(`(() => {
			const parseRectKeyframe = (kf) => {
				if (!kf) return null;
				const left = parseFloat(String(kf.left ?? ''));
				const top = parseFloat(String(kf.top ?? ''));
				const width = parseFloat(String(kf.width ?? ''));
				const height = parseFloat(String(kf.height ?? ''));
				if ([left, top, width, height].some((value) => !Number.isFinite(value))) return null;
				return { left, top, width, height };
			};
			const snapshot = () => {
				const overlay = document.querySelector('[data-content-overlay]');
				const overlayStyle = overlay ? getComputedStyle(overlay) : null;
				const overlayRectRaw = overlay ? overlay.getBoundingClientRect() : null;
				const scrim = document.querySelector('[data-content-overlay-scrim]');
				const scrimStyle = scrim ? getComputedStyle(scrim) : null;
				const inner = overlay?.firstElementChild ?? null;
				const innerStyle = inner ? getComputedStyle(inner) : null;
				let collapseAnim = null;
				if (
					overlay &&
					overlay.getAttribute('data-overlay-panel') === 'settings' &&
					overlay.getAttribute('data-overlay-state') === 'closing'
				) {
					for (const animation of overlay.getAnimations?.() ?? []) {
						const effect = animation.effect;
						if (!(effect instanceof KeyframeEffect)) continue;
						const keyframes = effect.getKeyframes();
						const fromRect = parseRectKeyframe(keyframes[0]);
						const toRect = parseRectKeyframe(keyframes.at(-1));
						const progress = effect.getComputedTiming().progress;
						if (fromRect && toRect && typeof progress === 'number') {
							collapseAnim = { fromRect, toRect, progress };
							break;
						}
					}
				}
				return {
					panel: overlay ? overlay.getAttribute('data-overlay-panel') : null,
					size: overlay ? overlay.getAttribute('data-overlay-size') : null,
					state: overlay ? overlay.getAttribute('data-overlay-state') : null,
					overlayPresent: Boolean(overlay),
					cardOpacity: overlayStyle ? parseFloat(overlayStyle.opacity) : 0,
					cardRect: overlayRectRaw
						? {
								left: overlayRectRaw.left,
								top: overlayRectRaw.top,
								width: overlayRectRaw.width,
								height: overlayRectRaw.height
							}
						: null,
					collapseAnim,
					scrimKind: scrim ? scrim.getAttribute('data-overlay-scrim') : null,
					scrimOpacity: scrimStyle ? parseFloat(scrimStyle.opacity) : 0,
					innerOpacity: innerStyle ? parseFloat(innerStyle.opacity) : 0
				};
			};
			window.__panelReturnFrames = [];
			window.__panelReturnSampling = true;
			const tickFrame = () => {
				if (!window.__panelReturnSampling) return;
				window.__panelReturnFrames.push(snapshot());
				requestAnimationFrame(tickFrame);
			};
			window.__panelReturnFrames.push(snapshot());
			requestAnimationFrame(tickFrame);
		})()`);
	};

	const stopPanelSampler = async (): Promise<PanelReturnFrameSample[]> => {
		await evaluate('new Promise((resolve) => requestAnimationFrame(() => resolve()))');
		return evaluate<PanelReturnFrameSample[]>(`(() => {
			window.__panelReturnSampling = false;
			return window.__panelReturnFrames;
		})()`);
	};

	const openSettingsFromNotifications = async (options: { viaEmptyCta?: boolean } = {}) => {
		await page.locator('[data-account-menu-trigger]').click();
		await waitFor(`!!document.querySelector('[data-account-menu-content][data-state="open"]')`);
		await app.waitForAnimations('[data-account-menu-content]');
		await evaluate(`document.querySelector('[data-account-menu-notifications]').click()`);
		await waitFor(
			`!!document.querySelector('[data-content-overlay][data-overlay-panel="notifications"][data-overlay-state="open"]')`
		);
		if (options.viaEmptyCta) {
			await evaluate(`document.querySelector('[data-notifications-filter="go_live"]').click()`);
			await waitFor(`!!document.querySelector('[data-notifications-empty-settings]')`);
			await evaluate(`document.querySelector('[data-notifications-empty-settings]').click()`);
		} else {
			await evaluate(`document.querySelector('[data-notifications-settings]').click()`);
		}
		await waitFor(
			`!!document.querySelector('[data-content-overlay][data-overlay-panel="settings"][data-overlay-state="open"]')`
		);
	};

	const assertSettingsToNotificationsContinuity = async (
		trigger: 'header-back' | 'history-back',
		options: { reducedMotion?: boolean; expectedFocusAttr: string; label: string }
	) => {
		await installPanelSampler();
		if (trigger === 'header-back') {
			await evaluate(`document.querySelector('[data-overlay-back]').click()`);
		} else {
			await evaluate('history.back()');
		}
		await waitFor(
			`!!document.querySelector('[data-content-overlay][data-overlay-panel="notifications"][data-overlay-state="open"]')`
		);
		const frames = await stopPanelSampler();

		assert.equal(frames.length > 0, true, `${options.label}: captured animation frames`);

		const gapFrames = frames.filter((frame) => !frame.overlayPresent || frame.cardOpacity < 0.95);
		assert.deepEqual(
			gapFrames,
			[],
			`${options.label}: expected continuous opaque card across every frame`
		);

		const finalFrame = frames.at(-1);
		assert.ok(finalFrame?.cardRect, `${options.label}: captured final notifications rect`);
		assert.equal(finalFrame.panel, 'notifications');
		assert.equal(finalFrame.size, 'compact');

		if (!options.reducedMotion) {
			const settingsClosingFrames = frames.filter(
				(frame) => frame.panel === 'settings' && frame.state === 'closing'
			);
			assert.equal(
				settingsClosingFrames.length > 0,
				true,
				`${options.label}: observed Settings collapsing before swapping to Notifications`
			);
			assert.equal(
				settingsClosingFrames.every((frame) => frame.scrimKind === 'dimmed'),
				true,
				`${options.label}: dimmed scrim stays mounted to fade out during Settings collapse`
			);

			const undersizedFrames = frames.filter(
				(frame) =>
					frame.cardRect &&
					(frame.cardRect.width < finalFrame.cardRect!.width - 2 ||
						frame.cardRect.height < finalFrame.cardRect!.height - 2)
			);
			assert.deepEqual(
				undersizedFrames,
				[],
				`${options.label}: card never collapses past compact Notifications dimensions`
			);

			const firstNotifIndex = frames.findIndex((frame) => frame.panel === 'notifications');
			assert.ok(firstNotifIndex > 0, `${options.label}: observed transition into Notifications`);
			const handoffPrevFrame = frames[firstNotifIndex - 1];
			const handoffPrev = handoffPrevFrame?.cardRect;
			const handoffNext = frames[firstNotifIndex]?.cardRect;
			assert.ok(handoffPrev && handoffNext, `${options.label}: captured handoff boundary rects`);
			assert.equal(
				handoffPrevFrame.state,
				'closing',
				`${options.label}: last Settings frame before swap is still in closing collapse`
			);
			assert.ok(
				handoffPrevFrame.collapseAnim,
				`${options.label}: captured active collapse geometry animation before handoff`
			);
			const { fromRect, toRect, progress } = handoffPrevFrame.collapseAnim;
			assert.equal(
				Math.abs(toRect.left - handoffNext.left) <= 2 &&
					Math.abs(toRect.top - handoffNext.top) <= 2 &&
					Math.abs(toRect.width - handoffNext.width) <= 2 &&
					Math.abs(toRect.height - handoffNext.height) <= 2,
				true,
				`${options.label}: collapse target rect aligns with Notifications handoff rect (target=${JSON.stringify(toRect)}, next=${JSON.stringify(handoffNext)})`
			);
			assert.equal(
				Math.abs(handoffNext.left - finalFrame.cardRect.left) <= 2 &&
					Math.abs(handoffNext.top - finalFrame.cardRect.top) <= 2 &&
					Math.abs(handoffNext.width - finalFrame.cardRect.width) <= 2 &&
					Math.abs(handoffNext.height - finalFrame.cardRect.height) <= 2,
				true,
				`${options.label}: Notifications arrives at its settled compact rect (next=${JSON.stringify(handoffNext)}, final=${JSON.stringify(finalFrame.cardRect)})`
			);
			const lerp = (start: number, end: number, t: number) => start + (end - start) * t;
			const expectedPrev = {
				left: lerp(fromRect.left, handoffNext.left, progress),
				top: lerp(fromRect.top, handoffNext.top, progress),
				width: lerp(fromRect.width, handoffNext.width, progress),
				height: lerp(fromRect.height, handoffNext.height, progress)
			};
			assert.equal(
				Math.abs(handoffPrev.left - expectedPrev.left) <= 2 &&
					Math.abs(handoffPrev.top - expectedPrev.top) <= 2 &&
					Math.abs(handoffPrev.width - expectedPrev.width) <= 2 &&
					Math.abs(handoffPrev.height - expectedPrev.height) <= 2,
				true,
				`${options.label}: last Settings frame tracks collapse trajectory into Notifications (prev=${JSON.stringify(handoffPrev)}, expected=${JSON.stringify(expectedPrev)}, progress=${progress}, next=${JSON.stringify(handoffNext)})`
			);
		}

		assert.equal(
			await evaluate(
				`document.activeElement?.hasAttribute(${JSON.stringify(options.expectedFocusAttr)})`
			),
			true,
			`${options.label}: restores focus to ${options.expectedFocusAttr}`
		);

		// Dismiss cleanly before next scenario.
		await page.keyboard.press('Escape');
		await waitFor(`!document.querySelector('[data-content-overlay]')`);
	};

	const params = new URLSearchParams({ harness: 'settings', open: 'true', theme: 'dark' });

	// 1) Desktop normal motion: header Back (from empty-state CTA) and history.back() (from header gear).
	await page.emulateMedia({ reducedMotion: 'no-preference' });
	await app.viewport(1200, 800);
	await page.goto(`/app/chat/twitch/maya?${params}`, { waitUntil: 'domcontentloaded' });
	await waitFor(`!!document.querySelector('[data-account-menu-trigger]')`);

	await openSettingsFromNotifications({ viaEmptyCta: true });
	await assertSettingsToNotificationsContinuity('header-back', {
		expectedFocusAttr: 'data-notifications-empty-settings',
		label: 'desktop Settings->Notifications header Back'
	});

	await openSettingsFromNotifications();
	await assertSettingsToNotificationsContinuity('history-back', {
		expectedFocusAttr: 'data-notifications-settings',
		label: 'desktop Settings->Notifications history Back'
	});

	// 2) Desktop sidebar collapsed while Settings is open: collapse tracks updated sidebar edge.
	await openSettingsFromNotifications();
	await page.click('[data-sidebar="header"] [data-sidebar="trigger"]');
	await waitFor(`document.querySelector('[data-state="collapsed"][data-collapsible="icon"]')`);
	await app.waitForAnimations('[data-sidebar="panel"]');
	await assertSettingsToNotificationsContinuity('header-back', {
		expectedFocusAttr: 'data-notifications-settings',
		label: 'desktop Settings->Notifications after sidebar collapse'
	});
	// Restore sidebar expanded state.
	await page.click('[data-sidebar="header"] [data-sidebar="trigger"]');
	await waitFor(`document.querySelector('[data-state="expanded"]')`);
	await app.waitForAnimations('[data-sidebar="panel"]');

	// 3) Rapid double-Back during Settings -> Notifications collapse skips Notifications to Account menu.
	await openSettingsFromNotifications();
	await evaluate(`(() => {
		history.back();
		requestAnimationFrame(() => history.back());
	})()`);
	await waitFor(
		`!document.querySelector('[data-content-overlay]') && !!document.querySelector('[data-account-menu-content][data-state="open"]')`
	);
	assert.equal(
		await evaluate(`document.activeElement?.hasAttribute('data-account-menu-notifications')`),
		true,
		'rapid double-Back mid-collapse lands on Account menu with Notifications focused'
	);
	await page.keyboard.press('Escape');
	await waitFor(`!document.querySelector('[data-account-menu-content][data-state="open"]')`);

	// 4) Desktop reduced motion: zero blank frames and clean instant swap.
	await page.emulateMedia({ reducedMotion: 'reduce' });
	await page.goto(`/app/chat/twitch/maya?${params}`, { waitUntil: 'domcontentloaded' });
	await waitFor(`!!document.querySelector('[data-account-menu-trigger]')`);
	await openSettingsFromNotifications();
	await assertSettingsToNotificationsContinuity('header-back', {
		reducedMotion: true,
		expectedFocusAttr: 'data-notifications-settings',
		label: 'reduced-motion Settings->Notifications header Back'
	});

	// 5) Mobile (< 640px) normal motion: smooth collapse-then-reveal to compact Notifications.
	await page.emulateMedia({ reducedMotion: 'no-preference' });
	await app.viewport(480, 800);
	await page.goto(`/app/chat/twitch/maya?${params}`, { waitUntil: 'domcontentloaded' });
	await waitFor(`!!document.querySelector('[data-sidebar="trigger"]')`);

	await page.locator('[data-sidebar="trigger"]').click();
	await waitFor(`!!document.querySelector('[data-sidebar="sidebar"][data-mobile="true"]')`);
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
	await assertSettingsToNotificationsContinuity('header-back', {
		expectedFocusAttr: 'data-notifications-settings',
		label: 'mobile Settings->Notifications header Back'
	});
});
