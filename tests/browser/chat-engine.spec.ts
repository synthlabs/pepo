import assert from 'node:assert/strict';
import { setTimeout as delay } from 'node:timers/promises';
import { expect } from '@playwright/test';
import { capturedBaseURL, test, waitForExpression } from '../support/browser/fixtures';

interface RowSnapshot {
	index: string | undefined;
	background: string;
	shade: 'primary' | 'secondary' | null;
}

const checkHistoricalTranslationsSource = `async function checkHistoricalTranslations() {
	const native = window.chatNative;
	const viewport = document.querySelector('[aria-label="Chat messages"]');
	const rows = () => [
		...viewport.querySelectorAll('[data-chat-message-index]:not([data-chat-system-message])')
	];
	const visibleRows = () => {
		const box = viewport.getBoundingClientRect();
		return rows().filter((row) => {
			const rect = row.getBoundingClientRect();
			return rect.bottom > box.top && rect.top < box.bottom;
		});
	};
	const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
	const settle = async () => {
		for (let i = 0; i < 2; i++) await new Promise(requestAnimationFrame);
		await wait(0);
		for (let i = 0; i < 2; i++) await new Promise(requestAnimationFrame);
	};
	const require = (condition, message) => {
		if (!condition) throw new Error(message);
	};
	const gap = () => Math.abs(viewport.scrollHeight - viewport.clientHeight - viewport.scrollTop);
	const translated = (row) => !!row.querySelector('[data-chat-translation]');
	await document.fonts.ready;
	await settle();
	require(rows().length > 0 && rows().length < 200 && gap() < 1, 'Restored virtualized history did not open at the bottom with bounded rows: ' + rows().length);
	const protectedRows = visibleRows();
	const baseline = protectedRows.map((row) => row.firstElementChild.getBoundingClientRect().top);
	const above = rows()
		.filter((row) => row.getBoundingClientRect().bottom < viewport.getBoundingClientRect().top);
	require(above.length > 0, 'Expected mounted overscan rows above the viewport');
	let maxMovement = 0;
	let maxGap = 0;
	let samples = 0;
	let sampling = true;
	const sample = () => {
		maxMovement = Math.max(
			maxMovement,
			...protectedRows.map((row, i) =>
				Math.abs(row.firstElementChild.getBoundingClientRect().top - baseline[i])
			)
		);
		maxGap = Math.max(maxGap, gap());
		samples++;
	};
	const sampleFrame = () =>
		requestAnimationFrame(() => {
			setTimeout(() => {
				if (sampling) sample();
			}, 0);
			if (sampling) sampleFrame();
		});
	sampleFrame();
	try {
		for (const row of [...protectedRows, ...above]) {
			const id = row.dataset.chatMessageIndex;
			native.translate(
				'backlog',
				('Translated history ' + id + ' with text that wraps at narrow widths. ').repeat(3),
				id
			);
			await wait(12);
		}
		await settle();
		require(protectedRows.every((row) => !translated(row)), 'A visible historical translation was revealed');
		require(above.every(translated), 'Offscreen historical translations were not revealed');
		native.reset();
		await settle();
		const resetProtected = protectedRows.map((row) =>
			viewport.querySelector('[data-chat-message-index="' + row.dataset.chatMessageIndex + '"]')
		);
		require(resetProtected.every((row) => row && !translated(row)), 'A feed reset revealed protected translations');
		sample();
	} finally {
		sampling = false;
	}
	require(maxMovement < 1 && maxGap < 1, 'Historical catch-up moved visible originals: ' + JSON.stringify({ maxMovement, maxGap }));
	const protectedRow = protectedRows.at(-1);
	const protectedId = protectedRow.dataset.chatMessageIndex;
	viewport.dispatchEvent(new WheelEvent('wheel', { deltaY: -500, bubbles: true }));
	viewport.scrollTop -= viewport.clientHeight * 2;
	native.translate('backlog', 'translated-during-manual-scroll', protectedId);
	await wait(80);
	const maybeMountedBeforeSettle = viewport.querySelector('[data-chat-message-index="' + protectedId + '"]');
	require(!maybeMountedBeforeSettle || !translated(maybeMountedBeforeSettle), 'Historical translations changed during manual scrolling');
	const anchor = visibleRows()[0];
	const anchorTop = anchor.getBoundingClientRect().top;
	await wait(300);
	await settle();
	require(Math.abs(anchor.getBoundingClientRect().top - anchorTop) < 1, 'Offscreen reveal moved the paused anchor');
	const scrollingPast = visibleRows()[0];
	const scrollingPastId = scrollingPast.dataset.chatMessageIndex;
	const replacement = 'paused-above-translation '.repeat(60).trim();
	native.translate('backlog', replacement, scrollingPastId);
	await settle();
	require(!scrollingPast.textContent.includes(replacement), 'A visible historical replacement was revealed');
	viewport.dispatchEvent(new WheelEvent('wheel', { deltaY: 500, bubbles: true }));
	viewport.scrollTop += viewport.clientHeight * 0.8;
	await wait(80);
	const pausedAnchor = visibleRows()[0];
	const pausedTop = pausedAnchor.getBoundingClientRect().top;
	let pausedMovement = 0;
	let pausedSampling = true;
	const samplePausedFrame = () =>
		requestAnimationFrame(() => {
			setTimeout(() => {
				if (pausedSampling)
					pausedMovement = Math.max(
						pausedMovement,
						Math.abs(pausedAnchor.getBoundingClientRect().top - pausedTop)
					);
			}, 0);
			if (pausedSampling) samplePausedFrame();
		});
	samplePausedFrame();
	await wait(350);
	await settle();
	pausedSampling = false;
	const scrollingPastAfter = viewport.querySelector('[data-chat-message-index="' + scrollingPastId + '"]');
	require(scrollingPastAfter?.textContent.includes(replacement), 'A translation above the paused viewport was not revealed');
	require(pausedMovement < 1, 'A translation above the paused viewport moved its anchor: ' + pausedMovement);
	const jump = document.querySelector('button[aria-label^="Jump to"]');
	require(!!jump, 'Offscreen reveal unexpectedly resumed chat');
	jump.click();
	await settle();
	const protectedAfterJump = viewport.querySelector('[data-chat-message-index="' + protectedId + '"]');
	require(protectedAfterJump && translated(protectedAfterJump) && gap() < 1, 'Scrolling back did not show the completed translation');
	native.push('backlog', 'live-after-backlog');
	await wait(240);
	await settle();
	native.translate('backlog', 'live-translation-after-backlog');
	await wait(50);
	await settle();
	require(rows().at(-1).textContent.includes('live-translation-after-backlog'), 'Live translation was deferred');
	require(gap() < 1, 'Live translation lost the bottom');
	const lastHistorical = rows().at(-2);
	const revisitId = lastHistorical.dataset.chatMessageIndex;
	native.translate('backlog', 'completed-before-revisit', revisitId);
	await settle();
	require(!lastHistorical.textContent.includes('completed-before-revisit'), 'A visible replacement was revealed');
	native.translate('backlog', 'completed-before-revisit', revisitId);
	native.go(null);
	await settle();
	native.go('backlog');
	await settle();
	const revisited = document.querySelector('[data-chat-message-index="' + revisitId + '"]');
	require(revisited?.textContent.includes('completed-before-revisit'), 'Completed translations were lost on navigation');
	return { maxMovement, maxGap, pausedMovement, samples, visibleProtected: protectedRows.length, offscreenTranslated: above.length };
}`;

