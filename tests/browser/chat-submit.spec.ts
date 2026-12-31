import assert from 'node:assert/strict';
import { setTimeout as delay } from 'node:timers/promises';
import { type BrowserApp, test } from '../support/browser/fixtures';

const INPUT = 'document.querySelector(\'[aria-label="Chat message"]\')';
const FORM = `${INPUT}.form`;
const NOTICE = '[data-error-notice]';
const COUNTER = '[data-chat-counter]';
const INLINE = '[data-chat-input-error]';

function failure(
	kind: string,
	message = `${kind} guidance`,
	details = 'private diagnostics',
	retry_after_ms: number | null = null
) {
	return { kind, message, details, retry_after_ms };
}

async function openChatSubmit(app: BrowserApp, options: { clock?: boolean } = {}) {
	const { cdp, evaluate: run, waitFor } = app;
	const send = cdp as (method: string, params?: Record<string, unknown>) => Promise<unknown>;
	const wait = (expression: string, timeoutMs = 5000) => waitFor(expression, timeoutMs);

	if (options.clock) await app.page.clock.install();
	await send('Network.enable');
	await send('Network.setBlockedURLs', {
		urls: ['https://*', 'http://api.twitch.tv/*', 'wss://*']
	});
	await app.page.goto('/?harness=chat-submit', { waitUntil: 'domcontentloaded' });
	await wait(`${INPUT} && chatNative.joins.length === 1`);

	const clickText = async (selector: string, text: string) => {
		await run(
			`Array.from(document.querySelectorAll(${JSON.stringify(selector)})).find(node => node.textContent.trim() === ${JSON.stringify(text)}).click()`
		);
		await delay(20);
	};
	const type = async (text: string) => {
		await run(
			`(() => { const input = ${INPUT}; input.focus(); input.value = ${JSON.stringify(text)}; input.dispatchEvent(new Event('input', { bubbles: true })); })()`
		);
	};
	const submit = async (text: string) => {
		const index = await run<number>('chatNative.calls.length');
		await type(text);
		await run(`${FORM}.requestSubmit()`);
		await wait(`chatNative.calls.length === ${index + 1}`);
		assert.equal(
			await run(`new Promise(resolve => requestAnimationFrame(() => resolve(${INPUT}.value)))`),
			'',
			'clears before backend settles'
		);
		return index;
	};
	const settle = async (index: number, error?: Record<string, unknown>) => {
		await run(
			`chatNative.resolve(${index}, ${JSON.stringify(error ? { status: 'error', error } : { status: 'ok', data: null })})`
		);
		await wait(`${FORM}.getAttribute('aria-busy') === 'false'`);
	};
	const pressKey = async (
		key: 'Enter' | 'Tab' | 'Escape' | 'ArrowDown' | 'ArrowUp' | 'ArrowLeft' | 'ArrowRight',
		shift = false
	) => {
		const codes = {
			Enter: 13,
			Tab: 9,
			Escape: 27,
			ArrowLeft: 37,
			ArrowUp: 38,
			ArrowRight: 39,
			ArrowDown: 40
		};
		const params = {
			key,
			code: key,
			windowsVirtualKeyCode: codes[key],
			nativeVirtualKeyCode: codes[key],
			modifiers: shift ? 8 : 0
		};
		await send('Input.dispatchKeyEvent', {
			...params,
			type: 'keyDown',
			...(key === 'Enter' ? { text: '\r', unmodifiedText: '\r' } : {})
		});
		await send('Input.dispatchKeyEvent', { ...params, type: 'keyUp' });
	};

	return { run, wait, send, clickText, type, submit, settle, pressKey };
}

test('chat submit lifecycle, actionable errors, timer replacement, and cross-view isolation', async ({
	app
}) => {
	const { run, wait, clickText, type, submit, settle } = await openChatSubmit(app, { clock: true });

	let index = await submit('first message');
	assert.deepEqual(await run('chatNative.calls[0]'), {
		provider: 'twitch',
		broadcasterId: 'maya-id',
		message: 'first message',
		diagnostics: {
			attempt_id: await run('chatNative.calls[0].diagnostics.attempt_id'),
			channel_login: 'maya',
			last_completion: null,
			key_events: []
		}
	});
	await type('next draft');
	await run(`${FORM}.requestSubmit()`);
	assert.equal(await run('chatNative.calls.length'), 1);
	assert.equal(await run(`${INPUT}.value`), 'next draft');
	await wait(
		`document.querySelector('${INLINE}')?.textContent.includes('previous message is still sending')`
	);
	await settle(index);
	assert.equal(await run(`${INPUT}.value`), 'next draft', 'success preserves subsequent typing');

	for (const kind of [
		'authentication',
		'permission_denied',
		'rate_limited',
		'rejected',
		'connection',
		'timeout'
	]) {
		index = await submit(`${kind} message`);
		await type('new draft');
		const debugBefore = await run<number>('chatNative.debug.length');
		await settle(index, failure(kind));
		await wait(`document.querySelector('${INLINE}')?.textContent.includes('${kind} guidance')`);
		assert.equal(await run(`${INPUT}.value`), 'new draft');
		assert.equal(
			await run('chatNative.debug.length'),
			debugBefore,
			'returned error never logs success'
		);
		assert.equal(await run(`document.querySelectorAll('${NOTICE}').length`), 0);
	}

	await app.page.clock.fastForward(5200);
	await wait(`!document.querySelector('${INLINE}')`, 8000);
	index = await submit('timer replacement');
	await type('blocked draft');
	await run(`${FORM}.requestSubmit()`);
	await wait(
		`document.querySelector('${INLINE}')?.textContent.includes('previous message is still sending')`
	);
	await app.page.clock.fastForward(2000);
	const replacedAt = await run<number>(`(${FORM}.requestSubmit(), performance.now())`);
	await settle(index);
	await app.page.clock.fastForward(3500);
	assert.equal(
		await run(`!!document.querySelector('${INLINE}')`),
		true,
		'replacing submit extended inline bar lifetime'
	);
	await app.page.clock.fastForward(2000);
	await wait(`!document.querySelector('${INLINE}')`, 8000);
	const removedAt = await run<number>('performance.now()');
	assert(
		removedAt - replacedAt >= 4500,
		`inline bar expired ${Math.round(removedAt - replacedAt)}ms after the replacing submit`
	);

	index = await submit('old view pending');
	await run(`chatNative.navigate('other')`);
	await wait(
		`chatNative.joins.at(-1) === 'other' && ${FORM}.getAttribute('aria-busy') === 'false'`
	);
	const other = await submit('new view send');
	const logsBeforeLate = await run<number>('chatNative.logs.length');
	await run(
		`chatNative.resolve(${index}, { status: 'error', error: ${JSON.stringify(failure('authentication'))} })`
	);
	await wait(`chatNative.logs.length > ${logsBeforeLate}`);
	assert.equal(
		await run(`!!document.querySelector('${INLINE}')`),
		false,
		'no late actionable feedback in another view'
	);
	await settle(other);
	assert.equal(await run(`${INPUT}.value`), '', 'failed text is not restored');

	index = await submit('late technical failure');
	await run(`chatNative.navigate('third')`);
	await wait(`chatNative.joins.at(-1) === 'third'`);
	await run(
		`chatNative.resolve(${index}, { status: 'error', error: ${JSON.stringify(failure('unexpected', 'not user guidance', 'late technical details'))} })`
	);
	await wait(`document.querySelector('${NOTICE}')?.textContent.includes('#other')`);
	assert.equal(await run(`!!document.querySelector('${INLINE}')`), false);
	assert.equal(
		await run(`document.querySelector('${NOTICE}').textContent.includes('late technical details')`),
		false
	);
	await clickText(`${NOTICE} button`, 'Dismiss');
	await wait(`!document.querySelector('${NOTICE}')`);
});

