import assert from 'node:assert/strict';
import { test } from '../support/browser/fixtures';

const themes = [
	{ name: 'desktop-dark', width: 1200, height: 800, open: true, theme: 'dark' },
	{ name: 'desktop-light', width: 1200, height: 800, open: true, theme: 'light' },
	{ name: 'narrow-dark', width: 820, height: 680, open: false, theme: 'dark' }
] as const;

const SAMPLE_NOTIFICATIONS = {
	latest_sequence: 3,
	last_read_sequence: 1,
	seen_sequences: [],
	items: [
		{
			kind: 'mention',
			sequence: 1,
			provider: 'twitch',
			timestamp: '2026-12-13T11:55:00Z',
			formatted_time: '11:55 AM',
			channel_id: '1',
			channel_login: 'maya',
			channel_display_name: 'Maya',
			sender_id: '10',
			sender_login: 'olderchatter',
			sender_name: 'OlderChatter',
			sender_color: '#60a5fa',
			badges: [],
			message_id: 'm1',
			text: 'welcome back @jerod',
			fragments: [
				{ Text: { index: 0, text: 'welcome back ' } },
				{
					Mention: {
						index: 1,
						text: '@jerod',
						user_id: '2',
						login: 'jerod',
						display_name: 'jerod'
					}
				}
			]
		},
		{
			kind: 'go_live',
			sequence: 2,
			provider: 'twitch',
			timestamp: '2026-12-13T12:01:00Z',
			formatted_time: '12:01 PM',
			channel_id: '3',
			channel_login: 'luna',
			channel_display_name: 'Luna',
			profile_image_url: '',
			stream_id: 's-luna-1',
			title: 'Cozy late-night Hollow Knight run',
			game_name: 'Hollow Knight',
			started_at: '2026-12-13T12:01:00Z'
		},
		{
			kind: 'mention',
			sequence: 3,
			provider: 'twitch',
			timestamp: '2026-12-13T12:04:00Z',
			formatted_time: '12:04 PM',
			channel_id: '1',
			channel_login: 'maya',
			channel_display_name: 'Maya',
			sender_id: '11',
			sender_login: 'alex',
			sender_name: 'Alex',
			sender_color: '#34d399',
			badges: [
				{
					set_id: 'moderator',
					id: '1',
					info: '',
					badge: {
						set_id: 'moderator',
						id: '1',
						image_url_1x:
							'data:image/svg+xml,<svg xmlns="http://www.w3.org/2000/svg" width="18" height="18"><rect width="18" height="18" rx="3" fill="%2322c55e"/></svg>',
						image_url_2x:
							'data:image/svg+xml,<svg xmlns="http://www.w3.org/2000/svg" width="36" height="36"><rect width="36" height="36" rx="6" fill="%2322c55e"/></svg>',
						image_url_4x:
							'data:image/svg+xml,<svg xmlns="http://www.w3.org/2000/svg" width="72" height="72"><rect width="72" height="72" rx="12" fill="%2322c55e"/></svg>',
						title: 'Moderator',
						description: 'Channel moderator'
					}
				}
			],
			message_id: 'm3',
			text: 'hey @jerod ready for raid?',
			fragments: [
				{ Text: { index: 0, text: 'hey ' } },
				{
					Mention: {
						index: 1,
						text: '@jerod',
						user_id: '2',
						login: 'jerod',
						display_name: 'jerod'
					}
				},
				{ Text: { index: 2, text: ' ready for raid? ' } },
				{
					Emote: {
						index: 3,
						emote: {
							id: 'e-wave',
							name: 'peepoHey',
							tier: '',
							emote_type: '',
							emote_set_id: '',
							format: ['static'],
							scale: ['1.0'],
							theme_mode: ['dark'],
							url: 'data:image/svg+xml,<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24"><circle cx="12" cy="12" r="10" fill="%236d28d9"/></svg>',
							provider: '7TV',
							scope: 'Channel'
						}
					}
				}
			]
		}
	]
};

