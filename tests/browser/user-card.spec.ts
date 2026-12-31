import assert from 'node:assert/strict';
import { setTimeout as delay } from 'node:timers/promises';
import { test } from '../support/browser/fixtures';

async function sendKey(
	cdp: (method: string, params?: Record<string, unknown>) => Promise<unknown>,
	key: string,
	code: string,
	windowsVirtualKeyCode: number,
	modifiers = 0,
	text?: string
) {
	await cdp('Input.dispatchKeyEvent', {
		type: 'rawKeyDown',
		key,
		code,
		windowsVirtualKeyCode,
		modifiers
	});
	if (text) {
		await cdp('Input.dispatchKeyEvent', {
			type: 'char',
			text,
			key,
			code,
			windowsVirtualKeyCode,
			modifiers
		});
	}
	await cdp('Input.dispatchKeyEvent', {
		type: 'keyUp',
		key,
		code,
		windowsVirtualKeyCode,
		modifiers
	});
}

for (const theme of ['dark', 'light'] as const) {
	for (const chrome of ['compact', 'native'] as const) {
		for (const width of [320, 360, 420] as const) {
			test(`user-card route (${theme}, ${chrome}, ${width}px)`, async ({ app }) => {
				const { cdp, evaluate, waitFor } = app;
				const send = cdp as (method: string, params?: Record<string, unknown>) => Promise<unknown>;
				const resize = (w: number, h: number) => app.viewport(w, h);

				await resize(width, 240);
				await app.page.goto(`/?harness=user-card&chrome=${chrome}`, {
					waitUntil: 'domcontentloaded'
				});
				await waitFor('window.cardNative?.ready && !!document.querySelector("[data-user-card]")');
				await evaluate(
					`document.documentElement.classList.toggle('dark', ${theme === 'dark'}); cardNative.update({ chrome: ${JSON.stringify(chrome)} });`
				);
				await waitFor(`!!document.querySelector('[aria-label="Pin user card"]')`);

				const contentHeight = await evaluate<number>('cardNative.heights[0]');
				const initialHeight = Math.max(120, contentHeight);
				assert(
					initialHeight >= 150 && initialHeight < 240,
					`initial height (${initialHeight}) fits the empty-history compact card`
				);
				await resize(width, initialHeight);

				assert.equal(
					await evaluate(
						`document.querySelector('[aria-label="Window controls"]').getBoundingClientRect().height`
					),
					32
				);
				assert.equal(
					await evaluate(
						`getComputedStyle(document.querySelector('header')).backgroundColor !== getComputedStyle(document.querySelector('[data-user-card]')).backgroundColor`
					),
					true,
					'user-card header uses sidebar surface color rather than page background'
				);
				await waitFor(
					`document.querySelector('[data-user-card-history-empty]')?.textContent?.trim() === 'No messages in #room yet this session.'`
				);
				assert.equal(
					await evaluate(`cardNative.subscribedStores.includes('user_directory')`),
					false,
					'user-card route never subscribes to global user_directory'
				);
				assert.equal(
					await evaluate(
						`document.querySelector('[data-user-card-history-empty]')?.textContent?.trim()`
					),
					'No messages in #room yet this session.'
				);
				assert.equal(
					await evaluate(
						`document.querySelector('[data-user-card-history-count]')?.textContent?.trim()`
					),
					'0'
				);
				assert.equal(
					await evaluate(`(() => {
						const style = getComputedStyle(document.querySelector('[data-user-card-history-body]'));
						return parseFloat(style.paddingTop) >= 8 && parseFloat(style.paddingLeft) >= 8 && parseFloat(style.paddingRight) >= 8 && parseFloat(style.paddingBottom) >= 8;
					})()`),
					true,
					'messages container has inset padding around all sides'
				);
				assert.equal(
					await evaluate(`getComputedStyle(document.querySelector('header')).cursor`),
					'move'
				);
				assert.equal(
					await evaluate(
						`getComputedStyle(document.querySelector('[aria-label="Pin user card"]')).cursor`
					),
					'pointer'
				);
				assert.equal(
					await evaluate(`document.querySelector('[data-user-card-channel]').textContent.trim()`),
					'#room'
				);

				const longChannel = 'a_channel_name_long_enough_to_truncate_in_the_toolbar'.repeat(2);
				await evaluate(`cardNative.update({ channel_login: ${JSON.stringify(longChannel)} })`);
				await waitFor(
					`document.querySelector('[data-user-card-channel]').title === ${JSON.stringify('#' + longChannel)}`
				);

				const toolbarLayout = await evaluate<{
					text: string;
					title: string;
					scrollWidth: number;
					clientWidth: number;
					buttons: { width: number; height: number; right: number }[];
				}>(`(() => {
					const channel = document.querySelector('header [data-user-card-channel]');
					const buttons = [...document.querySelectorAll('header button')];
					return { text: channel.textContent.trim(), title: channel.title,
						scrollWidth: channel.scrollWidth, clientWidth: channel.clientWidth,
						buttons: buttons.map(button => {
							const rect = button.getBoundingClientRect();
							return { width: rect.width, height: rect.height, right: rect.right };
						}) };
				})()`);
				assert.equal(toolbarLayout.text, toolbarLayout.title);
				assert(
					toolbarLayout.scrollWidth > toolbarLayout.clientWidth,
					JSON.stringify(toolbarLayout)
				);
				assert(
					toolbarLayout.buttons.every(
						(button) => button.width >= 28 && button.height >= 28 && button.right <= width
					),
					JSON.stringify(toolbarLayout)
				);

				await evaluate(`cardNative.update({ channel_login: 'room' })`);
				assert.equal(
					await evaluate(`!!document.querySelector('[aria-label="Channel badges"]')`),
					false
				);
				assert.equal(
					await evaluate(`document.body.textContent.includes('Badges not observed')`),
					false
				);
				await evaluate(`cardNative.setBadges('1', 'room', [])`);
				assert.equal(
					await evaluate(`document.body.textContent.includes('No badges observed')`),
					false
				);

				assert.deepEqual(
					await evaluate(
						`Array.from(document.querySelectorAll('header button'), button => button.getAttribute('aria-label'))`
					),
					['Open profile', 'Pin user card', ...(chrome === 'compact' ? ['Close user card'] : [])]
				);
				assert.equal(await evaluate(`!!document.querySelector('[data-user-card-footer]')`), false);

				for (const [label, tooltip, preceding, modifiers] of [
					['Open profile', 'Open profile', 'Pin user card', 8],
					['Pin user card', 'Keep this card open', 'Open profile', 0]
				] as const) {
					const selector = `[aria-label="${label}"]`;
					await evaluate(
						`window.dispatchEvent(new Event('blur')); document.activeElement.blur(); document.querySelector('${selector}').focus()`
					);
					await delay(200);
					assert.equal(
						await evaluate(`!!document.querySelector('[role="tooltip"]')`),
						false,
						`${label}: automatic focus does not open tooltip`
					);
					await evaluate(
						`window.dispatchEvent(new Event('blur')); window.dispatchEvent(new Event('focus')); document.activeElement.dispatchEvent(new FocusEvent('focus'))`
					);
					await delay(200);
					assert.equal(
						await evaluate(`!!document.querySelector('[role="tooltip"]')`),
						false,
						`${label}: restored focus does not open tooltip`
					);
					await evaluate(`document.querySelector('[aria-label="${preceding}"]').focus()`);
					await sendKey(send, 'Tab', 'Tab', 9, modifiers);
					await waitFor(
						`document.querySelector('[role="tooltip"]')?.textContent === ${JSON.stringify(tooltip)}`
					);
					assert.equal(await evaluate(`document.activeElement.getAttribute('aria-label')`), label);
					await evaluate(`window.dispatchEvent(new Event('blur')); document.activeElement.blur()`);
					await waitFor(`!document.querySelector('[role="tooltip"]')`);

					const point = await evaluate<{ x: number; y: number }>(
						`(() => { const rect = document.querySelector('${selector}').getBoundingClientRect(); return { x: rect.x + rect.width / 2, y: rect.y + rect.height / 2 }; })()`
					);
					await send('Input.dispatchMouseEvent', { type: 'mouseMoved', ...point });
					await waitFor(
						`document.querySelector('[role="tooltip"]')?.textContent === ${JSON.stringify(tooltip)}`
					);
					await send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: 5, y: 80 });
					await evaluate(`window.dispatchEvent(new Event('blur'))`);
					await waitFor(`!document.querySelector('[role="tooltip"]')`);
				}

				await evaluate(`document.querySelector('[aria-label="Open profile"]').focus()`);
				await sendKey(send, 'Tab', 'Tab', 9);
				await waitFor(`!!document.querySelector('[role="tooltip"]')`);
				await sendKey(send, 'Enter', 'Enter', 13, 0, '\r');
				await waitFor(
					`document.querySelector('[aria-label="Unpin user card"]')?.getAttribute('aria-pressed') === 'true'`
				);
				await sendKey(send, ' ', 'Space', 32, 0, ' ');
				await waitFor(`!!document.querySelector('[aria-label="Pin user card"]')`);
				await sendKey(send, 'Enter', 'Enter', 13, 0, '\r');
				await waitFor(`!!document.querySelector('[aria-label="Unpin user card"]')`);
				await evaluate(`window.dispatchEvent(new Event('blur')); document.activeElement.blur()`);
				await waitFor(`!document.querySelector('[role="tooltip"]')`);

				const detailsTop = await evaluate<number>(
					`document.querySelector('[data-user-card-details]').getBoundingClientRect().top`
				);
				await resize(width, 400);
				assert.equal(
					await evaluate(
						`document.querySelector('[data-user-card-details]').getBoundingClientRect().top`
					),
					detailsTop,
					'growing the window leaves details below the controls'
				);

				await evaluate(`cardNative.update({ profile_status: 'loading' })`);
				await waitFor(`document.body.textContent.includes('Loading profile')`);
				await resize(width, 120);
				assert.equal(
					await evaluate(
						`(() => { const node = document.querySelector('[data-user-card-scroll]'); node.scrollTop = node.scrollHeight; return node.scrollHeight > node.clientHeight; })()`
					),
					true
				);
				assert.equal(
					await evaluate(`document.querySelector('header').getBoundingClientRect().top`),
					0,
					'window controls remain visible while scrolling'
				);
				assert.equal(
					await evaluate(
						`document.querySelector('[aria-label="Open profile"]').getBoundingClientRect().bottom <= 32`
					),
					true,
					'Twitch button stays visible above the scrolling details'
				);

				await resize(width, initialHeight);
				await evaluate(`cardNative.update({ profile_status: 'ready' })`);
				await waitFor(`!document.querySelector('[role="status"]')`);
				await evaluate(`document.querySelector('[data-user-card-scroll]').scrollTop = 0`);

				await evaluate(`cardNative.update({ profile_status: 'unavailable' });`);
				await waitFor(`document.body.textContent.includes('unavailable')`);
				await evaluate(
					`Array.from(document.querySelectorAll('button')).find(button => button.textContent === 'Retry').click()`
				);
				assert.equal(await evaluate('cardNative.retries'), 1);

				await evaluate(
					`cardNative.update({ profile_status: 'ready' }); cardNative.updateUser('1', { display_name: '마야 — A longer display name that wraps', color: '#123456' }); cardNative.setBadges('1', 'room', ['broadcaster', 'moderator', 'vip', 'subscriber', 'partner'].map(set_id => ({ set_id, id: '1', info: '', badge: { set_id: '', id: '', image_url_1x: '', image_url_2x: '', image_url_4x: '', title: '', description: '' } })));`
				);
				await delay(50);
				assert.equal(
					await evaluate(`document.querySelector('[aria-label="Channel badges"]').children.length`),
					5
				);
				assert.equal(
					await evaluate(
						`getComputedStyle(document.querySelector('[data-user-card-login]')).color`
					),
					'rgb(18, 52, 86)',
					'@login uses Twitch chat color'
				);
				assert.equal(
					await evaluate(`document.querySelector('h1').style.color`),
					'',
					'h1 display name stays uncolored'
				);
				assert.equal(
					await evaluate(`cardNative.titles.at(-1)`),
					'마야 — A longer display name that wraps #room',
					'native title tracks reactive display name'
				);
				assert.deepEqual(
					await evaluate('cardNative.heights'),
					[contentHeight],
					'profile and badge updates do not refit an open window'
				);
				assert.deepEqual(
					await evaluate('cardNative.resizeHeights'),
					[],
					'profile and badge updates do not trigger auto-grow'
				);
				assert.equal(await evaluate('innerHeight'), initialHeight);
				assert.equal(
					await evaluate('document.documentElement.scrollWidth <= innerWidth'),
					true,
					'no horizontal overflow'
				);
				assert.equal(
					await evaluate(`!!document.querySelector('[aria-label="Close user card"]')`),
					chrome === 'compact'
				);

				await evaluate(
					`cardNative.updateUser('1', { display_name: 'Maya', color: null }); document.querySelector('[data-user-card-scroll]').scrollTop = 0`
				);
				await waitFor(`document.querySelector('h1').textContent.trim() === 'Maya'`);
				const profileHeight = await evaluate<number>(
					`Math.max(120, Math.ceil(document.querySelector('header').getBoundingClientRect().height + document.querySelector('[data-user-card-details]').getBoundingClientRect().height))`
				);
				await resize(width, profileHeight);

				await evaluate('cardNative.policy(false)');
				await waitFor(`!document.querySelector('[aria-label="Unpin user card"]')`);
				assert.deepEqual(
					await evaluate(
						`Array.from(document.querySelectorAll('header button'), button => button.getAttribute('aria-label'))`
					),
					['Open profile', ...(chrome === 'compact' ? ['Close user card'] : [])]
				);
				await evaluate(
					`document.querySelector('[aria-label="Open profile"]').click(); document.querySelector('[aria-label="Open profile"]').focus()`
				);
				await sendKey(send, 'Enter', 'Enter', 13, 0, '\r');
				await sendKey(send, ' ', 'Space', 32, 0, ' ');
				assert.deepEqual(await evaluate('cardNative.urls'), [
					'https://www.twitch.tv/maya',
					'https://www.twitch.tv/maya',
					'https://www.twitch.tv/maya'
				]);
				await send('Input.dispatchKeyEvent', {
					type: 'keyDown',
					key: 'Escape',
					code: 'Escape',
					windowsVirtualKeyCode: 27
				});
				await waitFor('cardNative.closes === 1');
				assert.deepEqual(await evaluate('cardNative.errors'), []);
			});
		}
	}
}