test('technical error toasts, hover/focus pause, report wizard retry, and invoke failures', async ({
	app
}) => {
	const { run, wait, send, clickText, type, submit, settle } = await openChatSubmit(app, {
		clock: true
	});

	await run(`chatNative.navigate('third')`);
	await wait(`chatNative.joins.at(-1) === 'third'`);

	let index: number;
	for (let repeat = 0; repeat < 2; repeat++) {
		index = await submit(`technical failure ${repeat}`);
		await settle(
			index,
			failure('unexpected', 'not user guidance', `selected technical details ${repeat}`)
		);
	}
	await wait(`document.querySelectorAll('${NOTICE}').length === 2`);
	const box = await run<{ x: number; y: number }>(
		`(() => { const box = document.querySelector('${NOTICE}').getBoundingClientRect(); return { x: box.x + 8, y: box.y + 8 }; })()`
	);
	await send('Input.dispatchMouseEvent', { type: 'mouseMoved', ...box });
	await wait(`chatNative.pauses.some(event => event[0] === 'pause' && event[1] === 'hover')`);
	await run(`document.querySelector('${NOTICE} button').focus()`);
	await wait(`chatNative.pauses.some(event => event[0] === 'pause' && event[1] === 'focus')`);
	await send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: 1, y: 1 });
	await wait(`chatNative.pauses.some(event => event[0] === 'resume' && event[1] === 'hover')`);
	await clickText(`${NOTICE} button`, 'Report this');
	await wait(`!!document.querySelector('[data-inbound-wizard]')`);
	index = await submit('another failure during report');
	await settle(index, failure('unexpected', 'not user guidance', 'newest technical details'));
	assert.equal(
		await run(`document.querySelectorAll('${NOTICE}').length`),
		0,
		'offers pause during reporting'
	);
	await wait(`!document.querySelector('[data-inbound-action="next"]')?.disabled`);
	for (let step = 0; step < 10; step++) {
		if (await run(`!!document.querySelector('[data-inbound-action="send"]')`)) break;
		await wait(`document.querySelector('[data-inbound-action="next"]')?.disabled === false`);
		await clickText('[data-inbound-wizard] button', 'Next');
	}
	await run('chatNative.failReport = true');
	await clickText('[data-inbound-wizard] button', 'Send');
	await wait(`!!document.querySelector('[data-inbound-action="retry"]')`);
	await run('chatNative.failReport = false');
	await clickText('[data-inbound-wizard] button', 'Try again');
	await wait(`!!document.querySelector('[data-inbound-action="send"]')`);
	await clickText('[data-inbound-wizard] button', 'Send');
	await wait(`!!document.querySelector('[data-inbound-action="close"]')`);
	const report = await run<{ error: { message: string } }>('chatNative.reports.at(-1)');
	assert.match(report.error.message, /selected technical details/);
	assert.doesNotMatch(report.error.message, /newest technical details|wrong latest native error/);
	const closedAt = await run<number>(
		`(Array.from(document.querySelectorAll('[data-inbound-wizard] button')).find(node => node.textContent.trim() === 'Done').click(), performance.now())`
	);
	await wait(`!!document.querySelector('${NOTICE}')`);
	await type('focus outside notification');
	await wait(`chatNative.pauses.some(event => event[0] === 'resume' && event[1] === 'focus')`);
	await app.page.clock.fastForward(7500);
	assert.equal(
		await run(`!!document.querySelector('${NOTICE}')`),
		true,
		'toast remains visible before 10s TTL'
	);
	await app.page.clock.fastForward(3000);
	await wait(`!document.querySelector('${NOTICE}')`, 15000);
	const expiredAt = await run<number>('performance.now()');
	assert(
		expiredAt - closedAt >= 8000,
		`offers expired ${Math.round(expiredAt - closedAt)}ms after the report closed`
	);

	index = await submit('thrown invocation');
	await type('draft survives exception');
	await run(`chatNative.reject(${index}, 'invocation exploded')`);
	await wait(
		`${FORM}.getAttribute('aria-busy') === 'false' && !!document.querySelector('${NOTICE}')`
	);
	assert.equal(await run(`${INPUT}.value`), 'draft survives exception');
	assert.equal(await run(`!!document.querySelector('${INLINE}')`), false);
	assert.equal(
		await run(
			`Array.from(document.querySelectorAll('button')).some(button => button.textContent.trim() === 'Report this')`
		),
		true
	);
	assert.equal(await run('chatNative.logs.every(log => log.handled)'), true);
	assert.equal(
		await run('chatNative.logs.some(log => log.message.includes("report submission failure"))'),
		true
	);
	assert.equal(
		await run('chatNative.logs.some(log => log.message.includes("invocation exploded"))'),
		true
	);
	const invokeFailure = await run<{ record: { attempt_id: string } }>(
		"chatNative.diagnostics.find(entry => entry.event === 'chat.send.frontend_failure' && entry.record.stage === 'invoke')"
	);
	assert(invokeFailure);
	assert(
		await run(
			`chatNative.logs.some(entry => entry.message.includes(${JSON.stringify(invokeFailure.record.attempt_id)}))`
		)
	);
	assert.equal(await run(`document.querySelectorAll('${NOTICE}').length`), 1, 'one card');
	assert.deepEqual(app.errors, [], 'no uncaught browser errors');

	await clickText(`${NOTICE} button`, 'Dismiss');
	await wait(`!document.querySelector('${NOTICE}')`);
	index = await submit('string rejection');
	await run(
		`chatNative.resolve(${index}, { status: 'error', error: 'invalid args broadcasterId for command send_chat_message: missing required key broadcasterId' })`
	);
	await wait(
		`${FORM}.getAttribute('aria-busy') === 'false' && !!document.querySelector('${NOTICE}')`
	);
	assert.equal(await run(`!!document.querySelector('${INLINE}')`), false, 'no inline guidance');
	assert.equal(
		await run(`document.querySelector('${NOTICE}').textContent.includes('#third')`),
		true,
		'card names the channel'
	);
	assert.equal(
		await run(
			'chatNative.logs.some(log => log.message.includes("missing required key broadcasterId"))'
		),
		true
	);
	await clickText(`${NOTICE} button`, 'Dismiss');
	await wait(`!document.querySelector('${NOTICE}')`);
});