for (const scenario of themes) {
	test(`notifications morph overlay, badges, rich rows, read-on-close, and settings jump (${scenario.name})`, async ({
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
			await waitFor(`!!document.querySelector('[data-account-menu-notifications]')`);
			await app.waitForAnimations('[role="menu"]');
		};

		const openNotifications = async () => {
			await openAccountMenu();
			await evaluate(`document.querySelector('[data-account-menu-notifications]').click()`);
			await waitFor(
				`!!document.querySelector('[data-content-overlay][data-overlay-panel="notifications"][data-overlay-state="open"]')`
			);
		};

		await app.viewport(scenario.width, scenario.height);
		const params = new URLSearchParams({
			harness: 'settings',
			open: String(scenario.open),
			theme: scenario.theme
		});
		await app.page.goto(`/app?${params}`, { waitUntil: 'domcontentloaded' });
		await waitFor(`!!document.querySelector('[data-account-menu-trigger]')`);

		// Push 2 unread + 1 read session notifications (total 3, unread 2).
		await evaluate(
			`window.settingsNative.setNotifications(${JSON.stringify(SAMPLE_NOTIFICATIONS)})`
		);
		await waitFor(
			`document.querySelector('[data-notifications-unread-badge]')?.textContent?.trim() === '2'`
		);

		// Verify top-right cutout badge sits on the right side of the avatar.
		const badgeGeometry = await evaluate<{ badgeRightSide: boolean; label: string }>(`(() => {
			const badge = document.querySelector('[data-notifications-unread-badge]');
			const avatar = badge.parentElement.getBoundingClientRect();
			const rect = badge.getBoundingClientRect();
			return {
				badgeRightSide: rect.left + rect.width / 2 >= avatar.left + avatar.width / 2,
				label: badge.textContent.trim()
			};
		})()`);
		assert.equal(badgeGeometry.badgeRightSide, true);
		assert.equal(badgeGeometry.label, '2');

		// Open menu and check matching count pill on Notifications item.
		await openAccountMenu();
		const menuBadge = await evaluate<string>(
			`document.querySelector('[data-notifications-menu-badge]')?.textContent?.trim() ?? ''`
		);
		assert.equal(menuBadge, '2');

		// Open Notifications overlay and verify compact bottom-left anchored geometry + transparent scrim.
		await evaluate(`document.querySelector('[data-account-menu-notifications]').click()`);
		await waitFor(
			`!!document.querySelector('[data-content-overlay][data-overlay-panel="notifications"][data-overlay-state="open"]')`
		);

		const overlayMetrics = await evaluate<{
			width: number;
			height: number;
			contentWidth: number;
			contentHeight: number;
			bottomGap: number;
			leftGap: number;
			scrimMode: string;
			scrimBg: string;
		}>(`(() => {
			const area = document.querySelector('[data-app-content-area]').getBoundingClientRect();
			const card = document.querySelector('[data-content-overlay]').getBoundingClientRect();
			const scrim = document.querySelector('[data-content-overlay-scrim]');
			return {
				width: Math.round(card.width),
				height: Math.round(card.height),
				contentWidth: Math.round(area.width),
				contentHeight: Math.round(area.height),
				bottomGap: Math.round(area.bottom - card.bottom),
				leftGap: Math.round(card.left - area.left),
				scrimMode: scrim.dataset.overlayScrim ?? '',
				scrimBg: getComputedStyle(scrim).backgroundColor
			};
		})()`);
		assert.equal(overlayMetrics.scrimMode, 'transparent');
		assert.equal(overlayMetrics.scrimBg, 'rgba(0, 0, 0, 0)');
		assert.equal(overlayMetrics.width <= 378 && overlayMetrics.width >= 300, true);
		assert.equal(overlayMetrics.width < overlayMetrics.contentWidth - 80, true);
		assert.equal(overlayMetrics.bottomGap <= 16, true);
		assert.equal(overlayMetrics.leftGap <= 16, true);

		// Verify newest-first order, 2 unread highlighted rows, and 1 read row.
		const rowState = await evaluate<Array<{ seq: string; kind: string; unread: boolean }>>(`
			Array.from(document.querySelectorAll('[data-notification-row]')).map((el) => ({
				seq: el.dataset.notificationSequence,
				kind: el.dataset.notificationRow,
				unread: el.dataset.notificationUnread === 'true'
			}))
		`);
		assert.deepEqual(rowState, [
			{ seq: '3', kind: 'mention', unread: true },
			{ seq: '2', kind: 'go_live', unread: true },
			{ seq: '1', kind: 'mention', unread: false }
		]);

		// Rich mention rendering: clicking author opens user card without closing Notifications.
		await evaluate(
			`document.querySelector('[data-notification-sequence="3"] [data-chat-username="author"]').click()`
		);
		await waitFor(`window.settingsNative.userCardOpens.length === 1`);
		const stillOpenAfterUserCard = await evaluate<boolean>(
			`!!document.querySelector('[data-content-overlay][data-overlay-panel="notifications"][data-overlay-state="open"]')`
		);
		assert.equal(stillOpenAfterUserCard, true);

		// Type filters narrow cleanly.
		await evaluate(`document.querySelector('[data-notifications-filter="go_live"]').click()`);
		await waitFor(`document.querySelectorAll('[data-notification-row]').length === 1`);
		await evaluate(`document.querySelector('[data-notifications-filter="mentions"]').click()`);
		await waitFor(`document.querySelectorAll('[data-notification-row]').length === 2`);
		await evaluate(`document.querySelector('[data-notifications-filter="all"]').click()`);
		await waitFor(`document.querySelectorAll('[data-notification-row]').length === 3`);

		// Closing via transparent click-away marks read, clears avatar badge, and focuses main.
		await evaluate(`document.querySelector('[data-content-overlay-scrim]').click()`);
		await waitFor(`!document.querySelector('[data-content-overlay]')`);
		await waitFor(`!document.querySelector('[data-notifications-unread-badge]')`);
		assert.equal(
			await evaluate(`document.activeElement?.matches('main[data-app-main]')`),
			true,
			'Notifications scrim close focuses main landmark on Home'
		);

		// Reopening shows previously unread items as read.
		await openNotifications();
		const unreadAfterReopen = await evaluate<number>(
			`document.querySelectorAll('[data-notification-unread="true"]').length`
		);
		assert.equal(unreadAfterReopen, 0);

		// Clicking Settings shortcut in header morphs directly into Settings -> Notifications.
		await evaluate(`document.querySelector('[data-notifications-settings]').click()`);
		await waitFor(
			`!!document.querySelector('[data-content-overlay][data-overlay-panel="settings"][data-overlay-state="open"]')`
		);
		const settingsNotificationsActive = await evaluate<string | null>(
			`document.querySelector('[data-settings-category="notifications"]')?.getAttribute('aria-current') ?? null`
		);
		assert.equal(settingsNotificationsActive, 'page');

		// Close Settings via Escape after Notifications morph and verify Home focus restoration.
		await pressKey('Escape');
		await waitFor(`!document.querySelector('[data-content-overlay]')`);
		assert.equal(
			await evaluate(`document.activeElement?.matches('main[data-app-main]')`),
			true,
			'Settings Escape after Notifications morph focuses main landmark on Home'
		);

		// Reopen Notifications -> morph to Settings -> click avatar trigger to swap cleanly without overlap.
		await openNotifications();
		await evaluate(`document.querySelector('[data-notifications-settings]').click()`);
		await waitFor(
			`!!document.querySelector('[data-content-overlay][data-overlay-panel="settings"][data-overlay-state="open"]')`
		);
		await app.page.locator('[data-account-menu-trigger]').click();
		await waitFor(`!!document.querySelector('[data-account-menu-content][data-state="open"]')`);
		assert.equal(
			await evaluate(`!!document.querySelector('[data-content-overlay]')`),
			false,
			'Settings overlay closes immediately when opening the account menu'
		);
		await pressKey('Escape');
		await waitFor(`!document.querySelector('[data-account-menu-content]')`);
		assert.equal(
			await evaluate(`document.activeElement?.matches('main[data-app-main]')`),
			true,
			'Account menu Escape after Settings swap focuses main landmark on Home'
		);

		// Reopen Notifications, then click the avatar trigger to swap cleanly without overlapping Notifications.
		await openNotifications();
		await app.page.locator('[data-account-menu-trigger]').click();
		await waitFor(`!!document.querySelector('[data-account-menu-content][data-state="open"]')`);
		assert.equal(
			await evaluate(`!!document.querySelector('[data-content-overlay]')`),
			false,
			'Notifications overlay closes immediately when opening the account menu'
		);
		await evaluate(`document.querySelector('[data-account-menu-notifications]').click()`);
		await waitFor(
			`!!document.querySelector('[data-content-overlay][data-overlay-panel="notifications"][data-overlay-state="open"]')`
		);

		// Click a notification row to jump to channel.
		await evaluate(`document.querySelector('[data-notification-sequence="2"]').click()`);
		await waitFor(`!document.querySelector('[data-content-overlay]')`);
		const navigatedPath = await evaluate<string>(`location.pathname`);
		assert.equal(navigatedPath, '/app/chat/twitch/luna');
		await waitFor(`!!document.querySelector('[data-chat-input]')`);

		// Dismissing Notifications via Escape in a chat room focuses chat input.
		await openNotifications();
		await pressKey('Escape');
		await waitFor(`!document.querySelector('[data-content-overlay]')`);
		assert.equal(
			await evaluate(`document.activeElement?.matches('[data-chat-input]')`),
			true,
			'Notifications Escape focuses chat input in chat'
		);

		// Verify 9+ avatar cap and 99+ menu cap, read-on-swap via avatar click, and Clear all.
		const manyItems = Array.from({ length: 105 }, (_, i) => ({
			...SAMPLE_NOTIFICATIONS.items[1],
			sequence: i + 10,
			stream_id: `s-bulk-${i}`
		}));
		await evaluate(
			`window.settingsNative.setNotifications(${JSON.stringify({
				latest_sequence: 114,
				last_read_sequence: 9,
				seen_sequences: [],
				items: manyItems
			})})`
		);
		await waitFor(
			`document.querySelector('[data-notifications-unread-badge]')?.textContent?.trim() === '9+'`
		);
		await openAccountMenu();
		const bulkMenuBadge = await evaluate<string>(
			`document.querySelector('[data-notifications-menu-badge]')?.textContent?.trim() ?? ''`
		);
		assert.equal(bulkMenuBadge, '99+');
		await evaluate(`document.querySelector('[data-account-menu-notifications]').click()`);
		await waitFor(
			`!!document.querySelector('[data-content-overlay][data-overlay-panel="notifications"][data-overlay-state="open"]')`
		);

		// Swapping from unread Notifications to the account menu closes the overlay and flushes read state.
		await app.page.locator('[data-account-menu-trigger]').click();
		await waitFor(`!!document.querySelector('[data-account-menu-content][data-state="open"]')`);
		assert.equal(
			await evaluate(`!!document.querySelector('[data-content-overlay]')`),
			false,
			'Unread Notifications overlay closes immediately on avatar click'
		);
		await waitFor(`!document.querySelector('[data-notifications-unread-badge]')`);
		await waitFor(`!document.querySelector('[data-notifications-menu-badge]')`);

		await evaluate(`document.querySelector('[data-account-menu-notifications]').click()`);
		await waitFor(
			`!!document.querySelector('[data-content-overlay][data-overlay-panel="notifications"][data-overlay-state="open"]')`
		);
		await evaluate(`document.querySelector('[data-notifications-clear]').click()`);
		await waitFor(`!!document.querySelector('[data-notifications-empty="all"]')`);
		await waitFor(`!document.querySelector('[data-notifications-unread-badge]')`);
	});
}