test('user-card channel history streams live, auto-grows until capped or manually resized, pauses scroll, opens mentions, and switches channels', async ({
	app
}) => {
	const { evaluate, waitFor } = app;
	await app.viewport(360, 240);
	await app.page.goto('/?harness=user-card&chrome=compact', { waitUntil: 'domcontentloaded' });
	await waitFor('window.cardNative?.ready && !!document.querySelector("[data-user-card]")');

	const emptyHeight = await evaluate<number>('cardNative.heights[0]');
	await app.viewport(360, emptyHeight);

	// Live message arriving on an empty card hides the scrollbar while resizing, then restores it.
	await evaluate('cardNative.setHoldResize(true)');
	await evaluate(`cardNative.pushMessage('first live message')`);
	await waitFor(
		`document.querySelector('[data-user-card-history-count]')?.textContent?.trim() === '1'`
	);
	await waitFor('cardNative.resizeHeights.length === 1');
	assert.equal(
		await evaluate(
			`getComputedStyle(document.querySelector('[aria-label="Channel messages"]')).overflowY`
		),
		'hidden',
		'scrollbar is hidden while auto-grow resize is in flight'
	);
	await evaluate('cardNative.setHoldResize(false)');
	await waitFor(
		`getComputedStyle(document.querySelector('[aria-label="Channel messages"]')).overflowY === 'auto'`
	);
	const grownHeight = await evaluate<number>('cardNative.resizeHeights[0]');
	assert(grownHeight > 0, 'auto-grow reports a valid height');

	// Manual resize stops further auto-grow calls on subsequent messages.
	await evaluate('cardNative.setManualResized(true)');
	await evaluate(`cardNative.pushMessage('second live message')`);
	await waitFor(
		`document.querySelector('[data-user-card-history-count]')?.textContent?.trim() === '2'`
	);
	await waitFor('cardNative.resizeHeights.length === 2');
	await evaluate(`cardNative.pushMessage('third live message')`);
	await waitFor(
		`document.querySelector('[data-user-card-history-count]')?.textContent?.trim() === '3'`
	);
	await delay(50);
	assert.equal(
		await evaluate('cardNative.resizeHeights.length'),
		2,
		'auto-grow stops after resizeUserCard signals manual resize'
	);

	// Populated initial open starts compact, auto-grows to the 420px cap on history snapshot, and renders system notices, translations, mentions, and paused scroll.
	await app.viewport(360, 240);
	await app.page.goto('/?harness=user-card&chrome=compact&seed=populated', {
		waitUntil: 'domcontentloaded'
	});
	await waitFor('window.cardNative?.ready && !!document.querySelector("[data-user-card]")');
	const populatedInitial = await evaluate<number>('cardNative.heights[0]');
	assert(
		populatedInitial >= 150 && populatedInitial < 240,
		`populated card opens at compact shell height first (${populatedInitial}px)`
	);
	await waitFor(
		`document.querySelector('[data-user-card-history-count]')?.textContent?.trim() === '14' && cardNative.resizeHeights.length === 1`
	);
	const populatedMeasured = await evaluate<number>('cardNative.resizeHeights[0]');
	assert(populatedMeasured > 420, `populated history auto-grows past cap (${populatedMeasured}px)`);
	await app.viewport(360, 420);

	assert.equal(
		await evaluate(`document.querySelector('[data-user-card-history-count]')?.textContent?.trim()`),
		'14'
	);
	assert.equal(
		await evaluate(`!!document.querySelector('[data-chat-system-message]')`),
		true,
		'renders referencing system/moderation notices'
	);
	assert.equal(
		await evaluate(`document.querySelectorAll('[data-chat-username="author"]').length`),
		0,
		'omits repeated author names in compact rows'
	);

	// Clicking an @mention inside card history opens that user's card.
	await evaluate(`document.querySelector('[data-chat-username="mention"]').click()`);
	await waitFor('cardNative.openedCards.length === 1');
	assert.equal(await evaluate('cardNative.openedCards[0].login'), 'bob');

	// Scroll up to pause auto-scroll, receive a live message + translation, then jump to bottom.
	await evaluate(`(() => {
		const el = document.querySelector('[aria-label="Channel messages"]');
		el.dispatchEvent(new WheelEvent('wheel', { deltaY: -120, bubbles: true }));
		el.scrollTop = 0;
		el.dispatchEvent(new Event('scroll'));
	})()`);
	await waitFor(`!!document.querySelector('button[aria-label^="Jump to"]')`);
	const liveMsg = await evaluate<{ message_id: string }>(
		`cardNative.pushMessage('hola mundo while paused')`
	);
	await waitFor(
		`document.querySelector('button[aria-label^="Jump to"]')?.textContent?.includes('1 new')`
	);
	await evaluate(`document.querySelector('button[aria-label^="Jump to"]').click()`);
	await waitFor(`!document.querySelector('button[aria-label^="Jump to"]')`);
	await evaluate(
		`cardNative.pushTranslation(${JSON.stringify(liveMsg.message_id)}, 'hello world')`
	);
	await waitFor(
		`document.querySelector('[data-chat-translation]')?.textContent?.includes('hello world')`
	);
	assert.deepEqual(
		await evaluate('cardNative.resizeHeights'),
		[populatedMeasured],
		'already-capped card does not trigger further auto-grow or hide its scrollbar on live updates'
	);

	// Switching the card to another channel resubscribes and resets history cleanly.
	await evaluate(`cardNative.setChannelHistory('other_room', [{
		kind: 'chat', ts: '2026-11-25T13:00:00Z',
		broadcaster_user_id: 'room-2', broadcaster_user_name: 'other_room', broadcaster_user_login: 'other_room',
		chatter_user_id: '1', chatter_user_login: 'maya', chatter_user_name: '마야',
		message_id: 'other-1', text: 'in other room',
		fragments: [{ Text: { index: 0, text: 'in other room' } }],
		message_type: 'text', badges: [], color: '#9146ff', translation: null, index: 500, channel_sequence: 1
	}])`);
	await evaluate(
		`cardNative.setBadges('1', 'room-2', [{ set_id: 'vip', id: '1', info: '', badge: { set_id: 'vip', id: '1', image_url_1x: '', image_url_2x: '', image_url_4x: '', title: 'VIP', description: '' } }]); cardNative.update({ channel_id: 'room-2', channel_login: 'other_room' })`
	);
	await waitFor(
		`document.querySelector('[data-user-card-channel]').textContent.trim() === '#other_room'`
	);
	await waitFor(`cardNative.titles.at(-1) === '마야 #other_room'`);
	assert.equal(
		await evaluate(`document.querySelector('[aria-label="Channel badges"]').children.length`),
		1,
		'swapping channel updates channel-scoped badges reactively'
	);
	await waitFor(
		`document.querySelector('[data-user-card-history-count]')?.textContent?.trim() === '1' && document.body.textContent.includes('in other room')`
	);
	assert.equal(await evaluate('document.documentElement.scrollWidth <= innerWidth'), true);
	assert.deepEqual(await evaluate('cardNative.errors'), []);
});