test('character counter, 500-char refusal, emote completion, and composer diagnostics', async ({
	app
}) => {
	const { run, wait, type, submit, settle, pressKey } = await openChatSubmit(app);

	assert.equal(await run(`${INPUT}.maxLength`), 500);
	await type('a'.repeat(399));
	assert.equal(await run(`!!document.querySelector('${COUNTER}')`), false, 'counter hidden');
	await type('a'.repeat(400));
	await wait(`document.querySelector('${COUNTER}')?.textContent === '400/500'`);
	assert.equal(
		await run(`document.querySelector('${COUNTER}').classList.contains('text-destructive')`),
		false
	);
	await type('a'.repeat(500));
	await wait(`document.querySelector('${COUNTER}')?.classList.contains('text-destructive')`);
	await type('a'.repeat(496) + ' :ka');
	await wait(`!!document.querySelector('[data-emote-picker] img[alt="Kappa"]')`);
	const keydown = `${INPUT}.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }))`;
	const callsBeforeEmote = await run<number>('chatNative.calls.length');
	await run(keydown);
	await wait(
		`document.querySelector('${INLINE}')?.textContent.includes('cannot exceed 500 characters')`
	);
	assert.equal(await run(`${INPUT}.value`), 'a'.repeat(496) + ' :ka', 'refused insertion');
	await wait(`!document.querySelector('[data-emote-picker] img[alt="Kappa"]')`);
	await type('a'.repeat(10) + ' :kap');
	await wait(`!!document.querySelector('[data-emote-picker] img[alt="Kappa"]')`);
	assert.equal(
		await run(`document.querySelectorAll('[data-emote-picker] button button').length`),
		0,
		'emote picker items must not nest buttons'
	);
	assert.equal(
		await run(`document.querySelectorAll('[data-emote-picker] [data-tooltip-trigger]').length`),
		0,
		'emote picker items must use shared tooltip host'
	);
	await app.page.locator('[data-emote-picker] button[data-chat-tooltip-trigger]').first().hover();
	await wait(
		`document.querySelector('[data-tooltip-content]')?.textContent?.includes('Kappa') && !document.querySelector('[data-tooltip-content]')?.textContent?.includes('Tier:')`
	);
	await run(keydown);
	await wait(`!document.querySelector('[data-tooltip-content]')`);
	await wait(`${INPUT}.value === ${JSON.stringify('a'.repeat(10) + ' Kappa ')}`);
	assert.equal(await run('chatNative.calls.length'), callsBeforeEmote, 'Enter picked, not sent');
	await type('');

	const assertSentPayload = async (callIndex: number, message: string) => {
		const call = await run<{
			broadcasterId: string;
			message: string;
			diagnostics: {
				channel_login: string;
				attempt_id: string;
				last_completion: Record<string, unknown> | null;
				key_events: { key: string; shift?: boolean; picker_visible: boolean }[];
			};
		}>(`chatNative.calls[${callIndex}]`);
		assert.equal(call.broadcasterId, 'maya-id');
		assert.equal(call.message, message);
		assert.equal(call.diagnostics.channel_login, 'maya');
		assert.match(call.diagnostics.attempt_id, /^[0-9a-f-]{36}$/);
		return call;
	};

	const fixtures = ['Twitch', 'BTTV', 'FFZ', '7TV'].map((provider, i) => ({
		provider,
		name: ['Kappa', 'Kapow', 'KapCat', 'KaDance'][i]
	}));
	await run(
		`chatNative.fixtures = ${JSON.stringify(fixtures)}.map((emote, i) => ({ ...chatNative.emote, ...emote, id: String(i) }))`
	);
	let index: number;
	for (let target = 0; target < fixtures.length; target++) {
		const name = fixtures[target].name;
		index = await submit(name);
		await assertSentPayload(index, name);
		await settle(index);
		index = await submit(name + ' ');
		const manual = await assertSentPayload(index, name);
		await settle(index);
		await type(':ka');
		await wait(`!!document.querySelector('[data-emote-picker] img[alt="Kappa"]')`);
		const before = await run<number>('chatNative.calls.length');
		for (let step = 0; step < (target || fixtures.length); step++) await pressKey('Tab');
		await pressKey('Enter');
		assert.equal(await run('chatNative.calls.length'), before, 'first Enter only inserts');
		await pressKey('Enter');
		await wait(`chatNative.calls.length === ${before + 1}`);
		const completed = await assertSentPayload(before, name);
		assert.equal(completed.message, manual.message);
		assert.deepEqual(completed.diagnostics.last_completion, {
			mode: 'colon',
			method: 'keyboard',
			emote_id: String(target),
			emote_name: name,
			provider: fixtures[target].provider,
			scope: 'Global',
			edited_since_selection: false
		});
		assert.deepEqual(
			completed.diagnostics.key_events.slice(-2).map((event) => [event.key, event.picker_visible]),
			[
				['Enter', true],
				['Enter', false]
			]
		);
		await settle(before);
		assert.equal(await run('chatNative.calls.length'), before + 1, 'one send');
	}

	await type('');
	await run(`${FORM}.querySelector('button[type="button"]').click()`);
	await wait(`!!document.querySelector('input[placeholder="Search emotes..."]')`);
	await run(
		`document.querySelector('[data-emote-picker] img[alt="Kappa"]').closest('button').click()`
	);
	await wait(`${INPUT}.value === 'Kappa '`);
	await run(`${INPUT}.focus()`);
	await pressKey('Enter');
	index = await run<number>('chatNative.calls.length - 1');
	assert.equal(
		(await assertSentPayload(index, 'Kappa')).diagnostics.last_completion?.mode,
		'picker'
	);
	await settle(index);

	await type(':ka');
	await wait(`!!document.querySelector('[data-emote-picker] img[alt="Kappa"]')`);
	await pressKey('Tab', true);
	await pressKey('Enter');
	await pressKey('Enter');
	index = await run<number>('chatNative.calls.length - 1');
	const backwards = await assertSentPayload(index, 'KaDance');
	assert(backwards.diagnostics.key_events.some((event) => event.key === 'Tab' && event.shift));
	await settle(index);

	await type(':ka');
	await wait(`!!document.querySelector('[data-emote-picker] img[alt="Kappa"]')`);
	await run(
		`document.querySelector('[data-emote-picker] img[alt="Kappa"]').closest('button').click()`
	);
	await wait(`${INPUT}.value === 'Kappa '`);
	await run(`${INPUT}.focus()`);
	await pressKey('Enter');
	index = await run<number>('chatNative.calls.length - 1');
	assert.equal(
		(await assertSentPayload(index, 'Kappa')).diagnostics.last_completion?.method,
		'mouse'
	);
	await settle(index);

	// Leading whitespace is preserved when trimming trailing whitespace on send.
	index = await submit('  leading ok   ');
	await assertSentPayload(index, '  leading ok');
	await settle(index);

	// Sent-message history recalls the trimmed message after emote completion.
	await pressKey('ArrowUp');
	await wait(`${INPUT}.value === '  leading ok'`);
	await pressKey('ArrowUp');
	await wait(`${INPUT}.value === 'Kappa'`);
	await pressKey('ArrowDown');
	await pressKey('ArrowDown');
	await wait(`${INPUT}.value === ''`);

	// Opting out via chat.trim_trailing_whitespace=false sends trailing whitespace verbatim.
	await run('chatNative.updateSettings({ chat: { trim_trailing_whitespace: false } })');
	await wait('chatNative.settings().chat.trim_trailing_whitespace === false');
	index = await submit('Kappa ');
	await assertSentPayload(index, 'Kappa ');
	await settle(index);
	await type(':ka');
	await wait(`!!document.querySelector('[data-emote-picker] img[alt="Kappa"]')`);
	const untrimmedBefore = await run<number>('chatNative.calls.length');
	await pressKey('Enter');
	await pressKey('Enter');
	await wait(`chatNative.calls.length === ${untrimmedBefore + 1}`);
	const untrimmedCompleted = await assertSentPayload(untrimmedBefore, 'Kappa ');
	assert.equal(untrimmedCompleted.diagnostics.last_completion?.edited_since_selection, false);
	await settle(untrimmedBefore);
	await run('chatNative.updateSettings({ chat: { trim_trailing_whitespace: true } })');
	await wait('chatNative.settings().chat.trim_trailing_whitespace === true');

	await type(':ka');
	await wait(`!!document.querySelector('[data-emote-picker] img[alt="Kappa"]')`);
	await pressKey('Enter');
	await type('Kappa \u200b🥳');
	await pressKey('Enter');
	index = await run<number>('chatNative.calls.length - 1');
	const failedCall = await assertSentPayload(index, 'Kappa \u200b🥳');
	assert.equal(failedCall.diagnostics.last_completion?.edited_since_selection, true);
	await type('next draft while pending');
	await settle(
		index,
		failure('rejected', 'Your message could not be sent, please try again later.', 'MsgRejected')
	);
	const failedRecord = await run<{
		level: string;
		record: {
			message: string;
			composer: { last_completion: { emote_name: string } };
			unusual_codepoints: { codepoint: string }[];
		};
	}>(
		`chatNative.diagnostics.find(entry => entry.event === 'chat.send.frontend_failure' && entry.record.attempt_id === ${JSON.stringify(failedCall.diagnostics.attempt_id)})`
	);
	assert.equal(failedRecord.level, 'warn');
	assert.equal(failedRecord.record.message, failedCall.message);
	assert.equal(failedRecord.record.composer.last_completion.emote_name, 'Kappa');
	assert(failedRecord.record.unusual_codepoints.some((point) => point.codepoint === 'U+200B'));
	assert.equal(await run(`${INPUT}.value`), 'next draft while pending');
	assert.equal(await run(`document.querySelectorAll('${NOTICE}').length`), 0);
	assert(
		await run(
			`chatNative.logs.some(entry => entry.message.includes(${JSON.stringify(failedCall.diagnostics.attempt_id)}))`
		)
	);
	index = await submit('next independent draft');
	assert.equal(
		(await run<{ diagnostics: { last_completion: unknown } }>(`chatNative.calls[${index}]`))
			.diagnostics.last_completion,
		null
	);
	await settle(index);

	await type(':ka');
	await wait(`!!document.querySelector('[data-emote-picker] img[alt="Kappa"]')`);
	await pressKey('Enter');
	await type('');
	index = await submit('cleared draft has no completion');
	assert.equal(
		(await run<{ diagnostics: { last_completion: unknown } }>(`chatNative.calls[${index}]`))
			.diagnostics.last_completion,
		null
	);
	await settle(index);

	await type('a'.repeat(496) + ' :ka');
	await wait(`!!document.querySelector('[data-emote-picker] img[alt="Kappa"]')`);
	await pressKey('Enter');
	await pressKey('Enter');
	index = await run<number>('chatNative.calls.length - 1');
	const refused = await assertSentPayload(index, 'a'.repeat(496) + ' :ka');
	assert.equal(refused.diagnostics.last_completion, null, 'refused insertion is not a completion');
	await settle(index);

	const sentIds = await run<string[]>('chatNative.calls.map(call => call.diagnostics.attempt_id)');
	assert.equal(new Set(sentIds).size, sentIds.length);
	const successRecords = await run<{ record: Record<string, unknown> }[]>(
		"chatNative.diagnostics.filter(entry => entry.level === 'info')"
	);
	assert(
		successRecords.every((entry) => !('message' in entry.record) && !('composer' in entry.record))
	);
	await run('delete chatNative.fixtures');
});