const checkSystemMessagesSource = `async function checkSystemMessages() {
	const native = window.chatNative;
	const wait = (ms = 180) => new Promise((resolve) => setTimeout(resolve, ms));
	const flush = async () => {
		await wait(0);
		for (let i = 0; i < 2; i++) await new Promise(requestAnimationFrame);
	};
	const waitFor = async (predicate, timeout = 200) => {
		const deadline = performance.now() + timeout;
		while (!predicate() && performance.now() < deadline) {
			await new Promise(requestAnimationFrame);
		}
		return predicate();
	};
	const require = (condition, message) => { if (!condition) throw new Error(message); };
	await native.go(null);
	await flush();
	Object.assign(native.settings.obj.chat, {
		message_limit: 1000, alternate_backgrounds: true, show_timestamps: true, center_system_messages: false
	});
	await native.settings.sync();
	native.seed('notices', 80);
	await native.go('notices');
	await flush();
	const viewport = document.querySelector('[aria-label="Chat messages"]');
	const rows = () => [...viewport.querySelectorAll('[data-chat-message-index]')];
	const notices = () => [...viewport.querySelectorAll('[data-chat-system-message]')];
	const gap = () => Math.abs(viewport.scrollHeight - viewport.clientHeight - viewport.scrollTop);
	const previous = rows().at(-1);
	const previousBackground = getComputedStyle(previous).backgroundColor;
	for (const icon of ['info', 'shield', 'clock', 'success', 'warning', 'error']) {
		native.system('notices', { icon, segments: [{ type: 'text', text: 'Synthetic ' + icon + ' notice' }] });
	}
	native.push('notices', 'chat-after-notices');
	await waitFor(() => notices().length === 6 && rows().at(-1)?.textContent?.includes('chat-after-notices'), 500);
	await flush();
	require(notices().length === 6, 'Missing system icons');
	require(notices().every((row) => row.querySelector('svg[aria-hidden="true"]')), 'System icon is not decorative');
	require(native.settings.obj.chat.show_system_message_background &&
		notices().every((row) => getComputedStyle(row).backgroundColor !== 'rgba(0, 0, 0, 0)'),
		'System backgrounds are not on by default');
	const afterNotices = rows().at(-1);
	const afterNoticesBackground = getComputedStyle(afterNotices).backgroundColor;
	require(afterNoticesBackground !== previousBackground, 'Notices consumed ordinary row alternation');
	const backgrounds = new Set([previousBackground, afterNoticesBackground]);
	require(!backgrounds.has(getComputedStyle(notices()[0]).backgroundColor), 'System background matches a chat shade');
	const enabledBackground = getComputedStyle(notices()[0]).backgroundColor;
	native.settings.obj.chat.show_system_message_background = false;
	await native.settings.sync();
	await flush();
	require(notices().every((row) => getComputedStyle(row).backgroundColor === 'rgba(0, 0, 0, 0)'),
		'Disabling system backgrounds did not clear notice fill');
	native.settings.obj.chat.show_system_message_background = true;
	await native.settings.sync();
	await flush();
	native.system('notices', {
		icon: 'shield',
		segments: [
			{ type: 'user', user_id: 'viewer', login: 'viewer', display_name: 'Viewer' },
			{ type: 'text', text: ' was timed out. ' },
			{ type: 'emphasis', text: 'Synthetic wrapping notice. ' },
			{ type: 'text', text: 'LongNotice'.repeat(45) },
			{ type: 'link', text: ' Details', url: 'https://example.com/notice' }
		]
	});
	await waitFor(() => notices().length === 7, 500);
	await flush();
	const notice = notices().at(-1);
	const canvas = document.createElement('canvas');
	canvas.width = canvas.height = 1;
	const context = canvas.getContext('2d', { willReadFrequently: true });
	const luminance = (row, value) => {
		context.clearRect(0, 0, 1, 1);
		context.fillStyle = '#fff';
		context.fillRect(0, 0, 1, 1);
		const ancestors = [];
		for (let element = row; element; element = element.parentElement) ancestors.unshift(element);
		for (const element of ancestors) {
			context.fillStyle = getComputedStyle(element).backgroundColor;
			context.fillRect(0, 0, 1, 1);
		}
		context.fillStyle = value;
		context.fillRect(0, 0, 1, 1);
		return [...context.getImageData(0, 0, 1, 1).data]
			.slice(0, 3)
			.map((v) => v / 255)
			.map((v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4))
			.reduce((sum, v, i) => sum + v * [0.2126, 0.7152, 0.0722][i], 0);
	};
	const link = notice.querySelector('a');
	link.focus();
	let contrast = Infinity;
	let focusContrast = Infinity;
	const checkNoticeContrast = () => {
		const style = getComputedStyle(notice);
		const background = luminance(notice, 'transparent');
		const foreground = luminance(notice, style.color);
		const ratio = (value) => (Math.max(value, background) + 0.05) / (Math.min(value, background) + 0.05);
		const textContrast = ratio(foreground);
		contrast = Math.min(contrast, textContrast);
		require(textContrast >= 4.5, 'System text contrast below 4.5');
		require(Math.abs(foreground - background) < Math.abs(luminance(notice, getComputedStyle(document.body).color) - background), 'System text is not muted');
		const focusStyle = getComputedStyle(link);
		const outlineContrast = ratio(luminance(notice, focusStyle.outlineColor));
		focusContrast = Math.min(focusContrast, outlineContrast);
		require(link.matches(':focus-visible') && parseFloat(focusStyle.outlineWidth) >= 2 && outlineContrast >= 3, 'System link keyboard focus is not sufficiently visible');
	};
	let maxIconCenterOffset = 0;
	let cachedDividerGap = '';
	let cachedDividerColor = '';
	const checkNoticeLayout = () => {
		const settings = native.settings.obj.chat;
		const divider = document.querySelector('[data-chat-history-divider]');
		if (divider) {
			cachedDividerGap = getComputedStyle(divider).columnGap;
			const dividerLine = divider.querySelector('span');
			if (dividerLine) cachedDividerColor = getComputedStyle(dividerLine).backgroundColor;
		}
		for (const row of notices()) {
			const rowStyle = getComputedStyle(row);
			const timestamp = row.querySelector('span.text-xs');
			require(!!timestamp === (settings.show_timestamps && !settings.center_system_messages), 'System timestamp ignored visibility setting');
			require(rowStyle.backgroundColor === (settings.show_system_message_background ? enabledBackground : 'rgba(0, 0, 0, 0)'), 'System background ignored its setting');
			const content = row.querySelector('[data-chat-system-message-content]').getBoundingClientRect();
			const lines = [...row.querySelectorAll('[data-chat-system-message-line]')];
			require(lines.length === (settings.center_system_messages ? 2 : 0), 'System divider lines ignored alignment');
			if (settings.center_system_messages) {
				const rects = lines.map((line) => line.getBoundingClientRect());
				require(Math.abs(rects[0].width - rects[1].width) <= 0.5, 'System divider lines are not equal widths');
				if (divider) {
					require(rowStyle.columnGap === cachedDividerGap, 'System divider spacing differs from the history divider');
				}
				for (const [i, line] of lines.entries()) {
					const rect = rects[i];
					require(line.getAttribute('aria-hidden') === 'true', 'System divider is not decorative');
					require(rect.width >= 1.5 * parseFloat(getComputedStyle(document.documentElement).fontSize) && rect.height === 1, 'System divider line dimensions are incorrect');
					require(getComputedStyle(line).backgroundColor === cachedDividerColor, 'System divider line color differs from the history divider');
					require(Math.abs(rect.top + rect.height / 2 - (content.top + content.height / 2)) <= 0.5, 'System divider lines are not vertically centered beside the content');
				}
			}
			for (const element of row.querySelectorAll('svg, span.text-xs, strong, a')) {
				require(getComputedStyle(element).color === rowStyle.color, 'System icon, timestamp, or text did not inherit the muted color');
			}
			const icon = row.querySelector('svg');
			if (!icon) continue;
			const slot = icon.parentElement.getBoundingClientRect();
			const rect = icon.getBoundingClientRect();
			const offset = Math.max(
				Math.abs(rect.left + rect.width / 2 - (slot.left + slot.width / 2)),
				Math.abs(rect.top + rect.height / 2 - (slot.top + slot.height / 2))
			);
			maxIconCenterOffset = Math.max(maxIconCenterOffset, offset);
			require(offset <= 0.5, 'System icon is not centered within its slot');
			require(Math.abs(slot.height - parseFloat(rowStyle.lineHeight)) <= 0.5 &&
				Math.abs(slot.top - row.getBoundingClientRect().top - parseFloat(rowStyle.paddingTop)) <= 0.5,
				'System icon slot is not aligned with the first text line');
		}
	};
	for (const fontSize of [16, 32]) {
		document.documentElement.style.fontSize = fontSize + 'px';
		for (const centered of [false, true]) {
			for (const timestamps of [true, false]) {
				for (const background of [false, true]) {
					for (const striped of [true, false]) {
						Object.assign(native.settings.obj.chat, {
							center_system_messages: centered,
							show_timestamps: timestamps,
							show_system_message_background: background,
							alternate_backgrounds: striped
						});
						await native.settings.sync();
						await flush();
						await waitFor(() => gap() < 1, 200);
						checkNoticeLayout();
						checkNoticeContrast();
						require(getComputedStyle(notice).textAlign === (centered ? 'center' : 'start'), 'System alignment did not update');
						require(notices().every((row) => row.scrollWidth <= row.clientWidth + 1), 'System content overflows');
						const mountedOrdinary = viewport.querySelector(
							'[data-chat-message-index="' + afterNotices.dataset.chatMessageIndex + '"]'
						);
						if (mountedOrdinary) {
							require(getComputedStyle(mountedOrdinary).backgroundColor === (striped ? afterNoticesBackground : 'rgba(0, 0, 0, 0)'), 'System settings changed ordinary message backgrounds');
						}
						require(gap() < 1, 'Notice reflow lost pinned bottom');
					}
				}
			}
		}
	}
	document.documentElement.style.fontSize = '16px';
	native.settings.obj.chat.alternate_backgrounds = false;
	native.settings.obj.chat.show_timestamps = false;
	await native.settings.sync();
	await flush();
	require(getComputedStyle(notice).backgroundColor === enabledBackground, 'Disabling striping removed the system background');
	require(!notice.querySelector('span.text-xs'), 'System timestamp ignored visibility setting');
	native.settings.obj.chat.alternate_backgrounds = true;
	native.settings.obj.chat.show_timestamps = true;
	await native.settings.sync();
	await flush();
	viewport.dispatchEvent(new WheelEvent('wheel', { deltaY: -100, bubbles: true }));
	viewport.scrollTop = viewport.scrollHeight / 2;
	viewport.dispatchEvent(new Event('scroll'));
	await wait(280);
	const box = viewport.getBoundingClientRect();
	const anchor = rows().find((row) => row.getBoundingClientRect().top >= box.top);
	const top = anchor.getBoundingClientRect().top;
	native.system('notices', { segments: [{ type: 'text', text: 'Synthetic paused notice' }] });
	native.push('notices', 'paused-chat');
	await wait(280);
	require(Math.abs(anchor.getBoundingClientRect().top - top) < 1, 'Mixed arrivals moved paused anchor');
	const paused = document.querySelector('button[aria-label^="Jump to"]');
	require(
		paused?.getAttribute('aria-label')?.includes('2 new messages') &&
			(paused?.textContent.includes('2 new messages') || paused?.textContent.includes('2 new')),
		'System notice not counted as unread'
	);
	paused.click();
	await flush();
	require(gap() < 1, 'Jump did not reach mixed timeline bottom');
	native.reset();
	await flush();
	require(notices().length === 8, 'Reset lost notices');
	await native.go(null);
	await flush();
	await native.go('notices');
	await flush();
	require(document.querySelectorAll('[data-chat-system-message]').length === 8, 'Channel return lost notices');
	const originalFrame = window.requestAnimationFrame;
	let callbacks = 0;
	window.requestAnimationFrame = (callback) =>
		originalFrame((time) => { callbacks++; callback(time); });
	try {
		native.system('notices', { segments: [{ type: 'text', text: 'Synthetic final notice' }] });
		native.push('notices', 'final-chat');
		await wait(300);
		const settled = callbacks;
		await wait(180);
		require(callbacks === settled, 'Mixed arrivals left an animation frame loop running');
	} finally {
		window.requestAnimationFrame = originalFrame;
	}
	return { contrast, focusContrast, maxIconCenterOffset, count: 9, idleFrames: callbacks };
}`;