test('user-card activates from standby, renders immediately while history loads, and never subscribes to user_directory', async ({
	app
}) => {
	const { evaluate, waitFor } = app;
	await app.viewport(360, 240);
	await app.page.goto('/?harness=user-card&chrome=compact&standby=1&holdHistory=1&seed=populated', {
		waitUntil: 'domcontentloaded'
	});
	await delay(100);
	assert.equal(await evaluate('window.cardNative?.ready'), false);
	assert.deepEqual(await evaluate('cardNative.heights'), []);
	assert.equal(await evaluate('!!document.querySelector("[data-user-card]")'), false);
	assert.equal(
		await evaluate(`cardNative.subscribedStores.includes('user_directory')`),
		false,
		'standby window never subscribes to global user_directory'
	);

	// Claiming standby renders cached user identity and shows compact shell while messages still load.
	await evaluate('cardNative.activateStandby()');
	await waitFor('window.cardNative?.ready && !!document.querySelector("[data-user-card]")');
	const compactHeight = await evaluate<number>('cardNative.heights[0]');
	assert(
		compactHeight >= 150 && compactHeight < 240,
		`claimed standby opens at compact height (${compactHeight}px)`
	);
	assert.equal(
		await evaluate(`document.querySelector('[data-user-card-history-empty]')?.textContent?.trim()`),
		'Loading messages…'
	);
	assert.deepEqual(await evaluate('cardNative.resizeHeights'), []);

	// Releasing delayed history populates the timeline and triggers auto-grow.
	await evaluate('cardNative.releaseHistory()');
	await waitFor(
		`document.querySelector('[data-user-card-history-count]')?.textContent?.trim() === '14' && cardNative.resizeHeights.length === 1`
	);
	assert(
		(await evaluate<number>('cardNative.resizeHeights[0]')) > 420,
		'delayed history snapshot triggers auto-grow once loaded'
	);
	assert.equal(
		await evaluate(`cardNative.subscribedStores.includes('user_directory')`),
		false,
		'active user card still never subscribes to global user_directory'
	);
	assert.deepEqual(await evaluate('cardNative.errors'), []);
});