test('floating notice animations, responsive contrast/truncation, hover pause, dismiss, and picker placement', async ({
	app
}) => {
	const { run, wait, send, type } = await openChatSubmit(app, { clock: true });

	await run("chatNative.navigate('notice-preview')");
	await wait("chatNative.joins.at(-1) === 'notice-preview'");
	await send('Emulation.setEmulatedMedia', {
		features: [{ name: 'prefers-reduced-motion', value: 'no-preference' }]
	});
	await run("chatNative.roomError('Message cannot be empty')");
	await wait(
		`document.querySelector('[data-chat-dock-item="notice"]')?.getAnimations().some(animation => animation.effect.getTiming().duration === 180)`
	);
	await app.page.clock.fastForward(5200);
	await wait(`!document.querySelector('${INLINE}')`, 8000);
	await send('Emulation.setEmulatedMedia', {
		features: [{ name: 'prefers-reduced-motion', value: 'reduce' }]
	});
	await run("chatNative.roomError('Message cannot be empty')");
	await wait(`!!document.querySelector('${INLINE}')`);
	assert.equal(
		await run(
			`[...document.querySelectorAll('[data-chat-bottom-dock], [data-chat-bottom-dock] *')].flatMap(el => el.getAnimations()).filter(animation => animation.effect.getTiming().duration > 0).length`
		),
		0
	);

	// Hovering pauses auto-dismiss; leaving resumes; clicking dismiss clears immediately without stealing composer focus.
	await type('keep focus');
	await app.page.locator(INLINE).hover();
	await app.page.clock.fastForward(6000);
	assert.equal(await app.page.locator(INLINE).count(), 1, 'hover pauses notice auto-dismiss');
	await app.page.locator('[data-chat-notice-dismiss]').click();
	await wait(`!document.querySelector('${INLINE}')`, 4000);
	assert.equal(
		await run(`document.activeElement === ${INPUT}`),
		true,
		'dismissing a notice preserves composer focus'
	);

	const inspectNotice = `(() => {
		const notice = document.querySelector('[data-chat-input-error]');
		const message = notice.querySelector('[data-chat-notice-message]');
		const icon = notice.querySelector('svg');
		const input = document.querySelector('[aria-label="Chat message"]');
		const rect = notice.getBoundingClientRect();
		const textRect = message.getBoundingClientRect();
		const inputRect = input.getBoundingClientRect();
		const style = getComputedStyle(notice);
		const context = document.createElement('canvas').getContext('2d');
		const luminance = (color) => {
			context.clearRect(0, 0, 1, 1);
			context.fillStyle = color;
			context.fillRect(0, 0, 1, 1);
			const rgb = [...context.getImageData(0, 0, 1, 1).data].slice(0, 3).map((channel) => {
				const value = channel / 255;
				return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
			});
			return rgb[0] * 0.2126 + rgb[1] * 0.7152 + rgb[2] * 0.0722;
		};
		const foreground = luminance(style.color);
		const background = luminance(style.backgroundColor);
		return {
			text: message.textContent,
			role: notice.getAttribute('role'),
			iconHidden: icon.getAttribute('aria-hidden'),
			focused: document.activeElement === input,
			truncated: notice.getAttribute('data-chat-notice-truncated') === 'true',
			contrast: (Math.max(foreground, background) + 0.05) / (Math.min(foreground, background) + 0.05),
			singleLine: textRect.height <= parseFloat(style.lineHeight) * 1.4,
			pillRadius: parseFloat(style.borderTopLeftRadius) >= rect.height / 2 - 1,
			fits:
				textRect.right <= rect.right + 1 &&
				textRect.left >= rect.left - 1 &&
				rect.right <= innerWidth + 1 &&
				rect.left >= -1 &&
				inputRect.bottom <= innerHeight + 1 &&
				inputRect.top >= rect.bottom - 1 &&
				document.documentElement.scrollWidth <= innerWidth
		};
	})()`;
	const messages = [
		'Message cannot be empty',
		'Your previous message is still sending.\nPlease wait before submitting another.',
		'Connection failed: ' + 'x'.repeat(100)
	];
	for (const theme of ['light', 'dark']) {
		for (const width of [900, 320]) {
			for (const fontSize of [16, 32]) {
				await app.viewport(width, 600);
				await run(
					`document.documentElement.classList.toggle('dark', ${theme === 'dark'}); document.documentElement.style.fontSize = '${fontSize}px'`
				);
				for (const [messageIndex, message] of messages.entries()) {
					await type('draft stays focused');
					await run(`chatNative.roomError(${JSON.stringify(message)})`);
					await wait(
						`document.querySelector('${INLINE}')?.textContent.includes(${JSON.stringify(message)})`
					);
					const state = await run<{
						text: string;
						role: string;
						iconHidden: string;
						focused: boolean;
						truncated: boolean;
						contrast: number;
						singleLine: boolean;
						pillRadius: boolean;
						fits: boolean;
					}>(inspectNotice);
					const label = `${theme} ${width}px font ${fontSize}px message ${messageIndex}`;
					assert.equal(state.text, message, label);
					assert.equal(state.role, 'alert', label);
					assert.equal(state.iconHidden, 'true', label);
					assert(
						state.focused && state.fits && state.singleLine && state.pillRadius,
						`${label}: ${JSON.stringify(state)}`
					);
					assert(state.contrast >= 4.5, `${label}: contrast ${state.contrast}`);
					if (messageIndex === 1 || messageIndex === 2) {
						assert.equal(
							state.truncated,
							true,
							`${label}: long or multiline message should mark truncated`
						);
					}
				}
			}
		}
	}

	// Hovering a truncated notice shows its full message in a tooltip.
	await app.viewport(1200, 800);
	await run(
		"document.documentElement.style.fontSize = ''; document.documentElement.classList.remove('dark')"
	);
	const longMessage = 'Connection failed: ' + 'x'.repeat(100);
	await run(`chatNative.roomError(${JSON.stringify(longMessage)})`);
	await wait(
		`document.querySelector('${INLINE}')?.getAttribute('data-chat-notice-truncated') === 'true'`
	);
	await app.page.locator(INLINE).hover();
	await app.page.clock.fastForward(250);
	await wait(
		`document.querySelector('[data-chat-notice-tooltip]')?.textContent?.trim() === ${JSON.stringify(longMessage)}`
	);
	await app.page.mouse.move(0, 0);

	await send('Emulation.setEmulatedMedia', { features: [] });
	const keydown = `${INPUT}.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }))`;
	await type(':ka');
	await wait('!!document.querySelector(\'[data-emote-picker] img[alt="Kappa"]\')');
	assert(
		await run(
			`document.querySelector('[data-emote-picker] img[alt="Kappa"]').getBoundingClientRect().bottom <= ${INPUT}.getBoundingClientRect().top`
		),
		'picker remains above the input while an error is visible'
	);
	await run(keydown);
	await wait(`${INPUT}.value === 'Kappa '`);
});

test('a Twitch refusal keeps the composer feedback and logs as handled without a toast', async ({
	app
}) => {
	const { run, wait, submit, settle } = await openChatSubmit(app);
	const message = 'Your message is being checked by mods and has not been sent.';
	const index = await submit('moderated message');
	await settle(index, failure('rejected', message, 'ChatMessageDropReason { code: MsgRejected }'));
	await wait(
		`document.querySelector('${INLINE}')?.textContent.trim() === ${JSON.stringify(message)}`
	);
	await wait('chatNative.logs.some(log => log.handled && log.message.includes("MsgRejected"))');
	assert.equal(await run('chatNative.captures.length'), 0);
	assert.equal(await app.page.locator(NOTICE).count(), 0);

	const technical = await submit('unexpected failure');
	await settle(technical, failure('unexpected'));
	await wait(`document.querySelectorAll('${NOTICE}').length === 1`);
	assert.equal(await app.page.getByRole('button', { name: 'Report this' }).count(), 1);
	assert.equal(await run('chatNative.captures.length'), 0);
});

test('app-wide native errors stay in the main webview when user cards reopen', async ({ app }) => {
	await app.page.addInitScript(() => {
		const label = new URLSearchParams(location.search).get('label');
		if (label) {
			Object.defineProperty(window, '__TAURI_INTERNALS__', {
				value: {
					metadata: { currentWindow: { label } },
					invoke: async (command: string) => {
						if (command === 'plugin:window|set_theme') return;
						throw new Error('Unexpected window invoke: ' + command);
					}
				}
			});
		}
	});
	const fixture = '/?harness=chat-submit&replay-native&label=';
	await app.page.goto(fixture + 'main', { waitUntil: 'domcontentloaded' });
	await app.waitFor(
		`document.querySelector('${NOTICE}')?.textContent.includes('previous native failure')`
	);
	await app.page.getByRole('button', { name: 'Dismiss' }).click();
	await app.evaluate(
		'chatNative.updateSettings({ diagnostics: { capture_window_errors: false } })'
	);
	await app.waitFor('chatNative.snapshotRequests === 2');
	assert.equal(await app.page.locator(NOTICE).count(), 0);

	for (const label of ['user-card-1', 'user-card-2']) {
		await app.page.goto(fixture + label, { waitUntil: 'domcontentloaded' });
		await app.waitFor('chatNative.joins.length === 1');
		await app.evaluate(
			"chatNative.logError('new native failure'); chatNative.errors.capture(new Error('local card failure'), { source: 'user-card.load' })"
		);
		await app.waitFor(
			`document.querySelector('${NOTICE}')?.textContent.includes('local card failure')`
		);
		assert.equal(await app.evaluate('chatNative.snapshotRequests'), 0);
		assert.equal(await app.page.locator(NOTICE).count(), 1);
	}
});