const checkUsernamesSource = `async function checkUsernames() {
	const native = window.chatNative;
	const flush = async () => {
		await new Promise((resolve) => setTimeout(resolve, 0));
		for (let i = 0; i < 2; i++) await new Promise(requestAnimationFrame);
	};
	const waitFor = async (predicate, timeout = 1000) => {
		const deadline = performance.now() + timeout;
		while (performance.now() < deadline) {
			const value = predicate();
			if (value) return value;
			await new Promise(requestAnimationFrame);
		}
		return predicate();
	};
	const settlePause = async () => {
		await new Promise((resolve) => setTimeout(resolve, 350));
		for (let i = 0; i < 3; i++) await new Promise(requestAnimationFrame);
	};
	const require = (condition, message) => { if (!condition) throw new Error(message); };
	Object.assign(native.settings.obj.chat, {
		message_limit: 1000,
		show_login_for_different_display_name: true,
		use_display_names_in_mentions: false,
		bold_mentions: false,
		center_system_messages: false,
		show_system_message_background: false
	});
	native.settings.obj.translation.layout = 'message_text';
	await native.settings.sync();
	native.clearUsers();
	native.seed('usernames', 0);
	for (let i = 0; i < 100; i++)
		native.custom('usernames', {
			chatter_user_id: 'writer',
			chatter_user_login: 'writer',
			chatter_user_name: '작성자',
			color: '#4488bb',
			text: 'Hello @MaYa, message ' + i,
			fragments: [
				{ Text: { index: 0, text: 'Hello ' } },
				{ Mention: { index: 1, text: '@MaYa', login: 'maya', user_id: null, display_name: null } },
				{ Text: { index: 2, text: ', message ' + i + ' with some wrapping text.' } }
			]
		});
	await native.go('usernames');
	await flush();
	let viewport = document.querySelector('[aria-label="Chat messages"]');
	const mentions = () => [...viewport.querySelectorAll('[data-chat-username="mention"]')];
	const authors = () => [...viewport.querySelectorAll('[data-chat-username="author"]')];
	const rows = () => [...viewport.querySelectorAll('[data-chat-message-index]')];
	const gap = () => Math.abs(viewport.scrollHeight - viewport.clientHeight - viewport.scrollTop);
	require(
		await waitFor(
			() =>
				rows().length > 0 &&
				mentions().length === rows().length &&
				rows().at(-1)?.textContent.includes('message 99')
		),
		'Mention buttons missing from retained history'
	);
	require(authors().every((button) => button.textContent === '작성자 (writer)'), 'Author name formatting failed');
	require(mentions().every((button) => button.textContent === '@MaYa'), 'Typed mention text changed');
	require(getComputedStyle(mentions()[0]).fontWeight === '400', 'Mentions should start at body weight');
	const count = rows().length;
	const beforeUnread = document.querySelector('[aria-label^="Jump to"]')?.textContent;
	native.observe({ user_id: 'maya-id', login: 'maya', display_name: '마야', color: '#9c63dc' });
	await flush();
	require(rows().length === count, 'Background metadata added a timeline row');
	require(document.querySelector('[aria-label^="Jump to"]')?.textContent === beforeUnread, 'Metadata changed unread count');
	require(mentions().every((button) => button.textContent === '@MaYa' && getComputedStyle(button).color === 'rgb(156, 99, 220)'), 'Observed colors did not enrich typed mentions');
	require(authors().every((button) => getComputedStyle(button).color === 'rgb(68, 136, 187)'), 'Metadata changed original author colors');
	Object.assign(native.settings.obj.chat, { use_display_names_in_mentions: true, bold_mentions: true });
	await native.settings.sync();
	await flush();
	require(mentions().every((button) => button.textContent === '@마야 (maya)' && getComputedStyle(button).fontWeight === '700'), 'Mention settings did not apply');
	require(gap() < 1, 'Name formatting lost bottom pinning');
	viewport.dispatchEvent(new WheelEvent('wheel', { deltaY: -500, bubbles: true }));
	viewport.scrollTop = viewport.scrollHeight / 2;
	await settlePause();
	const box = viewport.getBoundingClientRect();
	const anchor = rows().find((row) => row.getBoundingClientRect().bottom > box.top);
	const top = anchor.getBoundingClientRect().top;
	native.observe({ user_id: 'maya-id', login: 'maya', display_name: '메타데이터로변경된표시이름', color: '#9c63dc' });
	await flush();
	require(Math.abs(anchor.getBoundingClientRect().top - top) < 1, 'Metadata reflow moved the paused anchor');
	Object.assign(native.settings.obj.chat, { show_login_for_different_display_name: false, bold_mentions: false });
	await native.settings.sync();
	await flush();
	require(authors()[0].textContent === '작성자', 'Author setting did not update');
	require(mentions()[0].textContent === '@메타데이터로변경된표시이름', 'Mention setting did not follow name format');
	native.system('usernames', {
		segments: [
			{ type: 'user', user_id: 'maya-id', login: 'maya', display_name: 'maya' },
			{ type: 'text', text: ' was mentioned; plain @other remains text.' }
		]
	});
	document.querySelector('button[aria-label^="Jump to"]')?.click();
	viewport.scrollTop = viewport.scrollHeight;
	await flush();
	const system = await waitFor(() => viewport.querySelector('[data-chat-system-message]'));
	require(system, 'System notice did not mount');
	require(system.querySelectorAll('button').length === 1, 'System text was scanned for mentions');
	require(system.querySelector('button').textContent === '메타데이터로변경된표시이름', 'System name did not use cached metadata');
	native.custom('usernames', {
		chatter_user_id: 'writer',
		chatter_user_login: 'writer',
		chatter_user_name: '작성자',
		text: 'A live translated message',
		fragments: [{ Text: { index: 0, text: 'A live translated message' } }]
	});
	await waitFor(() => rows().some((row) => row.textContent.includes('A live translated message')));
	native.translate('usernames', 'Plain translated @MaYa');
	await waitFor(() => rows().findLast((row) => row.querySelector('[data-chat-translation]')));
	await new Promise((resolve) => setTimeout(resolve, 60));
	await flush();
	const translatedRow = rows().findLast((row) => row.querySelector('[data-chat-translation]'));
	require(translatedRow.querySelector('[data-chat-translation] button') === null, 'Translation rendered an interactive spacer or mention');
	const author = translatedRow.querySelector('[data-chat-username="author"]');
	const spacer = translatedRow.querySelector('[data-chat-translation] [aria-hidden="true"] .font-bold');
	const authorSpacerWidth = spacer.getBoundingClientRect().width;
	require(Math.abs(author.getBoundingClientRect().width - spacer.getBoundingClientRect().width) < 1, 'Translation author spacer has a different width');
	native.observe({ user_id: 'writer', login: 'writer', display_name: '새작성자표시이름', color: '#22aa66' });
	await flush();
	require(author.textContent === '새작성자표시이름' && getComputedStyle(author).color === 'rgb(34, 170, 102)', 'Author username did not update reactively from user_directory');
	require(Math.abs(author.getBoundingClientRect().width - spacer.getBoundingClientRect().width) < 1, 'Translation author spacer fell out of lockstep after live author rename');
	require(spacer.getBoundingClientRect().width > authorSpacerWidth, 'Translation author spacer did not grow on longer author display name');
	native.reset();
	await flush();
	require(mentions()[0].textContent === '@메타데이터로변경된표시이름', 'Reset lost cached metadata');
	await native.go(null);
	await flush();
	await native.go('usernames');
	await flush();
	viewport = document.querySelector('[aria-label="Chat messages"]');
	require(
		await waitFor(
			() =>
				mentions().length >= 20 &&
				rows().at(-1)?.textContent.includes('A live translated message')
		),
		'Channel return lost mentions'
	);
	const lastMention = mentions().at(-1);
	const selection = window.getSelection();
	const range = document.createRange();
	range.selectNodeContents(lastMention);
	selection.removeAllRanges();
	selection.addRange(range);
	require(selection.toString() === lastMention.textContent, 'Username text cannot be selected');
	selection.removeAllRanges();
	lastMention.focus();
	window.usernameActivations = 0;
	document.addEventListener('click', (event) => {
		if (event.target.closest?.('[data-chat-username]')) window.usernameActivations++;
	});
	require(viewport.scrollWidth <= viewport.clientWidth, 'Username rendering overflowed the chat viewport');
	return { mentions: mentions().length, authorSpacerWidth, pausedAnchorStable: true };
}`;