test('user-card SQLite pagination shows loaded/total counts, updates for deleted modes, paginates smoothly on scroll-up, and drops "this session" when persisted', async ({
	app
}) => {
	const { evaluate, waitFor } = app;

	// 1. Empty persisted user card omits "this session" and restores it when persistence is disabled.
	await app.viewport(360, 240);
	await app.page.goto('/?harness=user-card&chrome=compact&seed=persisted-empty', {
		waitUntil: 'domcontentloaded'
	});
	await waitFor('window.cardNative?.ready && !!document.querySelector("[data-user-card]")');
	await waitFor(
		`document.querySelector('[data-user-card-history-empty]')?.textContent?.trim() === 'No messages in #room yet.'`
	);
	assert.equal(
		await evaluate(`document.querySelector('[data-user-card-history-count]')?.textContent?.trim()`),
		'0'
	);
	await evaluate(`cardNative.updateChatSettings({ history_persistence_enabled: false })`);
	await waitFor(
		`document.querySelector('[data-user-card-history-empty]')?.textContent?.trim() === 'No messages in #room yet this session.'`
	);

	// 2. Populated persisted archive (225 entries, 5 deleted, initial 100 loaded).
	await app.viewport(360, 420);
	await app.page.goto('/?harness=user-card&chrome=compact&seed=paginated', {
		waitUntil: 'domcontentloaded'
	});
	await waitFor('window.cardNative?.ready && !!document.querySelector("[data-user-card]")');
	await waitFor(
		`document.querySelector('[data-user-card-history-count]')?.textContent?.trim() === '100 / 225'`
	);
	await waitFor('cardNative.resizeHeights.length === 1');
	const initialResizeCount = await evaluate<number>('cardNative.resizeHeights.length');

	// Switching deleted_message_display to 'remove' excludes deleted messages from both loaded and total immediately.
	await evaluate(`cardNative.updateChatSettings({ deleted_message_display: 'remove' })`);
	await waitFor(
		`document.querySelector('[data-user-card-history-count]')?.textContent?.trim() === '98 / 220'`
	);
	await evaluate(`cardNative.updateChatSettings({ deleted_message_display: 'muted' })`);
	await waitFor(
		`document.querySelector('[data-user-card-history-count]')?.textContent?.trim() === '100 / 225'`
	);

	// Live message increments total; deleting it adjusts visible total when in 'remove' mode.
	const live = await evaluate<{ message_id: string }>(`cardNative.pushMessage('new live entry')`);
	await waitFor(
		`document.querySelector('[data-user-card-history-count]')?.textContent?.trim() === '101 / 226'`
	);
	await evaluate(`cardNative.pushModeration({
		notification_id: 'mod-del-live',
		ts: '2026-11-25T12:10:00Z',
		broadcaster_user_id: 'room',
		broadcaster_user_login: 'room',
		broadcaster_user_name: 'room',
		action: {
			type: 'message_deleted',
			message_id: ${JSON.stringify(live.message_id)},
			target: { user_id: '1', login: 'maya' }
		}
	})`);
	await evaluate(`cardNative.updateChatSettings({ deleted_message_display: 'remove' })`);
	await waitFor(
		`document.querySelector('[data-user-card-history-count]')?.textContent?.trim() === '98 / 220'`
	);
	await evaluate(`cardNative.updateChatSettings({ deleted_message_display: 'muted' })`);
	await waitFor(
		`document.querySelector('[data-user-card-history-count]')?.textContent?.trim() === '101 / 226'`
	);

	// Scroll up into the trigger zone -> loads page 1 (100 older rows) while keeping anchor steady and not re-growing window.
	await evaluate('cardNative.setOlderLoadDelay(80)');
	await evaluate(`(() => {
		const el = document.querySelector('[aria-label="Channel messages"]');
		el.dispatchEvent(new WheelEvent('wheel', { deltaY: -120, bubbles: true }));
		el.scrollTop = 60;
		el.dispatchEvent(new Event('scroll'));
	})()`);
	await waitFor(`!!document.querySelector('[data-chat-history-loading]')`);
	const anchorBefore = await evaluate<{ key: string; top: number } | null>(`(() => {
		const feed = document.querySelector('[aria-label="Channel messages"]');
		const feedTop = feed.getBoundingClientRect().top;
		for (const row of feed.querySelectorAll('[data-chat-message-index]')) {
			const rect = row.getBoundingClientRect();
			if (rect.bottom > feedTop) {
				return { key: row.dataset.chatMessageIndex, top: rect.top - feedTop };
			}
		}
		return null;
	})()`);
	assert(
		anchorBefore && anchorBefore.key,
		'Expected a visible anchor row before user-card prepend'
	);

	await waitFor(
		`document.querySelector('[data-user-card-history-count]')?.textContent?.trim() === '201 / 226'`
	);
	const anchorAfterTop = await evaluate<number | null>(`(() => {
		const feed = document.querySelector('[aria-label="Channel messages"]');
		const row = feed.querySelector('[data-chat-message-index="' + ${JSON.stringify(anchorBefore.key)} + '"]');
		return row ? row.getBoundingClientRect().top - feed.getBoundingClientRect().top : null;
	})()`);
	assert(anchorAfterTop !== null, 'Anchor row remained mounted after prepend');
	assert(
		Math.abs(anchorAfterTop - anchorBefore.top) <= 1,
		`User-card prepend shifted anchor from ${anchorBefore.top} to ${anchorAfterTop}`
	);
	assert.equal(await evaluate('cardNative.olderLoads[0].request.before_cursor.type'), 'entry_id');
	assert.equal(await evaluate('cardNative.olderLoads[0].request.before_cursor.entry_id'), 226);
	assert.equal(
		await evaluate<number>('cardNative.resizeHeights.length'),
		initialResizeCount,
		'scrollback prepend must not trigger auto-grow once card is capped'
	);

	// Fail next older page -> inline Retry -> succeeds with remaining 25 rows (including system notice) -> collapses to exact count "226" + Beginning of history.
	await evaluate('cardNative.setOlderLoadDelay(0)');
	await evaluate('cardNative.setFailNextOlderLoad(true)');
	await evaluate(`(() => {
		const el = document.querySelector('[aria-label="Channel messages"]');
		el.scrollTop = 20;
		el.dispatchEvent(new Event('scroll'));
	})()`);
	await waitFor(`!!document.querySelector('[data-chat-history-error]')`);
	await evaluate(`document.querySelector('[data-chat-history-retry]').click()`);
	await waitFor(`!!document.querySelector('[data-chat-history-start]')`);
	assert.equal(
		await evaluate(`document.querySelector('[data-user-card-history-count]')?.textContent?.trim()`),
		'226'
	);
	assert.equal(
		await evaluate(`!!document.querySelector('[data-chat-system-message]')`),
		true,
		'older paginated page includes referencing system notices'
	);

	// Jump to bottom -> trims back to message_limit (105), count returns to "105 / 226", and scrolling back up uses Message cursor.
	await evaluate(`document.querySelector('button[aria-label^="Jump to"]').click()`);
	await waitFor(
		`document.querySelector('[data-user-card-history-count]')?.textContent?.trim() === '105 / 226'`
	);
	const loadsBeforeRepaginate = await evaluate<number>('cardNative.olderLoads.length');
	await evaluate(`(() => {
		const el = document.querySelector('[aria-label="Channel messages"]');
		el.dispatchEvent(new WheelEvent('wheel', { deltaY: -120, bubbles: true }));
		el.scrollTop = 40;
		el.dispatchEvent(new Event('scroll'));
	})()`);
	await waitFor(`cardNative.olderLoads.length === ${loadsBeforeRepaginate + 1}`);
	assert.equal(
		await evaluate(`cardNative.olderLoads[${loadsBeforeRepaginate}].request.before_cursor.type`),
		'message'
	);
	assert.deepEqual(await evaluate('cardNative.errors'), []);
});