test('soft chat cooldowns show amber status countdowns, restore empty drafts, and stay non-error', async ({
	app
}) => {
	const { run, wait, type, submit, settle } = await openChatSubmit(app, { clock: true });

	// Duplicate with known remaining time: live countdown, restores empty draft, no appErrors log, auto-dismisses at 5s.
	const logsBefore = await run<number>('chatNative.logs.length');
	let index = await submit('same message');
	await settle(
		index,
		failure('duplicate', 'Wait 19s before sending the same message again.', 'MsgDuplicate', 18_400)
	);
	await wait(
		`document.querySelector('${INLINE}')?.textContent.includes('Wait 19s before sending the same message again.')`
	);
	assert.equal(await run(`document.querySelector('${INLINE}').getAttribute('role')`), 'status');
	assert.equal(
		await run(`document.querySelector('${INLINE}').getAttribute('data-chat-input-tone')`),
		'cooldown'
	);
	assert.equal(
		await run(`${INPUT}.value`),
		'same message',
		'restores rejected draft into empty input'
	);
	assert.equal(
		await run('chatNative.logs.length'),
		logsBefore,
		'soft cooldown does not log appErrors'
	);
	assert.equal(await run('chatNative.captures.length'), 0);
	assert.equal(await run(`document.querySelectorAll('${NOTICE}').length`), 0);

	// Ticks down live each second.
	await app.page.clock.fastForward(1000);
	await wait(
		`document.querySelector('${INLINE}')?.textContent.includes('Wait 18s before sending the same message again.')`
	);
	await app.page.clock.fastForward(1000);
	await wait(
		`document.querySelector('${INLINE}')?.textContent.includes('Wait 17s before sending the same message again.')`
	);

	// Still auto-dismisses after the usual 5s timeout.
	await app.page.clock.fastForward(3200);
	await wait(`!document.querySelector('${INLINE}')`, 8000);

	// Duplicate with short remaining time (<5s) dismisses once countdown reaches 0s.
	index = await submit('almost ready');
	await settle(
		index,
		failure('duplicate', 'Wait 2s before sending the same message again.', 'MsgDuplicate', 1900)
	);
	await wait(
		`document.querySelector('${INLINE}')?.textContent.includes('Wait 2s before sending the same message again.')`
	);
	await app.page.clock.fastForward(1000);
	await wait(
		`document.querySelector('${INLINE}')?.textContent.includes('Wait 1s before sending the same message again.')`
	);
	await app.page.clock.fastForward(1100);
	await wait(`!document.querySelector('${INLINE}')`, 8000);

	// Non-empty draft typed while in flight is NOT overwritten on soft cooldown.
	index = await submit('first draft');
	await type('keep typing');
	await settle(
		index,
		failure(
			'duplicate',
			'Your message is identical to the one you sent within the last 30 seconds.',
			'MsgDuplicate',
			null
		)
	);
	await wait(
		`document.querySelector('${INLINE}')?.textContent.includes('identical to the one you sent within the last 30 seconds')`
	);
	assert.equal(await run(`${INPUT}.value`), 'keep typing', 'preserves non-empty draft');
	assert.equal(await run(`document.querySelector('${INLINE}').getAttribute('role')`), 'status');

	// Slow mode ticks down live and restores empty draft; successful send clears active cooldown notice.
	await type('');
	index = await submit('slow mode msg');
	await settle(
		index,
		failure(
			'slow_mode',
			'This room is in slow mode and you are sending messages too quickly. You will be able to talk again in 12 seconds.',
			'MsgSlowmode',
			12_000
		)
	);
	await wait(
		`document.querySelector('${INLINE}')?.textContent.includes('Slow mode is active — wait 12s before sending again.')`
	);
	assert.equal(await run(`${INPUT}.value`), 'slow mode msg');
	await app.page.clock.fastForward(1000);
	await wait(
		`document.querySelector('${INLINE}')?.textContent.includes('Slow mode is active — wait 11s before sending again.')`
	);
	index = await submit('different message');
	await settle(index);
	await wait(`!document.querySelector('${INLINE}')`, 8000);

	// Contrast & layout check for cooldown tone in light and dark themes.
	const inspectCooldownContrast = `(() => {
		const notice = document.querySelector('[data-chat-input-error]');
		const style = getComputedStyle(notice);
		const context = document.createElement('canvas').getContext('2d');
		const luminance = (color) => {
			context.clearRect(0, 0, 1, 1);
			context.fillStyle = color;
			context.fillRect(0, 0, 1, 1);
			const rgb = [...context.getImageData(0, 0, 1, 1).data].slice(0, 3).map((channel) => {
				const value = channel / 255;
				return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
			});
			return rgb[0] * 0.2126 + rgb[1] * 0.7152 + rgb[2] * 0.0722;
		};
		const foreground = luminance(style.color);
		const background = luminance(style.backgroundColor);
		return {
			role: notice.getAttribute('role'),
			tone: notice.getAttribute('data-chat-input-tone'),
			contrast: (Math.max(foreground, background) + 0.05) / (Math.min(foreground, background) + 0.05)
		};
	})()`;
	index = await submit('contrast check');
	await settle(
		index,
		failure('duplicate', 'Wait 15s before sending the same message again.', 'MsgDuplicate', 15_000)
	);
	await wait(`!!document.querySelector('${INLINE}')`);
	for (const theme of ['light', 'dark']) {
		await run(`document.documentElement.classList.toggle('dark', ${theme === 'dark'})`);
		const state = await run<{ role: string; tone: string; contrast: number }>(
			inspectCooldownContrast
		);
		assert.equal(state.role, 'status', theme);
		assert.equal(state.tone, 'cooldown', theme);
		assert(state.contrast >= 4.5, `${theme} cooldown contrast ${state.contrast}`);
	}
	await run("document.documentElement.classList.remove('dark')");
	assert.equal(await run('chatNative.logs.length'), logsBefore);
	assert.equal(await run('chatNative.captures.length'), 0);
});

test('native log errors and window error capture toggle', async ({ app }) => {
	const { run, wait, clickText } = await openChatSubmit(app);

	await run(`chatNative.logError('native failure 42')`);
	await wait(
		`document.querySelector('${NOTICE}')?.textContent.includes('Error detected') && document.querySelector('${NOTICE}').textContent.includes('native failure 42')`
	);
	await clickText(`${NOTICE} button`, 'Dismiss');
	await wait(`!document.querySelector('${NOTICE}')`);
	await run(`setTimeout(() => { throw new Error('window boom'); }, 0)`);
	await wait(`document.querySelector('${NOTICE}')?.textContent.includes('window boom')`);
	assert.equal(
		await run('chatNative.logs.some(log => log.message.includes("window boom") && log.handled)'),
		true,
		'window error logged as handled'
	);
	await clickText(`${NOTICE} button`, 'Dismiss');
	await wait(`!document.querySelector('${NOTICE}')`);
	await run('chatNative.updateSettings({ diagnostics: { capture_window_errors: false } })');
	await wait('chatNative.settings().diagnostics.capture_window_errors === false');
	await run(`setTimeout(() => { throw new Error('window silent'); }, 0)`);
	await run(`chatNative.logError('native after toggle')`);
	await wait(`document.querySelector('${NOTICE}')?.textContent.includes('native after toggle')`);
	assert.equal(await run(`document.body.textContent.includes('window silent')`), false);
	assert.equal(await run(`document.querySelectorAll('${NOTICE}').length`), 1);
	// Clear expected thrown window errors before fixture teardown checks app.errors
	const unexpected = app.errors.filter((text) => !/window (boom|silent)/.test(text));
	app.errors.length = 0;
	app.errors.push(...unexpected);
});

test('@ mention autocomplete: keyboard/mouse selection, mid-sentence insertion, caret rules, settings toggle, and emote coexistence', async ({
	app
}) => {
	const { run, wait, type, pressKey } = await openChatSubmit(app);
	const typeAt = async (text: string, caret: number) => {
		await run(
			`(() => { const input = ${INPUT}; input.focus(); input.value = ${JSON.stringify(text)}; input.setSelectionRange(${caret}, ${caret}); input.dispatchEvent(new Event('input', { bubbles: true })); })()`
		);
	};

	await run(
		`chatNative.mentionFixtures = [
			{ user: { user_id: '10', login: 'maya', display_name: '마야', color: '#123456' }, in_channel: true },
			{ user: { user_id: '11', login: 'mark_tv', display_name: 'Mark_TV', color: '#abcdef' }, in_channel: true },
			{ user: { user_id: '12', login: 'malory', display_name: 'Malory', color: null }, in_channel: false }
		]`
	);

	// Bare '@' does not trigger
	await type('@');
	await delay(30);
	assert.equal(await run(`!!document.querySelector('[data-mention-picker]')`), false);

	// 1+ characters opens picker, renders localized display name + login and Other chat badge
	await type('@m');
	await wait(`document.querySelectorAll('[data-mention-option]').length === 3`);
	assert.deepEqual(
		await run(
			`Array.from(document.querySelectorAll('[data-mention-option]')).map(el => ({
				login: el.getAttribute('data-user-login'),
				text: el.querySelector('span')?.textContent,
				otherChat: !!el.querySelector('[data-mention-other-chat]'),
				selected: el.getAttribute('aria-selected')
			}))`
		),
		[
			{ login: 'maya', text: '마야 (maya)', otherChat: false, selected: 'true' },
			{ login: 'mark_tv', text: 'Mark_TV', otherChat: false, selected: 'false' },
			{ login: 'malory', text: 'Malory', otherChat: true, selected: 'false' }
		]
	);

	// ArrowDown / ArrowUp move selection and Tab inserts lowercase @login + trailing space
	await pressKey('ArrowDown');
	await wait(
		`document.querySelector('[data-user-login="mark_tv"]')?.getAttribute('aria-selected') === 'true'`
	);
	await pressKey('ArrowUp');
	await wait(
		`document.querySelector('[data-user-login="maya"]')?.getAttribute('aria-selected') === 'true'`
	);
	await pressKey('ArrowDown');
	await pressKey('Tab');
	await wait(`${INPUT}.value === '@mark_tv '`);
	assert.equal(await run(`!!document.querySelector('[data-mention-picker]')`), false);
	assert.equal(await run(`${INPUT}.selectionStart`), 9);
	assert.equal(await run('chatNative.calls.length'), 0, 'Tab did not submit chat');

	// Enter also accepts and inserts lowercase @login without submitting
	await type('hello @ma');
	await wait(`document.querySelectorAll('[data-mention-option]').length === 3`);
	await pressKey('Enter');
	await wait(`${INPUT}.value === 'hello @maya '`);
	assert.equal(await run(`${INPUT}.selectionStart`), 12);
	assert.equal(
		await run('chatNative.calls.length'),
		0,
		'Enter accepted mention without submitting'
	);

	// Mid-sentence insertion before existing space omits duplicate trailing space and positions caret right after @login
	await typeAt('hi @m world', 5);
	await wait(`document.querySelectorAll('[data-mention-option]').length === 3`);
	await pressKey('Enter');
	await wait(`${INPUT}.value === 'hi @maya world'`);
	assert.equal(await run(`${INPUT}.selectionStart`), 8);

	// Moving caret back into an existing @word without typing does NOT reopen the popup
	await run(
		`(() => { const input = ${INPUT}; input.focus(); input.setSelectionRange(6, 6); input.click(); })()`
	);
	await pressKey('ArrowRight');
	await delay(30);
	assert.equal(
		await run(`!!document.querySelector('[data-mention-picker]')`),
		false,
		'moving caret into existing @mention does not reopen picker'
	);

	// Escape dismisses current query; typing a new character reopens
	await type('@m');
	await wait(`!!document.querySelector('[data-mention-picker]')`);
	await pressKey('Escape');
	await wait(`!document.querySelector('[data-mention-picker]')`);
	await type('@ma');
	await wait(`!!document.querySelector('[data-mention-picker]')`);

	// Mouse click inserts and keeps input focused
	await run(`document.querySelector('[data-user-login="malory"]').click()`);
	await wait(`${INPUT}.value === '@malory '`);
	assert.equal(await run(`document.activeElement === ${INPUT}`), true);

	// Over-500-char mention completion shows inline error without mutating draft
	const longPrefix = 'a'.repeat(496);
	await type(`${longPrefix} @m`);
	await wait(`!!document.querySelector('[data-mention-picker]')`);
	await pressKey('Enter');
	await wait(`document.querySelector('${INLINE}')?.textContent.includes('500 characters')`);
	assert.equal(await run(`${INPUT}.value`), `${longPrefix} @m`);

	// Coexistence with :emote autocomplete — no overlapping popups
	await type(':ka');
	await wait(`!!document.querySelector('[data-emote-picker]')`);
	await typeAt('@m :ka', 2);
	await wait(`!!document.querySelector('[data-mention-picker]')`);
	assert.equal(
		await run(`!!document.querySelector('[data-emote-picker]')`),
		false,
		'emote picker stays hidden while mention picker is open'
	);

	// Setting toggle disables and hides mention autocomplete
	await run('chatNative.updateSettings({ chat: { mention_autocomplete_enabled: false } })');
	await wait(`!document.querySelector('[data-mention-picker]')`);
	const searchesBeforeDisable = await run<number>('chatNative.mentionSearches.length');
	await type('@ma');
	await delay(30);
	assert.equal(await run(`!!document.querySelector('[data-mention-picker]')`), false);
	assert.equal(await run<number>('chatNative.mentionSearches.length'), searchesBeforeDisable);
});