function assertAlternating(rows: RowSnapshot[]) {
	assert(rows.length > 1, 'Expected multiple message rows');
	assert.equal(
		new Set(rows.map((row) => row.background)).size,
		2,
		'Expected two painted backgrounds'
	);
	for (let i = 1; i < rows.length; i++) {
		assert.notEqual(
			rows[i].background,
			rows[i - 1].background,
			'Adjacent messages must have different backgrounds'
		);
	}
}

function assertStable(before: RowSnapshot[], after: RowSnapshot[]) {
	const previous = new Map(before.map((row) => [row.index, row]));
	let shared = 0;
	for (const row of after) {
		const old = previous.get(row.index);
		if (!old) continue;
		shared++;
		assert.equal(row.shade, old.shade, 'Retained messages must keep their shade');
		assert.equal(
			row.background,
			old.background,
			'Retained messages must keep their painted background'
		);
	}
	assert(shared > 0, 'Expected retained messages for stability comparison');
}

test('Twitch emote tooltips show scope only when available', async ({ app }) => {
	const cases = [
		{ name: 'OwnerUnavailable', scope: '', label: 'Twitch' },
		{ name: 'OwnerResolved', scope: 'Emote Owner', label: 'Twitch · Emote Owner' },
		{ name: 'GlobalEmote', scope: 'Global', label: 'Twitch · Global' }
	];

	await app.page.goto('/app/chat/twitch/rooma?harness=chat-engine', {
		waitUntil: 'domcontentloaded'
	});
	await app.waitFor("document.querySelectorAll('[data-chat-message-index]').length === 3");
	await app.evaluate(`(() => {
		for (const { name, scope } of ${JSON.stringify(cases)}) {
			chatNative.custom('rooma', {
				text: name,
				fragments: [{ Emote: { index: 0, emote: {
					id: name,
					name,
					tier: '',
					emote_type: '',
					emote_set_id: '0',
					format: ['static'],
					scale: ['1.0'],
					theme_mode: ['dark'],
					url: '/favicon-32x32.png',
					provider: 'Twitch',
					scope
				} } }]
			});
		}
	})()`);

	for (const { name, label } of cases) {
		await app.page.getByRole('img', { name, exact: true }).hover();
		await expect(app.page.locator('[data-tooltip-content]:visible p').nth(1)).toHaveText(label);
	}
});

test('shared chat tooltip host handles badge/emote hover, hoverable content, keyboard focus, and trim cleanup without per-item bits-ui triggers', async ({
	app
}) => {
	await app.page.goto('/app/chat/twitch/rooma?harness=chat-engine', {
		waitUntil: 'domcontentloaded'
	});
	await app.waitFor("document.querySelectorAll('[data-chat-message-index]').length === 3");
	await app.evaluate(`(() => {
		chatNative.custom('rooma', {
			text: 'Kappa',
			badges: [{
				set_id: 'subscriber',
				id: '12',
				info: '12',
				badge: {
					set_id: 'subscriber',
					id: '12',
					image_url_1x: '/favicon-32x32.png',
					image_url_2x: '/favicon-32x32.png',
					image_url_4x: '/favicon-32x32.png',
					title: '1-Year Subscriber',
					description: 'Subscribed for 12 months'
				}
			}],
			fragments: [{ Emote: { index: 0, emote: {
				id: 'kappa-1',
				name: 'Kappa',
				tier: '1000',
				emote_type: '',
				emote_set_id: '0',
				format: ['static'],
				scale: ['1.0'],
				theme_mode: ['dark'],
				url: '/favicon-32x32.png',
				provider: 'Twitch',
				scope: 'Global'
			} } }]
		});
	})()`);

	await app.waitFor("document.querySelectorAll('[data-chat-tooltip-trigger]').length >= 2");
	assert.equal(
		await app.evaluate(
			"document.querySelectorAll('[data-chat-timeline] [data-tooltip-trigger]').length"
		),
		0,
		'chat timeline badges and emotes must not mount per-item bits-ui tooltip triggers'
	);

	// Hover badge -> opens badge tooltip with hoverable content preserved.
	const badgeImg = app.page.getByRole('img', { name: 'Subscribed for 12 months', exact: true });
	await badgeImg.hover();
	const tooltip = app.page.locator('[data-tooltip-content]:visible');
	await expect(tooltip).toContainText('1-Year Subscriber');
	await expect(tooltip).toContainText('Months subscribed: 12');

	// Moving pointer onto tooltip popup keeps it open.
	const tooltipBox = await tooltip.boundingBox();
	assert(tooltipBox, 'Expected visible tooltip bounding box');
	await app.page.mouse.move(
		tooltipBox.x + tooltipBox.width / 2,
		tooltipBox.y + tooltipBox.height / 2
	);
	await app.page.waitForTimeout(250);
	await expect(tooltip).toBeVisible();

	// Moving away closes it.
	await app.page.mouse.move(5, 5);
	await expect(tooltip).toHaveCount(0);

	// Keyboard focus opens immediately, wires aria-describedby, and Escape closes it.
	const badgeButton = app.page.locator(
		'[data-chat-timeline] button[data-chat-tooltip-trigger]:has(img[alt="Subscribed for 12 months"])'
	);
	await badgeButton.focus();
	await expect(tooltip).toContainText('1-Year Subscriber');
	const describedBy = await badgeButton.getAttribute('aria-describedby');
	const tooltipId = await tooltip.getAttribute('id');
	assert(describedBy && describedBy === tooltipId, 'Active trigger must link aria-describedby');
	await app.page.keyboard.press('Escape');
	await expect(tooltip).toHaveCount(0);
	assert.equal(await badgeButton.getAttribute('aria-describedby'), null);

	// Trimming / resetting the room while an emote tooltip is open closes it cleanly.
	await app.page.getByRole('img', { name: 'Kappa', exact: true }).hover();
	await expect(tooltip).toContainText('Kappa');
	await app.evaluate("chatNative.seed('rooma', 0); chatNative.reset();");
	await expect(tooltip).toHaveCount(0);
});