test('visible mentions track live-edge/overlay visibility, preserve chat highlight, and keep unrelated unread counts accurate', async ({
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
		await waitFor(`!!document.querySelector('[data-account-menu-notifications]')`);
		await app.waitForAnimations('[role="menu"]');
	};

	await app.viewport(1200, 800);
	await app.page.goto('/app/chat/twitch/rooma?harness=chat-engine', {
		waitUntil: 'domcontentloaded'
	});
	await waitFor(`document.querySelectorAll('[data-chat-message-index]').length >= 3`);

	// Live-edge visibility reports rooma once initial snapshot has rendered.
	await waitFor(
		`window.chatNative.currentVisibility?.provider === 'twitch' && window.chatNative.currentVisibility?.login === 'rooma'`
	);

	// Push enough messages to make the timeline scrollable so scrolling away pauses chat.
	await evaluate(`(() => {
		for (let i = 0; i < 40; i++) window.chatNative.push('rooma', 'filler message ' + i);
	})()`);
	await waitFor(`document.querySelectorAll('[data-chat-message-index]').length >= 43`);

	// Start with two unrelated unread items (mention in roomb + go-live for luna) and one seen mention in rooma.
	const withVisibleMention = {
		latest_sequence: 3,
		last_read_sequence: 0,
		seen_sequences: [3],
		items: [
			{
				...SAMPLE_NOTIFICATIONS.items[0],
				sequence: 1,
				channel_id: 'roomb',
				channel_login: 'roomb',
				channel_display_name: 'Room B',
				message_id: 'unread-roomb'
			},
			{
				...SAMPLE_NOTIFICATIONS.items[1],
				sequence: 2
			},
			{
				...SAMPLE_NOTIFICATIONS.items[2],
				sequence: 3,
				channel_id: 'rooma',
				channel_login: 'rooma',
				channel_display_name: 'Room A',
				message_id: 'seen-rooma'
			}
		]
	};
	await evaluate(`(() => {
		window.chatNative.custom('rooma', {
			message_id: 'seen-rooma',
			text: 'hey @jerod right here',
			mentions_current_user: true,
			fragments: [{ Text: { index: 0, text: 'hey @jerod right here' } }]
		});
		window.chatNative.setNotifications(${JSON.stringify(withVisibleMention)});
	})()`);

	// Mention stays highlighted in live chat while unread badge stays at 2 (not 3).
	await waitFor(`!!document.querySelector('[data-chat-mention-highlight="true"]')`);
	await waitFor(
		`document.querySelector('[data-notifications-unread-badge]')?.textContent?.trim() === '2'`
	);

	// Scrolling away pauses chat and clears live-chat visibility.
	await evaluate(`(() => {
		const timeline = document.querySelector('[data-chat-timeline]');
		timeline.dispatchEvent(new WheelEvent('wheel', { deltaY: -200, bubbles: true }));
		timeline.scrollTop = Math.max(0, timeline.scrollTop - 200);
		timeline.dispatchEvent(new Event('scroll'));
	})()`);
	await waitFor(`!!document.querySelector('button[aria-label^="Jump to"]')`);
	await waitFor(`window.chatNative.currentVisibility === null`);

	// Resuming to bottom restores live-chat visibility for rooma.
	await evaluate(`document.querySelector('button[aria-label^="Jump to"]').click()`);
	await waitFor(`!document.querySelector('button[aria-label^="Jump to"]')`);
	await waitFor(
		`window.chatNative.currentVisibility?.provider === 'twitch' && window.chatNative.currentVisibility?.login === 'rooma'`
	);

	// Opening Notifications overlay covers chat (clears visibility) and shows seq 3 as read while seqs 1 & 2 remain unread.
	await openAccountMenu();
	assert.equal(
		await evaluate<string>(
			`document.querySelector('[data-notifications-menu-badge]')?.textContent?.trim() ?? ''`
		),
		'2'
	);
	await evaluate(`document.querySelector('[data-account-menu-notifications]').click()`);
	await waitFor(
		`!!document.querySelector('[data-content-overlay][data-overlay-panel="notifications"][data-overlay-state="open"]')`
	);
	await waitFor(`window.chatNative.currentVisibility === null`);

	const rowState = await evaluate<Array<{ seq: string; unread: boolean }>>(`
		Array.from(document.querySelectorAll('[data-notification-row]')).map((el) => ({
			seq: el.dataset.notificationSequence,
			unread: el.dataset.notificationUnread === 'true'
		}))
	`);
	assert.deepEqual(rowState, [
		{ seq: '3', unread: false },
		{ seq: '2', unread: true },
		{ seq: '1', unread: true }
	]);

	// Morphing to Settings overlay keeps chat covered; switch Visible mention alerts under More options.
	await evaluate(`document.querySelector('[data-notifications-settings]').click()`);
	await waitFor(
		`!!document.querySelector('[data-content-overlay][data-overlay-panel="settings"][data-overlay-state="open"]')`
	);
	await waitFor(`window.chatNative.currentVisibility === null`);
	await evaluate(`document.querySelector('[aria-controls="settings-more-notifications"]').click()`);
	await waitFor(`!!document.querySelector('#setting-notifications-visible_mention_alert_mode')`);
	assert.equal(
		await evaluate<string | null>(
			`document.querySelector('#setting-notifications-visible_mention_alert_mode')?.value`
		),
		'off'
	);
	await evaluate(`(() => {
		const select = document.querySelector('#setting-notifications-visible_mention_alert_mode');
		select.value = 'sound_only';
		select.dispatchEvent(new Event('change', { bubbles: true }));
	})()`);
	await waitFor(
		`document.querySelector('#setting-notifications-visible_mention_alert_mode')?.value === 'sound_only'`
	);
	await evaluate(`(() => {
		const select = document.querySelector('#setting-notifications-visible_mention_alert_mode');
		select.value = 'desktop_alert';
		select.dispatchEvent(new Event('change', { bubbles: true }));
	})()`);
	await waitFor(
		`document.querySelector('#setting-notifications-visible_mention_alert_mode')?.value === 'desktop_alert'`
	);

	// Closing Settings overlay restores live-chat visibility for rooma and badge is cleared after Notifications flushed read.
	await pressKey('Escape');
	await waitFor(`!document.querySelector('[data-content-overlay]')`);
	await waitFor(
		`window.chatNative.currentVisibility?.provider === 'twitch' && window.chatNative.currentVisibility?.login === 'rooma'`
	);
	await waitFor(`!document.querySelector('[data-notifications-unread-badge]')`);

	// Navigating to roomb with a held snapshot clears visibility until roomb's initial snapshot arrives.
	await evaluate(`(() => {
		window.chatNative.holdSnapshot.roomb = true;
		window.chatNative.go('roomb');
	})()`);
	await waitFor(`location.pathname === '/app/chat/twitch/roomb'`);
	await waitFor(`window.chatNative.currentVisibility === null`);
	await evaluate(`window.chatNative.releaseSnapshot('roomb')`);
	await waitFor(
		`window.chatNative.currentVisibility?.provider === 'twitch' && window.chatNative.currentVisibility?.login === 'roomb'`
	);

	// A subsequent unread mention increments badge to 1, and Clear all resets both list and badge.
	await evaluate(
		`window.chatNative.setNotifications(${JSON.stringify({
			latest_sequence: 4,
			last_read_sequence: 3,
			seen_sequences: [],
			items: [
				...withVisibleMention.items,
				{
					...SAMPLE_NOTIFICATIONS.items[0],
					sequence: 4,
					channel_id: 'rooma',
					channel_login: 'rooma',
					channel_display_name: 'Room A',
					message_id: 'unread-after-switch'
				}
			]
		})})`
	);
	await waitFor(
		`document.querySelector('[data-notifications-unread-badge]')?.textContent?.trim() === '1'`
	);
	await openAccountMenu();
	await evaluate(`document.querySelector('[data-account-menu-notifications]').click()`);
	await waitFor(
		`!!document.querySelector('[data-content-overlay][data-overlay-panel="notifications"][data-overlay-state="open"]')`
	);
	await evaluate(`document.querySelector('[data-notifications-clear]').click()`);
	await waitFor(`!!document.querySelector('[data-notifications-empty="all"]')`);
	await waitFor(`!document.querySelector('[data-notifications-unread-badge]')`);
});