test('bare-word emote Tab completion (picker + inline), mid-sentence :emote reconciliation, no-match focus, and settings', async ({
	app
}) => {
	const { run, wait, type, settle, pressKey } = await openChatSubmit(app);
	const typeAt = async (text: string, caret: number) => {
		await run(
			`(() => { const input = ${INPUT}; input.focus(); input.value = ${JSON.stringify(text)}; input.setSelectionRange(${caret}, ${caret}); input.dispatchEvent(new Event('input', { bubbles: true })); })()`
		);
	};
	const focusAt = async (caret: number) => {
		await run(
			`(() => { const input = ${INPUT}; input.focus(); input.setSelectionRange(${caret}, ${caret}); })()`
		);
	};

	// Default Popup picker mode: single match opens picker (does not auto-insert)
	await type('ka');
	await pressKey('Tab');
	await wait(`document.querySelectorAll('[data-emote-picker] button').length === 1`);
	assert.equal(await run(`${INPUT}.value`), 'ka');
	await pressKey('Enter');
	await wait(`${INPUT}.value === 'Kappa '`);
	assert.equal(await run(`${INPUT}.selectionStart`), 6);
	assert.equal(await run(`!!document.querySelector('[data-emote-picker]')`), false);
	assert.equal(await run('chatNative.calls.length'), 0, 'Enter inserted without submitting');
	await pressKey('Enter');
	await wait('chatNative.calls.length === 1');
	let callIndex = 0;
	assert.equal(await run(`chatNative.calls[${callIndex}].message`), 'Kappa');
	assert.deepEqual(await run(`chatNative.calls[${callIndex}].diagnostics.last_completion`), {
		mode: 'tab_picker',
		method: 'keyboard',
		emote_id: '25',
		emote_name: 'Kappa',
		provider: 'Twitch',
		scope: 'Global',
		edited_since_selection: false
	});
	await settle(callIndex);

	// Prefix-first then substring ordering, Tab/Shift+Tab cycling, live-update while editing, Escape
	const fixtures = [
		{ provider: 'Twitch', name: 'monkaS' },
		{ provider: 'BTTV', name: 'Kappa' },
		{ provider: 'FFZ', name: 'Kapow' }
	];
	await run(
		`chatNative.fixtures = ${JSON.stringify(fixtures)}.map((emote, i) => ({ ...chatNative.emote, ...emote, id: String(100 + i) }))`
	);

	await type('ka');
	await pressKey('Tab');
	await wait(`document.querySelectorAll('[data-emote-picker] button').length === 3`);
	assert.deepEqual(
		await run(
			`Array.from(document.querySelectorAll('[data-emote-picker] img')).map(img => img.getAttribute('alt'))`
		),
		['Kappa', 'Kapow', 'monkaS'],
		'prefix matches precede substring matches'
	);

	// Live-update while editing: typing 'p' narrows to prefix matches Kappa & Kapow
	await type('kap');
	await wait(`document.querySelectorAll('[data-emote-picker] button').length === 2`);
	await pressKey('Tab');
	await pressKey('Enter');
	await wait(`${INPUT}.value === 'Kapow '`);

	// Live-update closes when below min_chars or zero matches
	await type('ka');
	await pressKey('Tab');
	await wait(`document.querySelectorAll('[data-emote-picker] button').length === 3`);
	await type('k');
	await wait(`!document.querySelector('[data-emote-picker]')`);

	await type('ka');
	await pressKey('Tab');
	await wait(`document.querySelectorAll('[data-emote-picker] button').length === 3`);
	await type('kaz');
	await wait(`!document.querySelector('[data-emote-picker]')`);

	// Mouse click in Tab popup inserts and keeps focus in chat input
	await type('ka');
	await pressKey('Tab');
	await wait(`document.querySelectorAll('[data-emote-picker] button').length === 3`);
	await app.page.locator('[data-emote-picker] img[alt="monkaS"]').click();
	await wait(`${INPUT}.value === 'monkaS '`);
	assert.equal(await run(`document.activeElement === ${INPUT}`), true);

	// Mid-sentence bare-word Tab completion omits duplicate space and restores caret
	await typeAt('hello ka world', 8);
	await pressKey('Tab');
	await wait(`document.querySelectorAll('[data-emote-picker] button').length === 3`);
	await pressKey('Enter');
	await wait(`${INPUT}.value === 'hello Kappa world'`);
	assert.equal(await run(`${INPUT}.selectionStart`), 11);

	// Mid-word caret does not trigger bare-word Tab completion
	const searchesBeforeMidWord = await run<number>('chatNative.searches.length');
	await typeAt('hello kappa', 8);
	await pressKey('Tab');
	await delay(30);
	assert.equal(await run(`!!document.querySelector('[data-emote-picker]')`), false);
	assert.equal(await run<number>('chatNative.searches.length'), searchesBeforeMidWord);

	// Reconciled mid-sentence :emote completion (no duplicate space, caret restored, mid-word rejected)
	await typeAt('hello :ka world', 9);
	await wait(`document.querySelectorAll('[data-emote-picker] button').length === 3`);
	await pressKey('Enter');
	await wait(`${INPUT}.value === 'hello Kappa world'`);
	assert.equal(await run(`${INPUT}.selectionStart`), 11);

	await typeAt('hello :kappa', 9);
	await delay(100);
	assert.equal(await run(`!!document.querySelector('[data-emote-picker]')`), false);

	// Exclusions: /, URLs, hyphen-joined, Shift+Tab when idle do not search
	for (const excluded of ['/ka', 'https://example.com/ka', 'foo-ka']) {
		const before = await run<number>('chatNative.searches.length');
		await type(excluded);
		await pressKey('Tab');
		await delay(30);
		assert.equal(await run(`!!document.querySelector('[data-emote-picker]')`), false, excluded);
		assert.equal(await run<number>('chatNative.searches.length'), before, excluded);
	}
	const beforeShiftTab = await run<number>('chatNative.searches.length');
	await type('ka');
	await pressKey('Tab', true);
	await delay(30);
	assert.equal(await run(`!!document.querySelector('[data-emote-picker]')`), false);
	assert.equal(await run<number>('chatNative.searches.length'), beforeShiftTab);

	// Over-500-char refusal in Tab popup mode
	const longPrefix = 'a'.repeat(496);
	await type(`${longPrefix} ka`);
	await pressKey('Tab');
	await wait(`!!document.querySelector('[data-emote-picker]')`);
	await pressKey('Enter');
	await wait(`document.querySelector('${INLINE}')?.textContent.includes('500 characters')`);
	assert.equal(await run(`${INPUT}.value`), `${longPrefix} ka`);
	await wait(`!document.querySelector('[data-emote-picker]')`);

	// Default no-match Tab moves focus out of the input; stay_in_input keeps focus in input
	await type('zzz');
	await pressKey('Tab');
	await wait(`document.activeElement !== ${INPUT}`);

	await run(
		`chatNative.updateSettings({ emotes: { tab_completion_no_match_behavior: 'stay_in_input' } })`
	);
	await wait(`chatNative.settings().emotes.tab_completion_no_match_behavior === 'stay_in_input'`);
	await type('zzz');
	await pressKey('Tab');
	await delay(30);
	assert.equal(await run(`document.activeElement === ${INPUT}`), true);

	// Inline cycling mode: immediate replacement, Tab/Shift+Tab cycling, Escape revert, mid-sentence, Enter submit
	await run(`chatNative.updateSettings({ emotes: { tab_completion_mode: 'inline' } })`);
	await wait(`chatNative.settings().emotes.tab_completion_mode === 'inline'`);

	await type('');
	await type('ka');
	await pressKey('Tab');
	await wait(`${INPUT}.value === 'Kappa '`);
	assert.equal(await run(`!!document.querySelector('[data-emote-picker]')`), false);
	assert.equal(await run(`${INPUT}.selectionStart`), 6);

	await pressKey('Tab');
	await wait(`${INPUT}.value === 'Kapow '`);
	await pressKey('Tab');
	await wait(`${INPUT}.value === 'monkaS '`);
	await pressKey('Tab');
	await wait(`${INPUT}.value === 'Kappa '`);
	await pressKey('Tab', true);
	await wait(`${INPUT}.value === 'monkaS '`);

	// Escape reverts inline cycle to original text, caret, and clears completion diagnostics
	await pressKey('Escape');
	await wait(`${INPUT}.value === 'ka'`);
	assert.equal(await run(`${INPUT}.selectionStart`), 2);
	await pressKey('Enter');
	await wait('chatNative.calls.length === 2');
	callIndex = 1;
	assert.equal(await run(`chatNative.calls[${callIndex}].message`), 'ka');
	assert.equal(await run(`chatNative.calls[${callIndex}].diagnostics.last_completion`), null);
	await settle(callIndex);

	// Inline cycling mid-sentence omits duplicate space and submits cleanly on Enter with tab_inline diagnostics
	await typeAt('hi ka there', 5);
	await pressKey('Tab');
	await wait(`${INPUT}.value === 'hi Kappa there'`);
	assert.equal(await run(`${INPUT}.selectionStart`), 8);
	await pressKey('Tab');
	await wait(`${INPUT}.value === 'hi Kapow there'`);
	assert.equal(await run(`${INPUT}.selectionStart`), 8);
	await pressKey('Enter');
	await wait('chatNative.calls.length === 3');
	callIndex = 2;
	assert.equal(await run(`chatNative.calls[${callIndex}].message`), 'hi Kapow there');
	assert.deepEqual(await run(`chatNative.calls[${callIndex}].diagnostics.last_completion`), {
		mode: 'tab_inline',
		method: 'keyboard',
		emote_id: '102',
		emote_name: 'Kapow',
		provider: 'FFZ',
		scope: 'Global',
		edited_since_selection: false
	});
	await settle(callIndex);

	// Inline cycling over-500-char refusal preserves draft
	await type(`${longPrefix} ka`);
	await focusAt(longPrefix.length + 3);
	await pressKey('Tab');
	await wait(`document.querySelector('${INLINE}')?.textContent.includes('500 characters')`);
	assert.equal(await run(`${INPUT}.value`), `${longPrefix} ka`);

	// Disabling tab_completion_enabled prevents bare-word Tab searches and lets focus move
	await run(`chatNative.updateSettings({ emotes: { tab_completion_enabled: false } })`);
	await wait(`chatNative.settings().emotes.tab_completion_enabled === false`);
	const searchesBeforeTabDisable = await run<number>('chatNative.searches.length');
	await type('ka');
	await pressKey('Tab');
	await wait(`document.activeElement !== ${INPUT}`);
	assert.equal(await run<number>('chatNative.searches.length'), searchesBeforeTabDisable);

	// Most-used ranking applies across picker button, colon autocomplete, and Tab completion (picker & inline)
	await run(
		`chatNative.updateSettings({ emotes: { tab_completion_enabled: true, tab_completion_mode: 'picker', search_sort_order: 'most_used', track_usage: true } })`
	);
	await wait(`chatNative.settings().emotes.tab_completion_enabled === true`);
	await run(`chatNative.usageCounts = { Kapow: 5, monkaS: 20 }`);

	// Picker button (empty query): pure usage rank across all emotes
	await app.page.locator('form button[type="button"]').click();
	await wait(`document.querySelectorAll('[data-emote-picker] button').length === 3`);
	assert.deepEqual(
		await run(
			`Array.from(document.querySelectorAll('[data-emote-picker] img')).map(img => img.getAttribute('alt'))`
		),
		['monkaS', 'Kapow', 'Kappa'],
		'picker button displays most-used emotes first'
	);
	await app.page.locator('form button[type="button"]').click();
	await wait(`!document.querySelector('[data-emote-picker]')`);

	// Colon autocomplete: prefix tier sorted by usage, substring tier after
	await type(':ka');
	await wait(`document.querySelectorAll('[data-emote-picker] button').length === 3`);
	assert.deepEqual(
		await run(
			`Array.from(document.querySelectorAll('[data-emote-picker] img')).map(img => img.getAttribute('alt'))`
		),
		['Kapow', 'Kappa', 'monkaS'],
		'colon autocomplete ranks prefix matches by usage before substring matches'
	);

	// Tab popup completion
	await type('ka');
	await pressKey('Tab');
	await wait(`document.querySelectorAll('[data-emote-picker] button').length === 3`);
	assert.deepEqual(
		await run(
			`Array.from(document.querySelectorAll('[data-emote-picker] img')).map(img => img.getAttribute('alt'))`
		),
		['Kapow', 'Kappa', 'monkaS'],
		'Tab popup completion ranks prefix matches by usage'
	);
	await pressKey('Escape');
	await wait(`!document.querySelector('[data-emote-picker]')`);

	// Tab inline completion inserts top-ranked match first
	await run(`chatNative.updateSettings({ emotes: { tab_completion_mode: 'inline' } })`);
	await wait(`chatNative.settings().emotes.tab_completion_mode === 'inline'`);
	await type('ka');
	await pressKey('Tab');
	await wait(`${INPUT}.value === 'Kapow '`);

	// Switching to default sort order or disabling track_usage reverts to default order
	await run(
		`chatNative.updateSettings({ emotes: { tab_completion_mode: 'picker', search_sort_order: 'default' } })`
	);
	await wait(`chatNative.settings().emotes.search_sort_order === 'default'`);
	await type('ka');
	await pressKey('Tab');
	await wait(`document.querySelectorAll('[data-emote-picker] button').length === 3`);
	assert.deepEqual(
		await run(
			`Array.from(document.querySelectorAll('[data-emote-picker] img')).map(img => img.getAttribute('alt'))`
		),
		['Kappa', 'Kapow', 'monkaS'],
		'default sort order ignores usage counts'
	);

	await run('delete chatNative.usageCounts; delete chatNative.fixtures');
});