test('virtualized channel switches keep DOM bounded across 2,500-message backlogs and scroll smoothly', async ({
	app
}) => {
	await app.viewport(973, 641);
	await app.page.goto('/app/chat/twitch/rooma?harness=chat-engine', {
		waitUntil: 'domcontentloaded'
	});
	await app.waitFor("document.querySelectorAll('[data-chat-message-index]').length === 3");
	await app.evaluate(`(() => {
		chatNative.settings.obj.chat.message_limit = 2501;
		chatNative.settings.sync();
		chatNative.seed('backlog', 2500);
		chatNative.go('backlog');
	})()`);
	await app.waitFor("document.body.textContent.includes('backlog-original-2499')");

	const initialBacklog = await app.evaluate<{ count: number; gap: number }>(`(() => {
		const viewport = document.querySelector('[aria-label="Chat messages"]');
		return {
			count: viewport.querySelectorAll('[data-chat-message-index]').length,
			gap: Math.abs(viewport.scrollHeight - viewport.clientHeight - viewport.scrollTop)
		};
	})()`);
	assert(
		initialBacklog.count > 20 && initialBacklog.count < 160,
		`Expected bounded virtualized DOM count: ${initialBacklog.count}`
	);
	assert(
		initialBacklog.gap <= 1,
		`Expected bottom pin on initial backlog open: ${initialBacklog.gap}`
	);

	await app.evaluate(`(() => {
		chatNative.push('backlog', 'live-during-history-render');
		chatNative.go('roomb');
	})()`);
	await app.waitFor("document.body.textContent.includes('roomb-history-3')");
	assert.equal(
		await app.evaluate("document.body.textContent.includes('backlog-original-2499')"),
		false
	);

	await app.evaluate("chatNative.go('backlog')");
	await app.waitFor("document.body.textContent.includes('live-during-history-render')");

	const scrolledToTop = await app.evaluate<{
		midAnchorMovement: number;
		topCount: number;
		first: string;
	}>(`(async () => {
		const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
		const settle = async () => {
			for (let i = 0; i < 2; i++) await new Promise(requestAnimationFrame);
			await wait(0);
			for (let i = 0; i < 2; i++) await new Promise(requestAnimationFrame);
		};
		const viewport = document.querySelector('[aria-label="Chat messages"]');
		viewport.dispatchEvent(new WheelEvent('wheel', { deltaY: -500, bubbles: true }));
		viewport.scrollTop = Math.floor(viewport.scrollHeight / 2);
		viewport.dispatchEvent(new Event('scroll'));
		await settle();
		const box = viewport.getBoundingClientRect();
		const midRows = [...viewport.querySelectorAll('[data-chat-message-index]')];
		const anchor = midRows.find((row) => row.getBoundingClientRect().bottom > box.top);
		const anchorTop = anchor.getBoundingClientRect().top;
		await wait(300);
		await settle();
		const midAnchorMovement = Math.abs(anchor.getBoundingClientRect().top - anchorTop);

		viewport.scrollTop = 0;
		viewport.dispatchEvent(new Event('scroll'));
		await settle();
		const topRows = [...viewport.querySelectorAll('[data-chat-message-index]')];
		return {
			midAnchorMovement,
			topCount: topRows.length,
			first: topRows[0]?.textContent ?? ''
		};
	})()`);
	assert(
		scrolledToTop.midAnchorMovement <= 1,
		`Mid-backlog anchor moved: ${scrolledToTop.midAnchorMovement}`
	);
	assert(
		scrolledToTop.topCount > 20 && scrolledToTop.topCount < 160,
		`Expected bounded DOM at top: ${scrolledToTop.topCount}`
	);
	assert(
		scrolledToTop.first.includes('backlog-original-0'),
		`Expected oldest message at top: ${scrolledToTop.first}`
	);

	await app.page.getByRole('button', { name: 'Jump to more messages below' }).click();
	const complete = await app.evaluate<{
		count: number;
		last: string;
		inOrder: boolean;
		bottom: number;
	}>(`(() => {
		const viewport = document.querySelector('[aria-label="Chat messages"]');
		const rows = [...viewport.querySelectorAll('[data-chat-message-index]')];
		return {
			count: rows.length,
			last: rows.at(-1).textContent,
			inOrder: rows.every((row, i) => i === 0 ||
				Number(row.dataset.chatMessageIndex) === Number(rows[i - 1].dataset.chatMessageIndex) + 1),
			bottom: viewport.scrollHeight - viewport.clientHeight - viewport.scrollTop
		};
	})()`);
	assert(
		complete.count > 20 && complete.count < 160,
		`Expected bounded DOM after jump: ${complete.count}`
	);
	assert(complete.last.includes('live-during-history-render'));
	assert(complete.inOrder, 'Mounted rows must appear once, in order');
	assert(complete.bottom <= 1);
});