test('desktop notification click dismisses open overlays, opens the target channel, and marks only the clicked notification read', async ({
	app
}) => {
	const { evaluate, waitFor } = app;
	await app.viewport(1200, 800);
	const params = new URLSearchParams({ harness: 'settings', open: 'true', theme: 'dark' });
	await app.page.goto(`/app?${params}`, { waitUntil: 'domcontentloaded' });
	await waitFor(`!!document.querySelector('[data-sidebar="footer"] [data-account-menu-trigger]')`);

	// Seed 2 unread notifications: seq 2 (go-live for luna) and seq 3 (mention in maya).
	await evaluate(`window.settingsNative.setNotifications(${JSON.stringify(SAMPLE_NOTIFICATIONS)})`);
	await waitFor(
		`document.querySelector('[data-notifications-unread-badge]')?.textContent?.trim() === '2'`
	);

	// Open Settings overlay while on Home, then simulate clicking desktop mention notification #3 (#maya).
	await evaluate(`document.querySelector('[data-account-menu-trigger]').click()`);
	await waitFor(`!!document.querySelector('[data-account-menu-settings]')`);
	await evaluate(`document.querySelector('[data-account-menu-settings]').click()`);
	await waitFor(
		`!!document.querySelector('[data-content-overlay][data-overlay-panel="settings"][data-overlay-state="open"]')`
	);

	await evaluate(
		`window.settingsNative.clickDesktopNotification({ provider: 'twitch', channel_login: 'maya' }, 3)`
	);
	await waitFor(`location.pathname === '/app/chat/twitch/maya'`);
	await waitFor(`!document.querySelector('[data-content-overlay]')`);
	// Only seq 3 was marked read; seq 2 (luna go-live) remains unread (badge drops 2 -> 1).
	await waitFor(
		`document.querySelector('[data-notifications-unread-badge]')?.textContent?.trim() === '1'`
	);

	// Open Notifications overlay while already on #maya, verify seq 3 renders read and seq 2 unread.
	await evaluate(`document.querySelector('[data-account-menu-trigger]').click()`);
	await waitFor(`!!document.querySelector('[data-account-menu-notifications]')`);
	await evaluate(`document.querySelector('[data-account-menu-notifications]').click()`);
	await waitFor(
		`!!document.querySelector('[data-content-overlay][data-overlay-panel="notifications"][data-overlay-state="open"]')`
	);
	const rowsAfterFirstClick = await evaluate<Array<{ seq: string; unread: boolean }>>(`
		Array.from(document.querySelectorAll('[data-notification-row]')).map((el) => ({
			seq: el.dataset.notificationSequence,
			unread: el.dataset.notificationUnread === 'true'
		}))
	`);
	assert.deepEqual(rowsAfterFirstClick, [
		{ seq: '3', unread: false },
		{ seq: '2', unread: true },
		{ seq: '1', unread: false }
	]);

	// Clicking a desktop notification for the SAME channel (#maya) dismisses the open overlay cleanly.
	await evaluate(
		`window.settingsNative.clickDesktopNotification({ provider: 'twitch', channel_login: 'maya' })`
	);
	await waitFor(`!document.querySelector('[data-content-overlay]')`);
	assert.equal(await evaluate(`location.pathname`), '/app/chat/twitch/maya');

	// Clicking the go-live desktop notification (#luna) navigates from #maya to #luna.
	await evaluate(
		`window.settingsNative.clickDesktopNotification({ provider: 'twitch', channel_login: 'luna' }, 2)`
	);
	await waitFor(`location.pathname === '/app/chat/twitch/luna'`);
	await waitFor(`!document.querySelector('[data-notifications-unread-badge]')`);
});