test('sent-message history recalls per-channel messages with Up/Down, preserves drafts, and respects pickers and logout', async ({
	app
}) => {
	const { run, wait, type, submit, settle, pressKey } = await openChatSubmit(app);

	const caret = () =>
		run<{ start: number | null; end: number | null }>(
			`({ start: ${INPUT}.selectionStart, end: ${INPUT}.selectionEnd })`
		);

	// Empty history: Up and Down are no-ops and do not wipe unsent input.
	await type('unsent before history');
	await pressKey('ArrowUp');
	assert.equal(await run(`${INPUT}.value`), 'unsent before history');
	await pressKey('ArrowDown');
	assert.equal(await run(`${INPUT}.value`), 'unsent before history');
	await type('');

	// Send messages including a consecutive duplicate (collapsed) and a non-consecutive duplicate (kept).
	for (const text of ['first', 'second', 'second', 'third', 'first']) {
		const idx = await submit(text);
		await settle(idx);
	}

	// Unsent draft is saved on first ArrowUp and restored on ArrowDown past newest; caret stays at end.
	await type('draft in progress');
	await pressKey('ArrowUp');
	await wait(`${INPUT}.value === 'first'`);
	assert.deepEqual(await caret(), { start: 5, end: 5 });

	await pressKey('ArrowUp');
	await wait(`${INPUT}.value === 'third'`);
	assert.deepEqual(await caret(), { start: 5, end: 5 });

	await pressKey('ArrowUp');
	await wait(`${INPUT}.value === 'second'`);
	assert.deepEqual(await caret(), { start: 6, end: 6 });

	await pressKey('ArrowUp');
	await wait(`${INPUT}.value === 'first'`);
	assert.deepEqual(await caret(), { start: 5, end: 5 });

	// Clamping at oldest entry keeps value and caret at end.
	await pressKey('ArrowUp');
	assert.equal(await run(`${INPUT}.value`), 'first');
	assert.deepEqual(await caret(), { start: 5, end: 5 });

	// Step forward back through history to the saved draft.
	await pressKey('ArrowDown');
	await wait(`${INPUT}.value === 'second'`);
	await pressKey('ArrowDown');
	await wait(`${INPUT}.value === 'third'`);
	await pressKey('ArrowDown');
	await wait(`${INPUT}.value === 'first'`);
	await pressKey('ArrowDown');
	await wait(`${INPUT}.value === 'draft in progress'`);
	assert.deepEqual(await caret(), { start: 17, end: 17 });

	// Editing a recalled message then pressing Up/Down discards the unsubmitted edit.
	await pressKey('ArrowUp');
	await wait(`${INPUT}.value === 'first'`);
	await type('first edited');
	await pressKey('ArrowUp');
	await wait(`${INPUT}.value === 'third'`);
	await pressKey('ArrowDown');
	await wait(`${INPUT}.value === 'first'`);
	await pressKey('ArrowDown');
	await wait(`${INPUT}.value === 'draft in progress'`);

	// Editing a recalled message and sending records the edited message and resets navigation.
	await pressKey('ArrowUp');
	await wait(`${INPUT}.value === 'first'`);
	await type('first revised');
	const revisedIdx = await run<number>('chatNative.calls.length');
	await pressKey('Enter');
	await wait(`chatNative.calls.length === ${revisedIdx + 1}`);
	await settle(revisedIdx);
	await pressKey('ArrowUp');
	await wait(`${INPUT}.value === 'first revised'`);
	await pressKey('ArrowDown');
	await wait(`${INPUT}.value === ''`);

	// Failed/rejected sends are recorded immediately on submit, while blocked sends during sendPending are not.
	const rejectedIdx = await submit('will fail');
	await type('blocked while pending');
	await run(`${FORM}.requestSubmit()`);
	assert.equal(await run('chatNative.calls.length'), rejectedIdx + 1);
	await settle(rejectedIdx, failure('rejected'));
	await type('');
	await pressKey('ArrowUp');
	await wait(`${INPUT}.value === 'will fail'`);
	await pressKey('ArrowUp');
	await wait(`${INPUT}.value === 'first revised'`);
	await pressKey('ArrowDown');
	await wait(`${INPUT}.value === 'will fail'`);
	await pressKey('ArrowDown');
	await wait(`${INPUT}.value === ''`);

	// Modifier keys (Shift+ArrowUp) do not trigger history recall.
	await type('keep with shift');
	await pressKey('ArrowUp', true);
	assert.equal(await run(`${INPUT}.value`), 'keep with shift');

	// Per-channel isolation and survival across channel switches.
	await run(`chatNative.navigate('other')`);
	await wait(`chatNative.joins.at(-1) === 'other'`);
	await run(`${INPUT}.focus()`);
	await pressKey('ArrowUp');
	assert.equal(await run(`${INPUT}.value`), '', 'other channel starts with empty history');
	const otherIdx = await submit('hello other');
	await settle(otherIdx);
	await pressKey('ArrowUp');
	await wait(`${INPUT}.value === 'hello other'`);

	await run(`chatNative.navigate('maya')`);
	await wait(`chatNative.joins.at(-1) === 'maya'`);
	await run(`${INPUT}.focus()`);
	await pressKey('ArrowUp');
	await wait(`${INPUT}.value === 'will fail'`);

	// Recalling messages with @mention or :emote tokens does not open autocomplete pickers.
	await run(
		`chatNative.mentionFixtures = [
			{ user: { user_id: '10', login: 'alice', display_name: 'Alice' } },
			{ user: { user_id: '11', login: 'alicia', display_name: 'Alicia' } }
		]`
	);
	const tokenIdx = await submit('@ali :ka');
	await settle(tokenIdx);
	await pressKey('ArrowUp');
	await wait(`${INPUT}.value === '@ali :ka'`);
	await delay(120);
	assert.equal(await run(`!!document.querySelector('[data-mention-picker]')`), false);
	assert.equal(await run(`!!document.querySelector('[data-emote-picker]')`), false);
	await pressKey('ArrowDown');
	await wait(`${INPUT}.value === ''`);

	// Mention picker ArrowUp/ArrowDown takes precedence over sent-message history.
	await type('@al');
	await wait(`document.querySelectorAll('[data-mention-picker] [role="option"]').length === 2`);
	await pressKey('ArrowDown');
	assert.equal(
		await run(
			`document.querySelector('[data-mention-picker] [aria-selected="true"]')?.textContent?.includes('Alicia')`
		),
		true
	);
	assert.equal(await run(`${INPUT}.value`), '@al');
	await pressKey('ArrowUp');
	assert.equal(
		await run(
			`document.querySelector('[data-mention-picker] [aria-selected="true"]')?.textContent?.includes('Alice')`
		),
		true
	);
	assert.equal(await run(`${INPUT}.value`), '@al');
	await pressKey('Escape');
	await wait(`!document.querySelector('[data-mention-picker]')`);

	// Emote picker open prevents ArrowUp from overwriting the composer with sent history.
	await type(':ka');
	await wait(`!!document.querySelector('[data-emote-picker] img[alt="Kappa"]')`);
	await pressKey('ArrowUp');
	assert.equal(await run(`${INPUT}.value`), ':ka');
	await pressKey('Escape');
	await wait(`!document.querySelector('[data-emote-picker]')`);

	// Logout clears history across channels.
	await run(
		`chatNative.setAuth({ phase: 'unauthorized', device_code: '', verification_uri: '', token: null })`
	);
	await run('new Promise(resolve => requestAnimationFrame(resolve))');
	await run(
		`chatNative.setAuth({ phase: 'authorized', device_code: '', verification_uri: '', token: { user_id: '2', login: 'jerod', profile_image_url: '' } })`
	);
	await run('new Promise(resolve => requestAnimationFrame(resolve))');
	await type('');
	await pressKey('ArrowUp');
	assert.equal(await run(`${INPUT}.value`), '');
	await run(`chatNative.navigate('other')`);
	await wait(`chatNative.joins.at(-1) === 'other'`);
	await run(`${INPUT}.focus()`);
	await pressKey('ArrowUp');
	assert.equal(await run(`${INPUT}.value`), '');

	await run('delete chatNative.mentionFixtures');
});