for (const width of [1200, 375] as const) {
	for (const theme of ['dark', 'light'] as const) {
		test(`chat engine feeds, system notices, and usernames (${width}px, ${theme})`, async ({
			app
		}) => {
			const { cdp, evaluate, waitFor } = app;
			const send = cdp as (method: string, params?: Record<string, unknown>) => Promise<unknown>;
			const readRows = () =>
				evaluate<
					RowSnapshot[]
				>(`Array.from(document.querySelectorAll('[data-chat-message-index]')).map(row => ({
					index: row.dataset.chatMessageIndex,
					background: getComputedStyle(row).backgroundColor,
					shade: row.classList.contains('bg-content-primary') ? 'primary' : row.classList.contains('bg-content-secondary') ? 'secondary' : null
				}))`);

			await app.viewport(width, 800);
			await app.page.goto('/app/chat/twitch/rooma?harness=chat-engine', {
				waitUntil: 'domcontentloaded'
			});
			await waitFor("document.querySelectorAll('[data-chat-message-index]').length === 3");
			await evaluate(
				`chatNative.settings.obj.appearance.theme = '${theme}'; chatNative.settings.sync()`
			);
			await waitFor(`document.documentElement.classList.contains('${theme}')`);

			const openingRows = await readRows();
			assertAlternating(openingRows);
			assert.equal(openingRows[0].shade, 'primary');
			assert.equal(
				await evaluate("document.querySelectorAll('[data-chat-history-divider]').length"),
				1
			);

			await evaluate(
				"chatNative.push('roomb','hidden-background'); chatNative.push('rooma','visible-new')"
			);
			await waitFor("document.querySelectorAll('[data-chat-message-index]').length === 4");
			assert.equal(
				await evaluate("document.body.textContent.includes('hidden-background')"),
				false
			);
			assert.equal(
				await evaluate(
					"document.querySelector('[data-chat-history-divider]').nextElementSibling.textContent.includes('visible-new')"
				),
				true
			);
			await waitFor('chatNative.acknowledgements.length > 0');
			assertStable(openingRows, await readRows());
			assertAlternating(await readRows());

			const beforeTranslation = await readRows();
			await evaluate(
				"chatNative.translate('rooma','translated-live'); chatNative.push('rooma','after-translation')"
			);
			await waitFor(
				"document.querySelectorAll('[data-chat-message-index]').length === 5 && document.body.textContent.includes('translated-live')"
			);
			for (const layout of ['language_tag', 'message_text', 'timestamp_end', 'connector']) {
				await evaluate(
					`chatNative.settings.obj.translation.layout = '${layout}'; chatNative.settings.sync()`
				);
				await waitFor("document.body.textContent.includes('translated-live')");
				assert.equal(await evaluate("document.body.textContent.includes('visible-new')"), true);
				assert.equal(
					await evaluate("!!document.querySelector('[data-translation-connector]')"),
					layout === 'connector'
				);
				assertStable(beforeTranslation, await readRows());
			}

			const liveRows = await readRows();
			assertStable(beforeTranslation, liveRows);
			assertAlternating(liveRows);

			await evaluate(
				'chatNative.settings.obj.chat.show_history_divider = false; chatNative.settings.sync()'
			);
			await waitFor("document.querySelectorAll('[data-chat-history-divider]').length === 0");
			await evaluate(
				'chatNative.settings.obj.chat.show_history_divider = true; chatNative.settings.sync(); chatNative.reset()'
			);
			await waitFor("document.querySelectorAll('[data-chat-history-divider]').length === 1");
			assert.equal(
				await evaluate(
					"document.querySelector('[data-chat-history-divider]').nextElementSibling.textContent.includes('visible-new')"
				),
				true
			);
			assertStable(liveRows, await readRows());
			assertAlternating(await readRows());

			await evaluate(
				'chatNative.settings.obj.chat.alternate_backgrounds = false; chatNative.settings.sync()'
			);
			await waitFor(
				"Array.from(document.querySelectorAll('[data-chat-message-index]')).every(row => !row.classList.contains('bg-content-primary') && !row.classList.contains('bg-content-secondary'))"
			);
			await evaluate(
				'chatNative.settings.obj.chat.alternate_backgrounds = true; chatNative.settings.sync()'
			);
			await waitFor("!!document.querySelector('[data-chat-message-index].bg-content-primary')");
			assertStable(liveRows, await readRows());
			assertAlternating(await readRows());

			await evaluate("chatNative.go('roomb')");
			await waitFor("document.body.textContent.includes('hidden-background')");
			assert.equal(await evaluate('chatNative.feeds.size'), 1);
			assert.equal(await evaluate('chatNative.metadataRequests'), 0);

			await evaluate('chatNative.go(null)');
			await waitFor("!!document.querySelector('[data-home-fixture]')");
			assert.equal(await evaluate('chatNative.feeds.size'), 0);
			if (width < 768) {
				await evaluate('document.querySelector(\'[data-sidebar="trigger"]\').click()');
				await waitFor("!!document.querySelector('[data-account-menu-trigger]')");
			}
			await evaluate("document.querySelector('[data-account-menu-trigger]').click()");
			await waitFor(
				`Array.from(document.querySelectorAll('[role="menuitem"]')).some(item => item.textContent.trim() === 'Settings')`
			);
			await evaluate(
				`Array.from(document.querySelectorAll('[role="menuitem"]')).find(item => item.textContent.trim() === 'Settings').click()`
			);
			await waitFor(
				`!!document.querySelector('[data-content-overlay][data-overlay-state="open"]') && !!document.querySelector('[data-settings-page]')`
			);
			await evaluate(`document.querySelector('[aria-controls="settings-more-chat"]').click()`);
			await waitFor("document.body.textContent.includes('2 joined')");

			await evaluate("chatNative.push('rooma','while-settings'); chatNative.go('rooma')");
			await waitFor(
				"!document.querySelector('[data-content-overlay]') && document.body.textContent.includes('while-settings')"
			);
			assert.equal(
				await evaluate("document.querySelector('[data-chat-history-divider]').nextElementSibling"),
				null
			);

			await evaluate("chatNative.delays.roomb = 150; chatNative.go('roomb')");
			await delay(10);
			await evaluate("chatNative.go('rooma')");
			await delay(200);
			assert.equal(await evaluate('chatNative.feeds.size'), 1);
			assert.equal(await evaluate("document.body.textContent.includes('while-settings')"), true);

			let beforeTrim = await readRows();
			assertStable(liveRows, beforeTrim);
			assertAlternating(beforeTrim);
			for (const limit of [5, 3, 1]) {
				await evaluate(
					`chatNative.settings.obj.chat.message_limit = ${limit}; chatNative.settings.obj.chat.message_gc_interval_ms = 10; chatNative.settings.sync()`
				);
				await waitFor(`document.querySelectorAll('[data-chat-message-index]').length === ${limit}`);
				const trimmed = await readRows();
				assertStable(beforeTrim, trimmed);
				if (limit > 1) assertAlternating(trimmed);
				await evaluate('chatNative.reset()');
				await delay(50);
				assert.deepEqual(await readRows(), trimmed);
				await evaluate("chatNative.go('roomb')");
				await waitFor("document.body.textContent.includes('hidden-background')");
				await evaluate("chatNative.go('rooma')");
				await waitFor("document.body.textContent.includes('while-settings')");
				assert.deepEqual(await readRows(), trimmed);
				beforeTrim = trimmed;
			}

			await evaluate(
				"chatNative.translate('roomb','background-translation'); chatNative.push('rooma','limit-one-new')"
			);
			await waitFor(
				"document.querySelectorAll('[data-chat-message-index]').length === 1 && document.body.textContent.includes('limit-one-new')"
			);
			assert.notEqual((await readRows())[0].shade, beforeTrim[0].shade);

			await evaluate(
				"chatNative.resolutionErrors.unknown = 'channel not found'; chatNative.go('unknown')"
			);
			await waitFor("document.body.textContent.includes('channel not found')");
			assert.equal(await evaluate('chatNative.feeds.size'), 0);
			assert.equal(
				await evaluate("document.querySelectorAll('[data-chat-input-error]').length"),
				1
			);

			await evaluate("chatNative.roomFailures.rooma = '403 Forbidden'; chatNative.go('rooma')");
			await waitFor("document.body.textContent.includes('403 Forbidden')");
			assert.equal(await evaluate('chatNative.feeds.size'), 1);
			await evaluate('chatNative.go(null)');
			await waitFor("!!document.querySelector('[data-home-fixture]')");
			await evaluate("chatNative.go('rooma')");
			await waitFor("document.body.textContent.includes('403 Forbidden')");
			assert.equal(
				await evaluate("document.querySelectorAll('[data-chat-input-error]').length"),
				1
			);

			await evaluate(`(${checkSystemMessagesSource})()`);
			for (const centered of [false, true]) {
				for (const background of [false, true]) {
					await evaluate(
						`Object.assign(chatNative.settings.obj.chat, { center_system_messages: ${centered}, show_system_message_background: ${background} }); chatNative.settings.sync()`
					);
					await waitFor(
						`getComputedStyle(document.querySelector('[data-chat-system-message]')).textAlign === '${centered ? 'center' : 'start'}' && (getComputedStyle(document.querySelector('[data-chat-system-message]')).backgroundColor !== 'rgba(0, 0, 0, 0)') === ${background}`
					);
				}
			}

			await evaluate(`(${checkUsernamesSource})()`);
			for (const [key, code, keyCode] of [
				['Enter', 'Enter', 13],
				[' ', 'Space', 32]
			] as const) {
				await send('Input.dispatchKeyEvent', {
					type: 'rawKeyDown',
					key,
					code,
					windowsVirtualKeyCode: keyCode
				});
				await send('Input.dispatchKeyEvent', {
					type: 'char',
					text: keyCode === 13 ? '\r' : ' ',
					key,
					code,
					windowsVirtualKeyCode: keyCode
				});
				await send('Input.dispatchKeyEvent', {
					type: 'keyUp',
					key,
					code,
					windowsVirtualKeyCode: keyCode
				});
			}
			assert.equal(await evaluate('window.usernameActivations'), 2);
			assert.equal(await evaluate('!!document.querySelector("[role=dialog]")'), false);
			await evaluate('document.activeElement.click()');
			assert.equal(await evaluate('window.usernameActivations'), 3);

			const mentionCards = await evaluate<
				{ user_id: string; login: string; channel_login: string }[]
			>('window.chatNative.cardRequests');
			assert.equal(
				mentionCards.length,
				3,
				'mouse, Enter and Space each open the mentioned user card'
			);
			assert(
				mentionCards.every(
					(target) =>
						target.user_id === 'maya-id' &&
						target.login === 'maya' &&
						target.channel_login === 'usernames'
				)
			);

			await evaluate(
				`document.querySelector('[data-chat-username="author"]').click(); document.querySelector('[data-chat-username="system"]').click();`
			);
			const allCards = await evaluate<
				{ channel_id: string; anchor: { x: number; width: number } }[]
			>('window.chatNative.cardRequests');
			assert.equal(allCards.length, 5, 'author and system references also open user cards');
			assert(
				allCards.every(
					(target) =>
						target.channel_id === 'usernames' &&
						Number.isFinite(target.anchor.x) &&
						target.anchor.width > 0
				)
			);
			assert.equal(await evaluate('location.pathname'), '/app/chat/twitch/usernames');
		});
	}
}

for (const width of [1200, 375] as const) {
	for (const scale of [1, 1.25] as const) {
		for (const layout of ['language_tag', 'message_text', 'timestamp_end', 'connector'] as const) {
			test(`historical translation backlog (${width}px, DPR ${scale}, ${layout})`, async ({
				browser
			}) => {
				const context = await browser.newContext({
					viewport: { width, height: 800 },
					deviceScaleFactor: scale
				});
				const page = await context.newPage();
				const errors: string[] = [];
				page.on('pageerror', (error) => errors.push(error.message));
				const evaluate = <T = unknown>(expression: string) =>
					page.evaluate(expression) as Promise<T>;
				const waitFor = (expression: string) => waitForExpression(page, expression, 15000);

				try {
					await page.goto(`${capturedBaseURL()}/app/chat/twitch/rooma?harness=chat-engine`, {
						waitUntil: 'domcontentloaded'
					});
					await waitFor("document.querySelectorAll('[data-chat-message-index]').length === 3");
					await evaluate('chatNative.go(null)');
					await waitFor('chatNative.feeds.size === 0');
					await evaluate(
						`chatNative.settings.obj.chat.message_limit = 1000; chatNative.settings.obj.translation.layout = '${layout}'; chatNative.settings.sync(); chatNative.seed('backlog', 500, true); chatNative.go('backlog')`
					);
					await waitFor("document.body.textContent.includes('backlog-original-499')");
					await evaluate(`(${checkHistoricalTranslationsSource})()`);
					await evaluate(
						'chatNative.settings.obj.chat.message_limit = 1; chatNative.settings.sync(); chatNative.reset()'
					);
					await waitFor("document.querySelectorAll('[data-chat-message-index]').length === 1");
					assert.deepEqual(errors, [], 'No uncaught frontend exceptions');
				} finally {
					await context.close();
				}
			});
		}
	}
}