test('chat composer supports explicit Send button, multiline auto-grow with hidden scrollbar, Enter submit, and newline normalization', async ({
	app
}) => {
	const { run, wait, type, settle, pressKey } = await openChatSubmit(app);
	const SEND = `document.querySelector('[data-chat-send]')`;

	// Empty draft disables the Send button and keeps resting height single-line
	assert.equal(await run<boolean>(`${SEND}.disabled`), true);
	const restingHeight = await run<number>(`${INPUT}.getBoundingClientRect().height`);

	// Whitespace-only draft disables Send and Enter shows 'Message cannot be empty' without clearing input,
	// regardless of trim_trailing_whitespace.
	for (const trimSetting of [true, false]) {
		await run(`chatNative.updateSettings({ chat: { trim_trailing_whitespace: ${trimSetting} } })`);
		await wait(`chatNative.settings().chat.trim_trailing_whitespace === ${trimSetting}`);
		await type('   \t  ');
		assert.equal(await run<boolean>(`${SEND}.disabled`), true);
		await pressKey('Enter');
		await wait(
			`document.querySelector('${INLINE}')?.textContent.includes('Message cannot be empty')`
		);
		assert.equal(await run(`${INPUT}.value`), '   \t  ');
		assert.equal(await run('chatNative.calls.length'), 0);
	}
	await run('chatNative.updateSettings({ chat: { trim_trailing_whitespace: true } })');
	await wait('chatNative.settings().chat.trim_trailing_whitespace === true');
	await type('');

	// Typing enables Send and clicking it submits and resets state
	await type('hello via button');
	assert.equal(await run<boolean>(`${SEND}.disabled`), false);
	await run(`${SEND}.click()`);
	await wait('chatNative.calls.length === 1');
	assert.equal(await run('chatNative.calls[0].message'), 'hello via button');
	assert.equal(await run(`${INPUT}.value`), '');
	await settle(0);
	assert.equal(await run<boolean>(`${SEND}.disabled`), true);

	// Multiline long draft grows the textarea vertically up to its cap without showing a scrollbar
	const longDraft = 'word '.repeat(90).trim();
	await type(longDraft);
	await wait(`${INPUT}.getBoundingClientRect().height > ${restingHeight}`);
	const grownHeight = await run<number>(`${INPUT}.getBoundingClientRect().height`);
	assert.ok(grownHeight > restingHeight, 'multiline draft should expand textarea vertically');
	assert.ok(grownHeight <= 114, `textarea height should cap near 112px (got ${grownHeight})`);
	assert.equal(await run(`getComputedStyle(${INPUT}).scrollbarWidth`), 'none');

	// Resizing across composer wrapping and layout breakpoints emits zero ResizeObserver loop errors.
	for (const width of [800, 600, 450, 340, 280, 420, 700, 900]) {
		await app.viewport(width, 600);
		await delay(25);
	}
	await wait(`${INPUT}.getBoundingClientRect().height > ${restingHeight}`);
	await app.assertNoErrors();

	// Enter submits inside the textarea without inserting a newline, then restores single-line height
	await pressKey('Enter');
	await wait('chatNative.calls.length === 2');
	assert.equal(await run('chatNative.calls[1].message'), longDraft);
	await settle(1);
	await wait(`${INPUT}.getBoundingClientRect().height <= ${restingHeight + 2}`);

	// Pasted/input newlines flatten to spaces so Twitch messages stay single-paragraph
	await type('first line\nsecond line\r\nthird line');
	await wait(`${INPUT}.value === 'first line second line third line'`);
	await pressKey('Enter');
	await wait('chatNative.calls.length === 3');
	assert.equal(await run('chatNative.calls[2].message'), 'first line second line third line');
	await settle(2);
});