for (const scale of [1, 1.25] as const) {
	test(`virtualized badged timelines preserve subpixel row alignment across trims (DPR ${scale})`, async ({
		browser
	}) => {
		const context = await browser.newContext({
			viewport: { width: 996, height: 665 },
			deviceScaleFactor: scale
		});
		const page = await context.newPage();
		const errors: string[] = [];
		page.on('pageerror', (error) => errors.push(error.message));
		const evaluate = <T = unknown>(expression: string) => page.evaluate(expression) as Promise<T>;
		const waitFor = <T = unknown>(expression: string) =>
			waitForExpression<T>(page, expression, 15000);

		try {
			await page.goto(`${capturedBaseURL()}/app/chat/twitch/rooma?harness=chat-engine`, {
				waitUntil: 'domcontentloaded'
			});
			await waitFor("document.querySelectorAll('[data-chat-message-index]').length === 3");
			await evaluate(`(() => {
				chatNative.settings.obj.chat.message_limit = 350;
				chatNative.settings.obj.chat.batch_live_messages = false;
				chatNative.settings.obj.chat.message_gc_interval_ms = 10;
				chatNative.settings.sync();
				const badgeSvg =
					'data:image/svg+xml;utf8,' +
					encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20"><rect width="20" height="20" fill="#9146ff"/></svg>');
				const badge = {
					set_id: 'subscriber',
					id: '0',
					info: '',
					badge: {
						set_id: 'subscriber',
						id: '0',
						image_url_1x: badgeSvg,
						image_url_2x: badgeSvg,
						image_url_4x: badgeSvg,
						title: 'Subscriber',
						description: 'Subscriber'
					}
				};
				chatNative.seed('badged', 0);
				for (let i = 0; i < 350; i++) {
					chatNative.custom('badged', {
						text: 'badged-message-' + i,
						fragments: [{ Text: { index: 0, text: 'badged-message-' + i } }],
						badges: i % 5 === 0 ? [] : [badge]
					});
				}
				window.__testBadge = badge;
				chatNative.go('badged');
			})()`);
			await waitFor("document.body.textContent.includes('badged-message-349')");

			const result = await evaluate<{
				mountedCount: number;
				pinnedSamples: number;
				maxPinnedMovement: number;
				maxPinnedDeviceTopShift: number;
				maxPinnedDeviceHeightFlip: number;
				maxGap: number;
				maxSpacerHeight: number;
				badgeMinWidths: string[];
			}>(`(async () => {
				const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
				const settle = async () => {
					for (let i = 0; i < 2; i++) await new Promise(requestAnimationFrame);
					await wait(0);
					for (let i = 0; i < 2; i++) await new Promise(requestAnimationFrame);
				};
				await document.fonts.ready;
				await settle();
				const dpr = window.devicePixelRatio;
				const viewport = document.querySelector('[aria-label="Chat messages"]');
				const spacer = viewport.querySelector('[data-chat-virtual-top-spacer]');
				const initialRows = [...viewport.querySelectorAll('[data-chat-message-index]')];
				const box = viewport.getBoundingClientRect();
				const visible = initialRows.filter((row) => {
					const rect = row.getBoundingClientRect();
					return rect.bottom > box.top && rect.top < box.bottom;
				});
				const tracked = visible.slice(0, -1);
				const baselineTop = tracked.map((row) => row.getBoundingClientRect().top);
				const baselineHeight = tracked.map((row) => row.getBoundingClientRect().height);
				let pinnedSamples = 0;
				let maxPinnedMovement = 0;
				let maxPinnedDeviceTopShift = 0;
				let maxPinnedDeviceHeightFlip = 0;
				let maxGap = 0;
				let maxSpacerHeight = spacer ? spacer.getBoundingClientRect().height : 0;

				// Scroll up slightly so trims from index 0 occur above our pinned anchor without shifting visible rows.
				viewport.dispatchEvent(new WheelEvent('wheel', { deltaY: -200, bubbles: true }));
				viewport.scrollTop -= 20;
				viewport.dispatchEvent(new Event('scroll'));
				await wait(300);
				await settle();
				const pausedBaselineTop = tracked.map((row) => row.getBoundingClientRect().top);
				const pausedBaselineHeight = tracked.map((row) => row.getBoundingClientRect().height);

				chatNative.settings.obj.chat.pause_message_gc_while_paused = false;
				chatNative.settings.sync();
				for (let i = 350; i < 365; i++) {
					chatNative.custom('badged', {
						text: 'badged-message-' + i,
						fragments: [{ Text: { index: 0, text: 'badged-message-' + i } }],
						badges: i % 5 === 0 ? [] : [window.__testBadge]
					});
					await wait(25);
					await settle();
					if (spacer) maxSpacerHeight = Math.max(maxSpacerHeight, spacer.getBoundingClientRect().height);
					for (let j = 0; j < tracked.length; j++) {
						const rect = tracked[j].getBoundingClientRect();
						maxPinnedMovement = Math.max(maxPinnedMovement, Math.abs(rect.top - pausedBaselineTop[j]));
						maxPinnedDeviceTopShift = Math.max(
							maxPinnedDeviceTopShift,
							Math.abs(Math.round(rect.top * dpr) - Math.round(pausedBaselineTop[j] * dpr))
						);
						maxPinnedDeviceHeightFlip = Math.max(
							maxPinnedDeviceHeightFlip,
							Math.abs(Math.round(rect.height * dpr) - Math.round(pausedBaselineHeight[j] * dpr))
						);
					}
					pinnedSamples++;
				}

				const jump = document.querySelector('button[aria-label^="Jump to"]');
				if (jump) jump.click();
				await settle();
				maxGap = Math.abs(viewport.scrollHeight - viewport.clientHeight - viewport.scrollTop);
				return {
					mountedCount: viewport.querySelectorAll('[data-chat-message-index]').length,
					pinnedSamples,
					maxPinnedMovement,
					maxPinnedDeviceTopShift,
					maxPinnedDeviceHeightFlip,
					maxGap,
					maxSpacerHeight,
					badgeMinWidths: [...viewport.querySelectorAll('img[alt="Subscriber"]')]
						.slice(0, 5)
						.map((img) => img.style.minWidth)
				};
			})()`);

			assert(
				result.mountedCount > 20 && result.mountedCount < 160,
				`Expected bounded virtualized rows: ${result.mountedCount}`
			);
			assert(result.pinnedSamples > 0, 'Expected samples across virtualized trims');
			assert(
				result.maxSpacerHeight > 0,
				`Expected non-zero virtual top spacer: ${JSON.stringify(result)}`
			);
			assert(
				result.maxPinnedMovement < 0.05,
				`Virtualized trims drifted visible rows: ${JSON.stringify(result)}`
			);
			assert.equal(
				result.maxPinnedDeviceTopShift,
				0,
				`Virtualized trims shifted device-pixel row tops: ${JSON.stringify(result)}`
			);
			assert.equal(
				result.maxPinnedDeviceHeightFlip,
				0,
				`Virtualized trims flipped quantized row heights: ${JSON.stringify(result)}`
			);
			assert(result.maxGap < 1, `Jump to bottom lost bottom pin: ${result.maxGap}`);
			assert(
				result.badgeMinWidths.every((width) => width === '20px'),
				`Expected badge min-width reservation: ${JSON.stringify(result.badgeMinWidths)}`
			);
			assert.deepEqual(errors, [], 'No uncaught frontend exceptions');
		} finally {
			await context.close();
		}
	});
}

test('mention highlight renders full-bleed tint across dark/light themes and toggles live', async ({
	browser
}) => {
	const context = await browser.newContext({ viewport: { width: 1200, height: 800 } });
	const page = await context.newPage();
	const errors: string[] = [];
	page.on('pageerror', (error) => errors.push(error.message));
	const evaluate = <T = unknown>(expression: string) => page.evaluate(expression) as Promise<T>;
	const waitFor = (expression: string) => waitForExpression(page, expression, 10000);

	try {
		await page.goto(`${capturedBaseURL()}/app/chat/twitch/rooma?harness=chat-engine`, {
			waitUntil: 'domcontentloaded'
		});
		await waitFor("document.querySelectorAll('[data-chat-message-index]').length === 3");

		await evaluate(`chatNative.custom('rooma', {
			text: 'hey @viewer check this out',
			fragments: [{ Text: { index: 0, text: 'hey @viewer check this out' } }],
			mentions_current_user: true
		})`);
		await waitFor('!!document.querySelector(\'[data-chat-mention-highlight="true"]\')');

		for (const theme of ['dark', 'light'] as const) {
			await evaluate(
				`document.documentElement.classList.toggle('dark', ${theme === 'dark'}); document.documentElement.classList.toggle('light', ${theme === 'light'})`
			);
			const shades = await evaluate<{
				primary: string;
				secondary: string;
				mention: string;
				borderLeftWidth: string;
			}>(`(() => {
				const rows = [...document.querySelectorAll('[data-chat-message-index]')];
				return {
					primary: getComputedStyle(rows[0]).backgroundColor,
					secondary: getComputedStyle(rows[1]).backgroundColor,
					mention: getComputedStyle(rows[3]).backgroundColor,
					borderLeftWidth: getComputedStyle(rows[3]).borderLeftWidth
				};
			})()`);
			assert.notEqual(
				shades.mention,
				shades.primary,
				`Mention tint must differ from primary row in ${theme} theme`
			);
			assert.notEqual(
				shades.mention,
				shades.secondary,
				`Mention tint must differ from secondary row in ${theme} theme`
			);
			assert.notEqual(
				shades.mention,
				'rgba(0, 0, 0, 0)',
				`Mention tint must be visible in ${theme} theme`
			);
			assert.equal(shades.borderLeftWidth, '0px', 'Mention highlight should have no left bar');
		}

		// Disabling alternating backgrounds keeps the mention tint visible.
		await evaluate(
			'chatNative.settings.obj.chat.alternate_backgrounds = false; chatNative.settings.sync()'
		);
		await waitFor(
			"!document.querySelectorAll('[data-chat-message-index]')[0].classList.contains('bg-content-primary')"
		);
		const mentionBgWithoutStriping = await evaluate<string>(
			`getComputedStyle(document.querySelector('[data-chat-mention-highlight="true"]')).backgroundColor`
		);
		assert.notEqual(mentionBgWithoutStriping, 'rgba(0, 0, 0, 0)');

		// Toggling highlight_mentions off immediately clears the highlight on retained rows.
		await evaluate(
			'chatNative.settings.obj.chat.alternate_backgrounds = true; chatNative.settings.obj.chat.highlight_mentions = false; chatNative.settings.sync()'
		);
		await waitFor('!document.querySelector(\'[data-chat-mention-highlight="true"]\')');
		const reverted = await evaluate<boolean>(
			`document.querySelectorAll('[data-chat-message-index]')[3].classList.contains('bg-content-secondary')`
		);
		assert.equal(reverted, true, 'Disabling mention highlighting restores alternating row shade');

		// Toggling highlight_mentions back on restores the highlight immediately.
		await evaluate(
			'chatNative.settings.obj.chat.highlight_mentions = true; chatNative.settings.sync()'
		);
		await waitFor('!!document.querySelector(\'[data-chat-mention-highlight="true"]\')');

		assert.deepEqual(errors, [], 'No uncaught frontend exceptions');
	} finally {
		await context.close();
	}
});

test('live moderation updates virtualized timeline, preserves paused anchor across modes/toggles, and honors opt-in chat clear', async ({
	browser
}) => {
	const context = await browser.newContext({ viewport: { width: 1200, height: 800 } });
	const page = await context.newPage();
	const errors: string[] = [];
	page.on('pageerror', (error) => errors.push(error.message));
	const evaluate = <T = unknown>(expression: string) => page.evaluate(expression) as Promise<T>;
	const waitFor = (expression: string) => waitForExpression(page, expression, 10000);

	try {
		await page.goto(`${capturedBaseURL()}/app/chat/twitch/rooma?harness=chat-engine`, {
			waitUntil: 'domcontentloaded'
		});
		await waitFor("document.querySelectorAll('[data-chat-message-index]').length === 3");

		// Seed a virtualized room with 120 rows and open it.
		await evaluate(`(() => {
			chatNative.settings.obj.chat.batch_live_messages = false;
			chatNative.settings.obj.chat.deleted_message_display = 'muted';
			chatNative.settings.obj.chat.clear_chat_on_chat_cleared = false;
			return chatNative.settings.sync();
		})()`);
		await evaluate(`chatNative.seed('modroom', 120, false); chatNative.go('modroom');`);
		await waitFor("document.querySelectorAll('[data-chat-message-index]').length > 20");

		// Pause in the middle of history and pick an offscreen row above the viewport, the visible anchor, and a visible target below the anchor.
		const pausedAnchor = await evaluate<{
			index: string;
			top: number;
			aboveViewportId: string;
			visibleTargetId: string;
		}>(`(async () => {
			const viewport = document.querySelector('[data-chat-timeline]');
			viewport.dispatchEvent(new WheelEvent('wheel', { deltaY: -200, bubbles: true }));
			viewport.scrollTop = Math.floor(viewport.scrollHeight / 2);
			viewport.dispatchEvent(new Event('scroll'));
			await new Promise((r) => setTimeout(r, 320));
			for (let i = 0; i < 2; i++) await new Promise(requestAnimationFrame);
			const box = viewport.getBoundingClientRect();
			const rows = [...viewport.querySelectorAll('[data-chat-message-index]')];
			const aboveViewport = rows.filter((row) => row.getBoundingClientRect().bottom <= box.top);
			const visible = rows.filter(
				(row) =>
					row.getBoundingClientRect().top >= box.top &&
					row.getBoundingClientRect().bottom <= box.bottom
			);
			const anchor = visible[0];
			const visibleTarget = visible[2];
			return {
				index: anchor.dataset.chatMessageIndex,
				top: anchor.getBoundingClientRect().top,
				aboveViewportId: aboveViewport.at(-1).dataset.chatMessageIndex,
				visibleTargetId: visibleTarget.dataset.chatMessageIndex
			};
		})()`);

		// Delete both the offscreen row above the viewport and the visible row below the anchor in muted mode.
		await evaluate(`chatNative.moderate('modroom', {
			type: 'message_deleted',
			target: { user_id: 'user', login: 'user', display_name: 'User' },
			message_id: ${JSON.stringify(pausedAnchor.aboveViewportId)}
		})`);
		await evaluate(`chatNative.moderate('modroom', {
			type: 'message_deleted',
			target: { user_id: 'user', login: 'user', display_name: 'User' },
			message_id: ${JSON.stringify(pausedAnchor.visibleTargetId)}
		})`);
		await waitFor(
			`document.querySelector('[data-chat-message-index="${pausedAnchor.visibleTargetId}"]')?.getAttribute('data-chat-message-deleted') === 'true'`
		);

		// Live switch to marker mode and toggle Show / Hide on the visible deleted row.
		await evaluate(
			`chatNative.settings.obj.chat.deleted_message_display = 'marker'; chatNative.settings.sync()`
		);
		await waitFor(
			`!!document.querySelector('[data-chat-message-index="${pausedAnchor.visibleTargetId}"] [data-chat-deleted-marker]')`
		);
		await evaluate(
			`document.querySelector('[data-chat-message-index="${pausedAnchor.visibleTargetId}"] [data-chat-deleted-toggle]').click()`
		);
		await waitFor(
			`document.querySelector('[data-chat-message-index="${pausedAnchor.visibleTargetId}"]')?.getAttribute('data-chat-deleted-revealed') === 'true'`
		);
		await evaluate(
			`document.querySelector('[data-chat-message-index="${pausedAnchor.visibleTargetId}"] [data-chat-deleted-toggle]').click()`
		);
		await waitFor(
			`!!document.querySelector('[data-chat-message-index="${pausedAnchor.visibleTargetId}"] [data-chat-deleted-marker]')`
		);

		// Live switch to remove mode hides both deleted rows (including the one above the viewport) without drifting the paused anchor.
		await evaluate(
			`chatNative.settings.obj.chat.deleted_message_display = 'remove'; chatNative.settings.sync()`
		);
		await waitFor(
			`!document.querySelector('[data-chat-message-index="${pausedAnchor.visibleTargetId}"]')`
		);
		const anchorDrift = await evaluate<number>(`(async () => {
			for (let i = 0; i < 3; i++) await new Promise(requestAnimationFrame);
			const el = document.querySelector('[data-chat-message-index="${pausedAnchor.index}"]');
			return el ? Math.abs(el.getBoundingClientRect().top - ${pausedAnchor.top}) : 999;
		})()`);
		assert(anchorDrift < 2, `Paused anchor drifted after remove-mode moderation: ${anchorDrift}`);

		// Add a notice, verify ChatCleared is ignored while clear_chat_on_chat_cleared is false.
		await evaluate(
			`chatNative.system('modroom', { segments: [{ type: 'text', text: 'Existing notice' }] })`
		);
		await evaluate(`chatNative.moderate('modroom', { type: 'chat_cleared' })`);
		await evaluate(`new Promise((r) => setTimeout(r, 100))`);
		assert.equal(
			await evaluate(`document.querySelectorAll('[data-chat-message-index]').length > 10`),
			true,
			'ChatCleared must not clear history when opt-in is false'
		);

		// Enable clear_chat_on_chat_cleared: ChatCleared empties chat + notices and persists across channel return.
		await evaluate(
			`chatNative.settings.obj.chat.clear_chat_on_chat_cleared = true; chatNative.settings.sync()`
		);
		await evaluate(`chatNative.moderate('modroom', { type: 'chat_cleared' })`);
		await waitFor(`document.querySelectorAll('[data-chat-message-index]').length === 0`);

		await evaluate(`chatNative.go('rooma')`);
		await waitFor(`document.querySelectorAll('[data-chat-message-index]').length === 3`);
		await evaluate(`chatNative.go('modroom')`);
		await evaluate(`new Promise((r) => setTimeout(r, 100))`);
		assert.equal(
			await evaluate(`document.querySelectorAll('[data-chat-message-index]').length`),
			0,
			'Returning to a cleared channel must stay empty'
		);

		assert.deepEqual(errors, [], 'No uncaught frontend exceptions');
	} finally {
		await context.close();
	}
});
