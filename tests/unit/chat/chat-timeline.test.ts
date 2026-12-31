import { afterEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import type {
	ChatHistoryPage,
	ChatTimelineEntry,
	FeedFrame,
	HistoryCursor
} from '#lib/bindings.ts';
import ChatTimeline from '#lib/components/chat/chat-timeline.svelte';
import ChatTimelineFixture from '../../support/unit/fixtures/chat-timeline.svelte';
import { DEFAULT_APP_SETTINGS } from '#lib/settings.ts';
import { createLocalUsersStore } from '#lib/stores/users.svelte.ts';

function chatEntry(
	index: number,
	messageId: string,
	text: string,
	channelSequence = 0
): Extract<ChatTimelineEntry, { kind: 'chat' }> {
	return {
		kind: 'chat',
		ts: '2026-11-25T12:00:00Z',
		broadcaster_user_id: 'c1',
		broadcaster_user_name: 'Room',
		broadcaster_user_login: 'room',
		chatter_user_id: 'u1',
		chatter_user_login: 'maya',
		chatter_user_name: 'Maya',
		message_id: messageId,
		text,
		fragments: [{ Text: { index: 0, text } }],
		message_type: 'text',
		badges: [
			{
				set_id: 'moderator',
				id: '1',
				info: '',
				badge: {
					set_id: 'moderator',
					id: '1',
					image_url_1x: '',
					image_url_2x: '',
					image_url_4x: '',
					title: 'Moderator',
					description: ''
				}
			}
		],
		color: '#9146ff',
		translation: null,
		index,
		channel_sequence: channelSequence
	};
}

function systemEntry(index: number, messageId: string): ChatTimelineEntry {
	return {
		kind: 'system',
		index,
		ts: '2026-11-25T12:00:05Z',
		message_id: messageId,
		broadcaster_user_id: 'c1',
		broadcaster_user_login: 'room',
		broadcaster_user_name: 'Room',
		segments: [
			{ type: 'user', user_id: 'u1', login: 'maya', display_name: 'Maya' },
			{ type: 'text', text: ' was timed out for 10m.' }
		],
		icon: 'clock'
	};
}

let mounted: ReturnType<typeof mount> | undefined;
let originalAnimate: typeof Element.prototype.animate | undefined;

afterEach(() => {
	if (mounted) {
		unmount(mounted);
		mounted = undefined;
	}
	if (originalAnimate !== undefined) {
		Element.prototype.animate = originalAnimate;
		originalAnimate = undefined;
	}
	document.body.innerHTML = '';
});

describe('shared ChatTimeline component', () => {
	it('renders compact user-card rows without author/badges, alternates by position, maps message_text translations, and ignores unknown translations', () => {
		originalAnimate = Element.prototype.animate;
		Element.prototype.animate = vi.fn(() => ({
			cancel() {},
			finish() {},
			onfinish: null
		})) as unknown as typeof Element.prototype.animate;
		const target = document.createElement('div');
		document.body.appendChild(target);
		const onContentChange = vi.fn();
		const instance = mount(ChatTimeline, {
			target,
			props: {
				provider: 'twitch',
				users: createLocalUsersStore().store,
				chatSettings: { ...DEFAULT_APP_SETTINGS.chat, batch_live_messages: false },
				emoteSettings: DEFAULT_APP_SETTINGS.emotes,
				translationLayout: 'message_text',
				showAuthor: false,
				showBadges: false,
				showHistoryDivider: false,
				alternateByPosition: true,
				centerSystemMessages: false,
				ignoreUnknownTranslations: true,
				compactJumpButton: true,
				ariaLabel: 'Channel messages',
				onContentChange
			}
		});
		mounted = instance;

		const snapshot: FeedFrame = {
			cursor: 3,
			event: {
				type: 'snapshot',
				messages: [
					chatEntry(1, 'm1', 'first message', 4),
					systemEntry(2, 'sys1'),
					chatEntry(3, 'm2', 'second message', 6)
				]
			}
		};
		flushSync(() => instance.applyFrame(snapshot));

		expect(target.querySelector('[aria-label="Channel messages"]')).not.toBeNull();
		expect(target.querySelector('[data-chat-username="author"]')).toBeNull();
		expect(target.querySelector('[data-chat-system-message]')).not.toBeNull();
		expect(target.querySelector('[data-chat-history-divider]')).toBeNull();
		const chatRows = [
			...target.querySelectorAll<HTMLElement>(
				'[data-chat-message-index]:not([data-chat-system-message])'
			)
		];
		expect(chatRows).toHaveLength(2);
		expect(chatRows[0].classList.contains('bg-content-primary')).toBe(true);
		// Position 2 (after system row at position 1) is even too; verify adding a live row alternates.
		flushSync(() =>
			instance.applyFrame({
				cursor: 4,
				event: { type: 'message', message: chatEntry(4, 'm3', 'third message', 8) }
			})
		);
		const allChatRows = [
			...target.querySelectorAll<HTMLElement>(
				'[data-chat-message-index]:not([data-chat-system-message])'
			)
		];
		expect(allChatRows[2].classList.contains('bg-content-secondary')).toBe(true);

		// Unknown message translation is ignored without queuing.
		flushSync(() =>
			instance.applyFrame({
				cursor: 5,
				event: {
					type: 'translation',
					update: {
						message_id: 'other-user-msg',
						translation: {
							source_language: 'fr',
							target_language: 'en',
							translated_text: 'ignored'
						}
					}
				}
			})
		);
		expect(target.textContent).not.toContain('ignored');

		// Live message translation uses language_tag (no invisible author spacer).
		flushSync(() =>
			instance.applyFrame({
				cursor: 6,
				event: {
					type: 'translation',
					update: {
						message_id: 'm3',
						translation: {
							source_language: 'es',
							target_language: 'en',
							translated_text: 'translated third'
						}
					}
				}
			})
		);
		const translation = target.querySelector('[data-chat-translation]');
		expect(translation?.textContent).toContain('ES -> EN');
		expect(translation?.textContent).toContain('translated third');
		expect(translation?.querySelector('.invisible .font-bold')).toBeNull();

		// Clearing resets rows and notifies parent with 0.
		flushSync(() => instance.clear());
		expect(target.querySelectorAll('[data-chat-message-index]')).toHaveLength(0);
		expect(onContentChange).toHaveBeenLastCalledWith(0);
	});

	it('virtualizes large snapshots to visible rows plus overscan, shifts on scroll, pins active selections, and guards history divider boundaries', () => {
		const target = document.createElement('div');
		document.body.appendChild(target);
		const instance = mount(ChatTimeline, {
			target,
			props: {
				provider: 'twitch',
				users: createLocalUsersStore().store,
				chatSettings: { ...DEFAULT_APP_SETTINGS.chat, batch_live_messages: false },
				emoteSettings: DEFAULT_APP_SETTINGS.emotes,
				translationLayout: 'language_tag',
				showBadges: false,
				virtualize: true
			}
		});
		mounted = instance;

		const viewport = target.querySelector<HTMLElement>('[data-chat-timeline]')!;
		let scrollTop = 0;
		Object.defineProperties(viewport, {
			clientHeight: { configurable: true, value: 500 },
			scrollHeight: { configurable: true, get: () => 500 * 28 },
			scrollTop: {
				configurable: true,
				get: () => scrollTop,
				set: (value: number) => {
					scrollTop = Math.max(0, value);
				}
			}
		});

		const history = Array.from({ length: 500 }, (_, index) =>
			chatEntry(index + 1, `m-${index + 1}`, `message ${index + 1}`, index)
		);
		flushSync(() =>
			instance.applyFrame({
				cursor: 500,
				event: { type: 'snapshot', messages: history }
			})
		);

		const rows = () => [...target.querySelectorAll<HTMLElement>('[data-chat-message-index]')];
		const topSpacer = () => target.querySelector<HTMLElement>('[data-chat-virtual-top-spacer]');
		const bottomSpacer = () =>
			target.querySelector<HTMLElement>('[data-chat-virtual-bottom-spacer]');

		// Only the bottom viewport + ~1 viewport overscan is mounted instead of all 500 rows.
		const initialRows = rows();
		expect(initialRows.length).toBeGreaterThan(20);
		expect(initialRows.length).toBeLessThan(80);
		expect(initialRows.at(-1)?.dataset.chatMessageIndex).toBe('500');
		expect(topSpacer()).not.toBeNull();
		expect(parseFloat(topSpacer()!.style.height)).toBeGreaterThan(0);
		expect(bottomSpacer()).toBeNull();

		// Add a live message so the history divider belongs only after index 500.
		flushSync(() =>
			instance.applyFrame({
				cursor: 501,
				event: { type: 'message', message: chatEntry(501, 'm-501', 'live message', 500) }
			})
		);
		expect(target.querySelectorAll('[data-chat-history-divider]')).toHaveLength(1);

		// Scrolling up to the top shifts the slice to oldest rows and does NOT render a bogus divider at the slice edge.
		viewport.dispatchEvent(new WheelEvent('wheel', { deltaY: -500, bubbles: true }));
		scrollTop = 0;
		flushSync(() => viewport.dispatchEvent(new Event('scroll')));
		const topRows = rows();
		expect(topRows[0]?.dataset.chatMessageIndex).toBe('1');
		expect(topRows.length).toBeLessThan(80);
		expect(bottomSpacer()).not.toBeNull();
		expect(parseFloat(bottomSpacer()!.style.height)).toBeGreaterThan(0);
		expect(target.querySelectorAll('[data-chat-history-divider]')).toHaveLength(0);

		// Pinning an active text selection on row 5 keeps row 5 mounted even when scrolled back to bottom.
		const row5 = target.querySelector<HTMLElement>('[data-chat-message-index="5"]')!;
		const selection = window.getSelection()!;
		const range = document.createRange();
		range.selectNodeContents(row5);
		selection.removeAllRanges();
		selection.addRange(range);
		flushSync(() => document.dispatchEvent(new Event('selectionchange')));

		const jumpButton = target.querySelector<HTMLButtonElement>('button[aria-label^="Jump to"]')!;
		flushSync(() => jumpButton.click());
		expect(target.querySelector('[data-chat-message-index="5"]')).not.toBeNull();
		expect(rows().at(-1)?.dataset.chatMessageIndex).toBe('501');

		// Clearing selection unmounts the pinned far-above rows again.
		selection.removeAllRanges();
		flushSync(() => document.dispatchEvent(new Event('selectionchange')));
		expect(target.querySelector('[data-chat-message-index="5"]')).toBeNull();
		expect(rows().length).toBeLessThan(80);

		// Clearing resets spacers and rows cleanly.
		flushSync(() => instance.clear());
		expect(rows()).toHaveLength(0);
		expect(topSpacer()).toBeNull();
		expect(bottomSpacer()).toBeNull();
	});

	it('preserves subpixel row alignment across virtualized trims of fractional-height rows', async () => {
		vi.useFakeTimers();
		try {
			const target = document.createElement('div');
			document.body.appendChild(target);
			const instance = mount(ChatTimeline, {
				target,
				props: {
					provider: 'twitch',
					users: createLocalUsersStore().store,
					chatSettings: {
						...DEFAULT_APP_SETTINGS.chat,
						message_limit: 25,
						batch_live_messages: false,
						message_gc_interval_ms: 10
					},
					emoteSettings: DEFAULT_APP_SETTINGS.emotes,
					translationLayout: 'language_tag',
					showBadges: false,
					virtualize: true
				}
			});
			mounted = instance;

			const viewport = target.querySelector<HTMLElement>('[data-chat-timeline]')!;
			Object.defineProperties(viewport, {
				clientHeight: { configurable: true, value: 400 },
				scrollHeight: { configurable: true, get: () => 2000 }
			});

			// Seed 25 rows (all mounted within overscan so rows 1..3 measure at fractional 30.25px).
			const initial = Array.from({ length: 25 }, (_, index) =>
				chatEntry(index + 1, `m-${index + 1}`, `message ${index + 1}`, index)
			);
			const origGetRect = HTMLElement.prototype.getBoundingClientRect;
			const spy = vi
				.spyOn(HTMLElement.prototype, 'getBoundingClientRect')
				.mockImplementation(function (this: HTMLElement) {
					if (this.hasAttribute('data-chat-message-index')) {
						return {
							top: 0,
							bottom: 30.25,
							height: 30.25,
							left: 0,
							right: 400,
							width: 400
						} as DOMRect;
					}
					return origGetRect.call(this);
				});

			try {
				flushSync(() =>
					instance.applyFrame({
						cursor: 25,
						event: { type: 'snapshot', messages: initial }
					})
				);
				const spacer = target.querySelector<HTMLElement>('[data-chat-history-spacer]')!;
				const beforeSpacerHeight = parseFloat(spacer.style.height) || 0;

				// Append 3 messages to trigger a 3-row trim (3 * 30.25 = 90.75px removed from top).
				for (let index = 26; index <= 28; index++) {
					flushSync(() =>
						instance.applyFrame({
							cursor: index,
							event: {
								type: 'message',
								message: chatEntry(index, `m-${index}`, `msg ${index}`, index)
							}
						})
					);
				}
				await vi.advanceTimersByTimeAsync(20);
				flushSync();

				const afterSpacerHeight = parseFloat(spacer.style.height) || 0;
				// Removing 90.75px sets the origin-phase spacer to 0.75px so remaining rows shift by an integer (-90.0px).
				expect(afterSpacerHeight).toBeCloseTo(0.75, 3);
				const shift = afterSpacerHeight - beforeSpacerHeight - 90.75;
				expect(Math.abs(shift - Math.round(shift))).toBeLessThan(0.001);
			} finally {
				spy.mockRestore();
			}
		} finally {
			vi.useRealTimers();
		}
	});

	it('resumes immediately from a large paused backlog and trims excess rows in chunks across frames', async () => {
		vi.useFakeTimers();
		originalAnimate = Element.prototype.animate;
		Element.prototype.animate = vi.fn(() => ({
			cancel() {},
			finish() {},
			onfinish: null
		})) as unknown as typeof Element.prototype.animate;
		const frames = new Map<number, FrameRequestCallback>();
		let nextFrame = 0;
		vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => {
			frames.set(++nextFrame, callback);
			return nextFrame;
		});
		vi.stubGlobal('cancelAnimationFrame', (id: number) => {
			frames.delete(id);
		});
		const flushFrame = () => {
			const pending = [...frames];
			for (const [id, callback] of pending) {
				if (!frames.delete(id)) continue;
				callback(performance.now());
			}
		};

		try {
			const target = document.createElement('div');
			document.body.appendChild(target);
			const instance = mount(ChatTimeline, {
				target,
				props: {
					provider: 'twitch',
					users: createLocalUsersStore().store,
					chatSettings: {
						...DEFAULT_APP_SETTINGS.chat,
						message_limit: 50,
						message_batch_interval_ms: 250,
						pause_message_gc_while_paused: true
					},
					emoteSettings: DEFAULT_APP_SETTINGS.emotes,
					translationLayout: 'language_tag',
					showBadges: false
				}
			});
			mounted = instance;

			const initial = Array.from({ length: 50 }, (_, index) =>
				chatEntry(index + 1, `m-${index + 1}`, `message ${index + 1}`, index)
			);
			flushSync(() =>
				instance.applyFrame({
					cursor: 50,
					event: { type: 'snapshot', messages: initial }
				})
			);
			const viewport = target.querySelector<HTMLElement>('[aria-label="Chat messages"]')!;
			let scrollTop = 600;
			Object.defineProperties(viewport, {
				scrollTop: {
					configurable: true,
					get: () => scrollTop,
					set: (value: number) => {
						scrollTop = Math.max(0, Math.min(value, 2000));
					}
				},
				scrollHeight: { configurable: true, get: () => 2400 },
				clientHeight: { configurable: true, get: () => 400 }
			});

			// Pause chat and accumulate 150 excess messages across a paused batch.
			viewport.dispatchEvent(new WheelEvent('wheel', { deltaY: -100, bubbles: true }));
			scrollTop = 200;
			viewport.dispatchEvent(new Event('scroll'));
			await vi.advanceTimersByTimeAsync(251);
			for (let index = 51; index <= 200; index++) {
				instance.applyFrame({
					cursor: index,
					event: { type: 'message', message: chatEntry(index, `m-${index}`, `msg ${index}`, index) }
				});
			}
			await vi.advanceTimersByTimeAsync(250);
			flushSync();
			const rows = () => target.querySelectorAll('[data-chat-message-index]');
			expect(rows()).toHaveLength(200);

			// Clicking jump to bottom immediately pins and scrolls without trimming all 150 rows first.
			const jumpButton = target.querySelector<HTMLButtonElement>('button[aria-label^="Jump to"]')!;
			jumpButton.click();
			await tick();
			flushSync();
			expect(scrollTop).toBe(2000);
			expect(rows()).toHaveLength(200);

			// First post-paint chunk trims 64 rows (200 -> 136).
			flushFrame();
			await vi.advanceTimersByTimeAsync(0);
			flushSync();
			expect(rows()).toHaveLength(136);

			// Second chunk trims 64 rows (136 -> 72).
			flushFrame();
			await vi.advanceTimersByTimeAsync(0);
			flushSync();
			expect(rows()).toHaveLength(72);

			// Pausing mid-trim cancels the remaining chunk cleanly.
			viewport.dispatchEvent(new WheelEvent('wheel', { deltaY: -100, bubbles: true }));
			scrollTop = 1000;
			viewport.dispatchEvent(new Event('scroll'));
			flushFrame();
			await vi.advanceTimersByTimeAsync(500);
			flushSync();
			expect(rows()).toHaveLength(72);

			// Resuming again finishes draining the remaining 22 excess rows (72 -> 50).
			const jumpAgain = target.querySelector<HTMLButtonElement>('button[aria-label^="Jump to"]')!;
			jumpAgain.click();
			await tick();
			flushFrame();
			await vi.advanceTimersByTimeAsync(0);
			flushSync();
			expect(rows()).toHaveLength(50);
		} finally {
			vi.unstubAllGlobals();
			vi.useRealTimers();
		}
	});

	it('updates author usernames and translation alignment spacers in lockstep from shared UsersStore while preserving historical badges', () => {
		const { store, state } = createLocalUsersStore({
			providers: {
				twitch: {
					users: {
						u1: {
							user_id: 'u1',
							login: 'maya',
							display_name: 'Maya',
							color: '#9146ff',
							profile_image_url: null,
							profile_url: 'https://www.twitch.tv/maya',
							badges: {}
						}
					},
					logins: { maya: 'u1' }
				}
			}
		});
		const target = document.createElement('div');
		document.body.appendChild(target);
		const instance = mount(ChatTimeline, {
			target,
			props: {
				provider: 'twitch',
				users: store,
				chatSettings: { ...DEFAULT_APP_SETTINGS.chat, batch_live_messages: false },
				emoteSettings: DEFAULT_APP_SETTINGS.emotes,
				translationLayout: 'message_text'
			}
		});
		mounted = instance;

		const msg = chatEntry(1, 'm-1', 'hola', 0);
		if (msg.kind === 'chat') {
			msg.translation = {
				source_language: 'es',
				target_language: 'en',
				translated_text: 'hello'
			};
		}
		flushSync(() =>
			instance.applyFrame({
				cursor: 1,
				event: { type: 'snapshot', messages: [msg] }
			})
		);

		const authorButton = target.querySelector<HTMLButtonElement>('[data-chat-username="author"]')!;
		const translationSpacer = target.querySelector<HTMLElement>(
			'[data-chat-translation] [aria-hidden="true"].invisible.font-bold'
		);
		expect(authorButton.textContent?.trim()).toBe('Maya');
		expect(authorButton.style.color).toBe('rgb(145, 70, 255)');
		expect(target.querySelectorAll('[data-chat-message-index="1"] img')).toHaveLength(1);
		if (translationSpacer) {
			expect(translationSpacer.textContent).toContain('Maya');
		}

		flushSync(() => {
			state.obj.providers.twitch.users.u1.display_name = '마야';
			state.obj.providers.twitch.users.u1.color = '#123456';
			state.obj.providers.twitch.users.u1.badges.c1 = [];
		});

		expect(authorButton.textContent?.trim()).toBe('마야 (maya)');
		expect(authorButton.style.color).toBe('rgb(18, 52, 86)');
		// Historical per-message badge snapshot on the chat row stays intact.
		expect(target.querySelectorAll('[data-chat-message-index="1"] img')).toHaveLength(1);
		expect(target.querySelector('[data-chat-translation]')?.textContent).toContain('마야 (maya)');
	});

	it('highlights messages mentioning the signed-in user in room and user-card modes and reacts live to highlight_mentions', () => {
		for (const compact of [false, true]) {
			const target = document.createElement('div');
			document.body.appendChild(target);
			const instance = mount(ChatTimelineFixture, {
				target,
				props: {
					provider: 'twitch',
					users: createLocalUsersStore().store,
					emoteSettings: DEFAULT_APP_SETTINGS.emotes,
					translationLayout: 'message_text',
					showAuthor: !compact,
					showBadges: !compact,
					showHistoryDivider: !compact,
					alternateByPosition: compact
				}
			});
			mounted = instance;

			const plain = chatEntry(1, 'm1', 'ordinary hello', 0);
			const mentioned = chatEntry(2, 'm2', 'hey @jerod!', 1);
			if (mentioned.kind === 'chat') mentioned.mentions_current_user = true;
			const sys = systemEntry(3, 'sys1');
			const after = chatEntry(4, 'm3', 'another hello', 2);

			flushSync(() =>
				instance.applyFrame({
					cursor: 4,
					event: { type: 'snapshot', messages: [plain, mentioned, sys, after] }
				})
			);

			const row = (index: number) =>
				target.querySelector<HTMLElement>(`[data-chat-message-index="${index}"]`)!;

			expect(row(1).dataset.chatMentionHighlight).toBeUndefined();
			expect(row(1).classList.contains('bg-content-primary')).toBe(true);
			expect(row(1).classList.contains('bg-content-mention')).toBe(false);

			expect(row(2).dataset.chatMentionHighlight).toBe('true');
			expect(row(2).classList.contains('bg-content-mention')).toBe(true);
			expect(row(2).classList.contains('bg-content-primary')).toBe(false);
			expect(row(2).classList.contains('bg-content-secondary')).toBe(false);

			expect(row(3).dataset.chatMentionHighlight).toBeUndefined();
			expect(row(3).classList.contains('bg-content-mention')).toBe(false);

			expect(row(4).dataset.chatMentionHighlight).toBeUndefined();
			expect(row(4).classList.contains('bg-content-mention')).toBe(false);

			// Disabling alternating backgrounds keeps the mention highlight active.
			flushSync(() => instance.updateSettings({ alternate_backgrounds: false }));
			expect(row(1).classList.contains('bg-content-primary')).toBe(false);
			expect(row(2).classList.contains('bg-content-mention')).toBe(true);
			expect(row(2).dataset.chatMentionHighlight).toBe('true');

			// Toggling highlight_mentions off immediately clears the highlight on retained rows.
			flushSync(() =>
				instance.updateSettings({ alternate_backgrounds: true, highlight_mentions: false })
			);
			expect(row(2).dataset.chatMentionHighlight).toBeUndefined();
			expect(row(2).classList.contains('bg-content-mention')).toBe(false);
			expect(row(2).classList.contains('bg-content-secondary')).toBe(true);

			// Toggling highlight_mentions back on immediately restores the highlight.
			flushSync(() => instance.updateSettings({ highlight_mentions: true }));
			expect(row(2).dataset.chatMentionHighlight).toBe('true');
			expect(row(2).classList.contains('bg-content-mention')).toBe(true);

			unmount(instance);
			mounted = undefined;
			target.remove();
		}
	});

	it('reports live-edge readiness only after initial snapshot and while pinned at the bottom', () => {
		const target = document.createElement('div');
		document.body.appendChild(target);
		const states: boolean[] = [];
		const instance = mount(ChatTimeline, {
			target,
			props: {
				provider: 'twitch',
				users: createLocalUsersStore().store,
				chatSettings: DEFAULT_APP_SETTINGS.chat,
				emoteSettings: DEFAULT_APP_SETTINGS.emotes,
				translationLayout: 'connector',
				onLiveEdgeChange: (live) => states.push(live)
			}
		});
		mounted = instance;

		const viewport = target.querySelector<HTMLElement>('[data-chat-timeline]')!;
		let scrollTop = 400;
		Object.defineProperties(viewport, {
			clientHeight: { configurable: true, value: 200 },
			scrollHeight: { configurable: true, value: 600 },
			scrollTop: {
				configurable: true,
				get: () => scrollTop,
				set: (value: number) => {
					scrollTop = value;
				}
			}
		});

		// Before initial snapshot arrives, live-edge visibility must be false.
		flushSync();
		expect(states.at(-1)).toBe(false);

		// Applying the initial snapshot while pinned reports true.
		flushSync(() =>
			instance.applyFrame({
				cursor: 2,
				event: {
					type: 'snapshot',
					messages: [chatEntry(1, 'm1', 'hello', 0), chatEntry(2, 'm2', 'world', 1)]
				}
			})
		);
		expect(states.at(-1)).toBe(true);

		// Scrolling up pauses chat and reports false.
		scrollTop = 100;
		flushSync(() => {
			viewport.dispatchEvent(new WheelEvent('wheel', { deltaY: -120, bubbles: true }));
			viewport.dispatchEvent(new Event('scroll'));
		});
		expect(states.at(-1)).toBe(false);

		// Clicking Jump to bottom resumes live edge and reports true.
		const resumeButton = target.querySelector<HTMLButtonElement>('button[aria-label^="Jump to"]')!;
		expect(resumeButton).not.toBeNull();
		flushSync(() => resumeButton.click());
		expect(states.at(-1)).toBe(true);

		// Clearing resets initialHistoryLoaded and reports false.
		flushSync(() => instance.clear());
		expect(states.at(-1)).toBe(false);
	});

	it('renders chat notices inside the shared bottom dock, compacts chat paused when sharing space, and wires dismiss/pause handlers', () => {
		const target = document.createElement('div');
		document.body.appendChild(target);
		const dismissed: string[] = [];
		const paused: Array<[string, string]> = [];
		const resumed: Array<[string, string]> = [];

		const instance = mount(ChatTimeline, {
			target,
			props: {
				provider: 'twitch',
				users: createLocalUsersStore().store,
				chatSettings: DEFAULT_APP_SETTINGS.chat,
				emoteSettings: DEFAULT_APP_SETTINGS.emotes,
				translationLayout: 'connector',
				notices: [
					{
						id: 'n1',
						key: 'composer',
						tone: 'error',
						message: 'Message cannot be empty',
						countdown: null,
						dismissible: true
					},
					{
						id: 'n2',
						key: 'room',
						tone: 'cooldown',
						message: 'Slow mode is active — wait 8s before sending again.',
						countdown: { kind: 'slow_mode', fallback: 'Slow mode', expiresAt: Date.now() + 8000 },
						dismissible: true
					}
				],
				onDismissNotice: (id) => dismissed.push(id),
				onPauseNotice: (id, reason) => paused.push([id, reason]),
				onResumeNotice: (id, reason) => resumed.push([id, reason])
			}
		});
		mounted = instance;

		const viewport = target.querySelector<HTMLElement>('[data-chat-timeline]')!;
		let scrollTop = 400;
		Object.defineProperties(viewport, {
			clientHeight: { configurable: true, value: 200 },
			scrollHeight: { configurable: true, value: 600 },
			scrollTop: {
				configurable: true,
				get: () => scrollTop,
				set: (value: number) => {
					scrollTop = value;
				}
			}
		});

		flushSync(() => {
			viewport.dispatchEvent(new WheelEvent('wheel', { deltaY: -120, bubbles: true }));
			viewport.dispatchEvent(new Event('scroll'));
		});

		const dock = target.querySelector<HTMLElement>('[data-chat-bottom-dock]');
		expect(dock).not.toBeNull();
		expect(dock?.getAttribute('data-chat-bottom-dock-compact')).toBe('true');

		const jumpButton = dock?.querySelector<HTMLButtonElement>('button[aria-label^="Jump to"]');
		expect(jumpButton?.textContent?.trim()).toBe('Jump to bottom');

		const notices = dock?.querySelectorAll<HTMLElement>('[data-chat-input-error]') ?? [];
		expect(notices).toHaveLength(2);
		expect(notices[0].getAttribute('role')).toBe('alert');
		expect(notices[0].getAttribute('data-chat-input-tone')).toBe('error');
		expect(notices[0].textContent?.trim()).toBe('Message cannot be empty');
		expect(notices[1].getAttribute('role')).toBe('status');
		expect(notices[1].getAttribute('data-chat-input-tone')).toBe('cooldown');

		notices[0].dispatchEvent(new PointerEvent('pointerenter', { bubbles: false }));
		notices[0].dispatchEvent(new PointerEvent('pointerleave', { bubbles: false }));
		expect(paused).toEqual([['n1', 'hover']]);
		expect(resumed).toEqual([['n1', 'hover']]);

		const dismissButton = notices[0].querySelector<HTMLButtonElement>('[data-chat-notice-dismiss]');
		expect(dismissButton).not.toBeNull();
		dismissButton!.click();
		expect(dismissed).toEqual(['n1']);
	});

	it('renders muted, marker (with ephemeral Show/Hide toggle), and remove modes, switches live, and suppresses mention highlights on deleted rows', () => {
		const target = document.createElement('div');
		document.body.appendChild(target);
		const onContentChange = vi.fn();
		const instance = mount(ChatTimelineFixture, {
			target,
			props: {
				provider: 'twitch',
				users: createLocalUsersStore().store,
				emoteSettings: DEFAULT_APP_SETTINGS.emotes,
				translationLayout: 'language_tag',
				onContentChange
			}
		});
		mounted = instance;
		flushSync(() => instance.updateSettings({ batch_live_messages: false }));

		const mentionMsg: Extract<ChatTimelineEntry, { kind: 'chat' }> = {
			...chatEntry(1, 'm1', 'hey @viewer hello', 0),
			mentions_current_user: true,
			translation: {
				source_language: 'es',
				target_language: 'en',
				translated_text: 'hola translated'
			}
		};
		const otherMsg = chatEntry(2, 'm2', 'still visible', 1);
		flushSync(() =>
			instance.applyFrame({
				cursor: 2,
				event: { type: 'snapshot', messages: [mentionMsg, otherMsg] }
			})
		);

		expect(
			target
				.querySelector('[data-chat-message-index="1"]')
				?.getAttribute('data-chat-mention-highlight')
		).toBe('true');

		// Delete m1 in default muted mode.
		flushSync(() =>
			instance.applyFrame({
				cursor: 3,
				event: {
					type: 'moderation',
					event: {
						notification_id: 'mod-1',
						ts: '2026-12-25T12:00:00Z',
						broadcaster_user_id: 'c1',
						broadcaster_user_login: 'room',
						broadcaster_user_name: 'Room',
						action: {
							type: 'message_deleted',
							target: { user_id: 'u1', login: 'maya', display_name: 'Maya' },
							message_id: 'm1'
						}
					}
				}
			})
		);

		const mutedRow = target.querySelector<HTMLElement>('[data-chat-message-index="1"]')!;
		expect(mutedRow.getAttribute('data-chat-message-deleted')).toBe('true');
		expect(mutedRow.getAttribute('data-chat-deleted-mode')).toBe('muted');
		expect(mutedRow.getAttribute('data-chat-mention-highlight')).toBeNull();
		expect(mutedRow.querySelector('[data-chat-deleted-label]')?.textContent).toBe('(deleted)');
		expect(mutedRow.querySelector('.line-through')).toBeNull();
		expect(mutedRow.querySelector('.opacity-55')).not.toBeNull();
		expect(mutedRow.textContent).toContain('hey @viewer hello');
		expect(mutedRow.querySelector('[data-chat-translation]')?.textContent).toContain(
			'hola translated'
		);

		// Live switch to marker mode collapses body & translation while keeping timestamp/badges/author.
		flushSync(() => instance.updateSettings({ deleted_message_display: 'marker' }));
		const markerRow = target.querySelector<HTMLElement>('[data-chat-message-index="1"]')!;
		expect(markerRow.getAttribute('data-chat-deleted-mode')).toBe('marker');
		expect(markerRow.querySelector('[data-chat-username="author"]')).not.toBeNull();
		expect(markerRow.querySelector('[data-chat-deleted-marker]')?.textContent).toBe(
			'<message deleted>'
		);
		expect(markerRow.textContent).not.toContain('hey @viewer hello');
		expect(markerRow.querySelector('[data-chat-translation]')).toBeNull();

		const toggle = markerRow.querySelector<HTMLButtonElement>('[data-chat-deleted-toggle]')!;
		expect(toggle.textContent?.trim()).toBe('Show');
		expect(toggle.getAttribute('aria-expanded')).toBe('false');

		// Clicking Show reveals dimmed message + (deleted) + translation + Hide.
		flushSync(() => toggle.click());
		expect(markerRow.getAttribute('data-chat-deleted-revealed')).toBe('true');
		expect(toggle.textContent?.trim()).toBe('Hide');
		expect(toggle.getAttribute('aria-expanded')).toBe('true');
		expect(markerRow.textContent).toContain('hey @viewer hello');
		expect(markerRow.querySelector('[data-chat-deleted-label]')?.textContent).toBe('(deleted)');
		expect(markerRow.querySelector('[data-chat-translation]')?.textContent).toContain(
			'hola translated'
		);

		// Live switch to remove mode hides deleted row and updates visible count.
		flushSync(() => instance.updateSettings({ deleted_message_display: 'remove' }));
		expect(target.querySelector('[data-chat-message-index="1"]')).toBeNull();
		expect(target.querySelector('[data-chat-message-index="2"]')).not.toBeNull();
		expect(onContentChange).toHaveBeenLastCalledWith(1);

		// Switching back to marker restores the row; clear() resets ephemeral revealed state.
		flushSync(() => instance.updateSettings({ deleted_message_display: 'marker' }));
		expect(target.querySelector('[data-chat-message-index="1"]')).not.toBeNull();
		expect(onContentChange).toHaveBeenLastCalledWith(2);

		flushSync(() => instance.clear());
		flushSync(() =>
			instance.applyFrame({
				cursor: 4,
				event: { type: 'snapshot', messages: [{ ...mentionMsg, deleted: true }] }
			})
		);
		expect(
			target
				.querySelector('[data-chat-message-index="1"]')
				?.getAttribute('data-chat-deleted-revealed')
		).toBeNull();
		expect(
			target.querySelector('[data-chat-message-index="1"] [data-chat-deleted-marker]')
		).not.toBeNull();
	});

	it('moderates queued pending messages before flush, ignores late translations unless opted in, and respects clear_chat_on_chat_cleared', async () => {
		vi.useFakeTimers();
		try {
			const target = document.createElement('div');
			document.body.appendChild(target);
			const onContentChange = vi.fn();
			const instance = mount(ChatTimelineFixture, {
				target,
				props: {
					provider: 'twitch',
					users: createLocalUsersStore().store,
					emoteSettings: DEFAULT_APP_SETTINGS.emotes,
					translationLayout: 'language_tag',
					translateDeletedMessages: false,
					onContentChange
				}
			});
			mounted = instance;
			flushSync(() =>
				instance.updateSettings({
					batch_live_messages: true,
					message_batch_interval_ms: 200,
					deleted_message_display: 'remove',
					clear_chat_on_chat_cleared: false
				})
			);

			flushSync(() =>
				instance.applyFrame({
					cursor: 2,
					event: {
						type: 'snapshot',
						messages: [chatEntry(1, 'm1', 'existing'), systemEntry(2, 'sys1')]
					}
				})
			);

			// Pause chat, queue a live message m2, then delete m2 while still pending in scheduler.
			const viewport = target.querySelector<HTMLElement>('[data-chat-timeline]')!;
			let scrollTop = 400;
			Object.defineProperties(viewport, {
				clientHeight: { configurable: true, value: 200 },
				scrollHeight: { configurable: true, value: 600 },
				scrollTop: {
					configurable: true,
					get: () => scrollTop,
					set: (value: number) => {
						scrollTop = value;
					}
				}
			});
			scrollTop = 100;
			flushSync(() => {
				viewport.dispatchEvent(new WheelEvent('wheel', { deltaY: -120, bubbles: true }));
				viewport.dispatchEvent(new Event('scroll'));
			});

			flushSync(() =>
				instance.applyFrame({
					cursor: 3,
					event: { type: 'message', message: chatEntry(3, 'm2', 'queued bad message', 2) }
				})
			);
			expect(
				target.querySelector('button[aria-label^="Jump to"]')?.getAttribute('aria-label')
			).toContain('1 new message');

			// Delete m2 before the 200ms batch flushes and send a late translation for it.
			flushSync(() =>
				instance.applyFrame({
					cursor: 4,
					event: {
						type: 'moderation',
						event: {
							notification_id: 'mod-pending',
							ts: '2026-12-25T12:00:00Z',
							broadcaster_user_id: 'c1',
							broadcaster_user_login: 'room',
							broadcaster_user_name: 'Room',
							action: {
								type: 'message_deleted',
								target: { user_id: 'u1', login: 'maya', display_name: 'Maya' },
								message_id: 'm2'
							}
						}
					}
				})
			);
			flushSync(() =>
				instance.applyFrame({
					cursor: 5,
					event: {
						type: 'translation',
						update: {
							message_id: 'm2',
							translation: {
								source_language: 'ru',
								target_language: 'en',
								translated_text: 'should be ignored'
							}
						}
					}
				})
			);

			// Unread count drops back to 0 in remove mode; flushing never shows m2 or its late translation.
			expect(
				target.querySelector('button[aria-label^="Jump to"]')?.getAttribute('aria-label')
			).not.toContain('new message');
			await vi.advanceTimersByTimeAsync(250);
			flushSync();
			expect(target.querySelector('[data-chat-message-index="3"]')).toBeNull();
			expect(target.textContent).not.toContain('queued bad message');

			// Switching to muted reveals m2 as deleted without the ignored late translation.
			flushSync(() => instance.updateSettings({ deleted_message_display: 'muted' }));
			const m2Row = target.querySelector('[data-chat-message-index="3"]');
			expect(m2Row?.getAttribute('data-chat-message-deleted')).toBe('true');
			expect(m2Row?.querySelector('[data-chat-translation]')).toBeNull();

			// ChatCleared is ignored while clear_chat_on_chat_cleared is false.
			flushSync(() =>
				instance.applyFrame({
					cursor: 6,
					event: {
						type: 'moderation',
						event: {
							notification_id: 'mod-clear-off',
							ts: '2026-12-25T12:00:00Z',
							broadcaster_user_id: 'c1',
							broadcaster_user_login: 'room',
							broadcaster_user_name: 'Room',
							action: { type: 'chat_cleared' }
						}
					}
				})
			);
			expect(target.querySelectorAll('[data-chat-message-index]')).toHaveLength(3);

			// Enabling clear_chat_on_chat_cleared clears both chat messages and system notices.
			flushSync(() => instance.updateSettings({ clear_chat_on_chat_cleared: true }));
			flushSync(() =>
				instance.applyFrame({
					cursor: 7,
					event: {
						type: 'moderation',
						event: {
							notification_id: 'mod-clear-on',
							ts: '2026-12-25T12:00:00Z',
							broadcaster_user_id: 'c1',
							broadcaster_user_login: 'room',
							broadcaster_user_name: 'Room',
							action: { type: 'chat_cleared' }
						}
					}
				})
			);
			expect(target.querySelectorAll('[data-chat-message-index]')).toHaveLength(0);
			expect(onContentChange).toHaveBeenLastCalledWith(0);
		} finally {
			vi.useRealTimers();
		}
	});

	it('paginates older history on scroll near top, deduplicates in-flight requests, handles error/retry, preserves divider & parity, and shows Beginning of history only when applicable', async () => {
		const target = document.createElement('div');
		document.body.appendChild(target);

		type PendingCall = {
			cursor: HistoryCursor;
			limit: number;
			resolve: (page: ChatHistoryPage) => void;
			reject: (error: Error) => void;
		};
		const pendingCalls: PendingCall[] = [];
		const onLoadOlder = vi.fn(
			(cursor: HistoryCursor, limit: number) =>
				new Promise<ChatHistoryPage>((resolve, reject) => {
					pendingCalls.push({ cursor, limit, resolve, reject });
				})
		);

		const instance = mount(ChatTimelineFixture, {
			target,
			props: {
				provider: 'twitch',
				users: createLocalUsersStore().store,
				emoteSettings: DEFAULT_APP_SETTINGS.emotes,
				translationLayout: 'language_tag',
				showBadges: false,
				onLoadOlder,
				historyPageSize: 2,
				historyTriggerPx: 200
			}
		});
		mounted = instance;
		flushSync(() =>
			instance.updateSettings({
				batch_live_messages: false,
				message_limit: 5,
				pause_message_gc_while_paused: false,
				message_gc_interval_ms: 50
			})
		);

		const viewport = target.querySelector<HTMLElement>('[data-chat-timeline]')!;
		let scrollTop = 500;
		Object.defineProperties(viewport, {
			clientHeight: { configurable: true, value: 300 },
			scrollHeight: { configurable: true, get: () => 900 },
			scrollTop: {
				configurable: true,
				get: () => scrollTop,
				set: (value: number) => {
					scrollTop = Math.max(0, value);
				}
			}
		});

		// 1. Fresh short room (has_more: false, < message_limit) does NOT show Beginning of history.
		flushSync(() =>
			instance.applyFrame({
				cursor: 2,
				event: {
					type: 'snapshot',
					messages: [chatEntry(1, 'short-1', 'short-1', 0), chatEntry(2, 'short-2', 'short-2', 1)],
					pagination: { oldest_cursor: 10, has_more: false }
				}
			})
		);
		expect(target.querySelector('[data-chat-history-start]')).toBeNull();

		// 2. Snapshot with has_more: true + 1 live message so HistoryDivider sits between snap & live.
		flushSync(() =>
			instance.applyFrame({
				cursor: 3,
				event: {
					type: 'snapshot',
					messages: [chatEntry(1, 'm4', 'm4', 0), chatEntry(2, 'm5', 'm5', 1)],
					pagination: { oldest_cursor: 104, has_more: true }
				}
			})
		);
		flushSync(() =>
			instance.applyFrame({
				cursor: 4,
				event: { type: 'message', message: chatEntry(4, 'm6-live', 'm6-live', 2) }
			})
		);
		expect(target.querySelectorAll('[data-chat-history-divider]')).toHaveLength(1);

		// Unpin via wheel-up near top -> triggers single in-flight fetch despite repeated scroll events.
		scrollTop = 100;
		viewport.dispatchEvent(new WheelEvent('wheel', { deltaY: -100, bubbles: true }));
		viewport.dispatchEvent(new Event('scroll'));
		viewport.dispatchEvent(new Event('scroll'));
		await tick();

		expect(onLoadOlder).toHaveBeenCalledTimes(1);
		expect(pendingCalls[0].cursor).toEqual({ type: 'entry_id', entry_id: 104 });
		expect(pendingCalls[0].limit).toBe(2);
		expect(target.querySelector('[data-chat-history-loading]')).not.toBeNull();

		// Reject first attempt -> inline error strip + Retry button; scrolling does NOT auto-retry.
		pendingCalls.shift()!.reject(new Error('sqlite busy'));
		await tick();
		await tick();
		expect(target.querySelector('[data-chat-history-error]')).not.toBeNull();
		expect(target.querySelector('[data-chat-history-loading]')).toBeNull();
		viewport.dispatchEvent(new Event('scroll'));
		await tick();
		expect(onLoadOlder).toHaveBeenCalledTimes(1);

		// Manual Retry succeeds and prepends [m2, m3] with has_more: true.
		target.querySelector<HTMLButtonElement>('[data-chat-history-retry]')!.click();
		await tick();
		expect(onLoadOlder).toHaveBeenCalledTimes(2);
		pendingCalls.shift()!.resolve({
			entries: [chatEntry(0, 'm2', 'm2', 0), chatEntry(0, 'm3', 'm3', 0)],
			next_cursor: 102,
			has_more: true,
			timestamp_format: { locale: 'en', style: 'short', time_zone_revision: 0 }
		});
		await tick();
		await tick();

		const rowsAfterPage1 = [...target.querySelectorAll<HTMLElement>('[data-chat-message-index]')];
		expect(rowsAfterPage1.map((row) => row.dataset.chatMessageIndex)).toEqual([
			'-2',
			'-1',
			'1',
			'2',
			'4'
		]);
		// Alternating backgrounds stay continuous across the seam (m2 primary, m3 secondary, m4 primary, m5 secondary).
		expect(rowsAfterPage1.map((row) => row.classList.contains('bg-content-primary'))).toEqual([
			true,
			false,
			true,
			false,
			true
		]);
		// HistoryDivider remains intact (single divider after m5).
		expect(target.querySelectorAll('[data-chat-history-divider]')).toHaveLength(1);

		// Next page resolves with has_more: false -> Beginning of history appears.
		if (pendingCalls.length === 0) {
			scrollTop = 50;
			viewport.dispatchEvent(new Event('scroll'));
			await tick();
		}
		expect(pendingCalls).toHaveLength(1);
		expect(pendingCalls[0].cursor).toEqual({ type: 'entry_id', entry_id: 102 });
		pendingCalls.shift()!.resolve({
			entries: [chatEntry(0, 'm1', 'm1', 0)],
			next_cursor: 101,
			has_more: false,
			timestamp_format: { locale: 'en', style: 'short', time_zone_revision: 0 }
		});
		await tick();
		await tick();
		expect(target.querySelector('[data-chat-history-start]')).not.toBeNull();
		expect(target.querySelectorAll('[data-chat-message-index]')).toHaveLength(6);

		// Disabling persistence hides pagination status while retaining already-loaded rows.
		flushSync(() => instance.updateSettings({ history_persistence_enabled: false }));
		expect(target.querySelector('[data-chat-history-start]')).toBeNull();
		expect(target.querySelectorAll('[data-chat-message-index]')).toHaveLength(6);
	});

	it('cancels stale in-flight pagination on resume/clear/persistence-off and enables message-cursor scrollback after live-session trim', async () => {
		vi.useFakeTimers();
		try {
			const target = document.createElement('div');
			document.body.appendChild(target);

			let resolveInFlight: ((page: ChatHistoryPage) => void) | undefined;
			const calls: HistoryCursor[] = [];
			const onLoadOlder = vi.fn((cursor: HistoryCursor) => {
				calls.push(cursor);
				return new Promise<ChatHistoryPage>((resolve) => {
					resolveInFlight = resolve;
				});
			});

			const instance = mount(ChatTimelineFixture, {
				target,
				props: {
					provider: 'twitch',
					users: createLocalUsersStore().store,
					emoteSettings: DEFAULT_APP_SETTINGS.emotes,
					translationLayout: 'language_tag',
					showBadges: false,
					onLoadOlder,
					historyTriggerPx: 200
				}
			});
			mounted = instance;
			flushSync(() =>
				instance.updateSettings({
					batch_live_messages: false,
					message_limit: 2,
					message_gc_interval_ms: 20,
					clear_chat_on_chat_cleared: true
				})
			);

			const viewport = target.querySelector<HTMLElement>('[data-chat-timeline]')!;
			let scrollTop = 600;
			Object.defineProperties(viewport, {
				clientHeight: { configurable: true, value: 300 },
				scrollHeight: { configurable: true, get: () => 900 },
				scrollTop: {
					configurable: true,
					get: () => scrollTop,
					set: (value: number) => {
						scrollTop = Math.max(0, value);
					}
				}
			});

			// Start with empty persisted room (has_more: false), then overflow message_limit = 2 live.
			flushSync(() =>
				instance.applyFrame({
					cursor: 0,
					event: {
						type: 'snapshot',
						messages: [],
						pagination: { oldest_cursor: null, has_more: false }
					}
				})
			);
			for (let i = 1; i <= 4; i++) {
				flushSync(() =>
					instance.applyFrame({
						cursor: i,
						event: { type: 'message', message: chatEntry(i, `live-${i}`, `live-${i}`, i - 1) }
					})
				);
			}
			await vi.advanceTimersByTimeAsync(30);
			flushSync();
			// Live GC trimmed live-1 & live-2, leaving [live-3, live-4] and setting hasMore=true.
			expect(
				[...target.querySelectorAll<HTMLElement>('[data-chat-message-index]')].map(
					(row) => row.dataset.chatMessageIndex
				)
			).toEqual(['3', '4']);

			// Scroll up -> triggers fetch using Message cursor for live-3.
			scrollTop = 50;
			viewport.dispatchEvent(new WheelEvent('wheel', { deltaY: -100, bubbles: true }));
			viewport.dispatchEvent(new Event('scroll'));
			await tick();
			expect(calls).toEqual([
				{
					type: 'message',
					kind: 'chat',
					message_id: 'live-3',
					ts: '2026-11-25T12:00:00Z',
					broadcaster_id: 'c1'
				}
			]);

			// Resuming to bottom invalidates the in-flight response so late resolution is ignored.
			const staleResolve = resolveInFlight!;
			target.querySelector<HTMLButtonElement>('button[aria-label^="Jump to"]')!.click();
			await tick();
			staleResolve({
				entries: [chatEntry(0, 'live-1', 'live-1', 0), chatEntry(0, 'live-2', 'live-2', 0)],
				next_cursor: 1,
				has_more: false,
				timestamp_format: { locale: 'en', style: 'short', time_zone_revision: 0 }
			});
			await tick();
			expect(target.querySelectorAll('[data-chat-message-index]')).toHaveLength(2);

			// /clear resets pagination so scrolling does not trigger further fetches.
			flushSync(() =>
				instance.applyFrame({
					cursor: 5,
					event: {
						type: 'moderation',
						event: {
							notification_id: 'mod-clear-scrollback',
							ts: '2026-11-25T12:00:10Z',
							broadcaster_user_id: 'c1',
							broadcaster_user_login: 'room',
							broadcaster_user_name: 'Room',
							action: { type: 'chat_cleared' }
						}
					}
				})
			);
			scrollTop = 0;
			viewport.dispatchEvent(new WheelEvent('wheel', { deltaY: -100, bubbles: true }));
			viewport.dispatchEvent(new Event('scroll'));
			await tick();
			expect(calls).toHaveLength(1);
		} finally {
			vi.useRealTimers();
		}
	});

	it('tracks persisted total/deleted counts reactively across live messages, moderation, deleted display modes, and all-deleted initial pages', async () => {
		const target = document.createElement('div');
		document.body.appendChild(target);

		const metaSnapshots: Array<{
			loadedCount: number;
			totalCount: number | null;
			hasMore: boolean;
			loadingOlder: boolean;
			persistenceActive: boolean;
		}> = [];
		const onLoadOlder = vi.fn(async (): Promise<ChatHistoryPage> => ({
			entries: [chatEntry(0, 'older-visible', 'older visible', 0)],
			next_cursor: 50,
			has_more: false,
			timestamp_format: { locale: 'en', style: 'short', time_zone_revision: 0 }
		}));

		const instance = mount(ChatTimelineFixture, {
			target,
			props: {
				provider: 'twitch',
				users: createLocalUsersStore().store,
				emoteSettings: DEFAULT_APP_SETTINGS.emotes,
				translationLayout: 'language_tag',
				showBadges: false,
				onLoadOlder,
				initialHistoryLimit: 2,
				onHistoryMetaChange: (meta: {
					loadedCount: number;
					totalCount: number | null;
					hasMore: boolean;
					loadingOlder: boolean;
					persistenceActive: boolean;
				}) => metaSnapshots.push(meta)
			}
		});
		mounted = instance;
		flushSync(() =>
			instance.updateSettings({
				batch_live_messages: false,
				deleted_message_display: 'muted'
			})
		);

		// Snapshot with 2 loaded (1 deleted), total 10, deleted 3, has_more = true.
		flushSync(() =>
			instance.applyFrame({
				cursor: 2,
				event: {
					type: 'snapshot',
					messages: [
						{ ...chatEntry(1, 'm1', 'first', 0), deleted: true },
						chatEntry(2, 'm2', 'second', 1)
					],
					pagination: { oldest_cursor: 100, has_more: true, total_count: 10, deleted_count: 3 }
				}
			})
		);
		expect(metaSnapshots.at(-1)).toEqual({
			loadedCount: 2,
			totalCount: 10,
			hasMore: true,
			loadingOlder: false,
			persistenceActive: true
		});

		// Switching deleted_message_display to 'remove' immediately excludes deleted_count from total.
		flushSync(() => instance.updateSettings({ deleted_message_display: 'remove' }));
		expect(metaSnapshots.at(-1)).toEqual({
			loadedCount: 1,
			totalCount: 7,
			hasMore: true,
			loadingOlder: false,
			persistenceActive: true
		});

		// Live message increments loaded and total; deleting it decrements visible loaded & total.
		flushSync(() =>
			instance.applyFrame({
				cursor: 3,
				event: { type: 'message', message: chatEntry(3, 'm3-live', 'third', 2) }
			})
		);
		expect(metaSnapshots.at(-1)).toEqual({
			loadedCount: 2,
			totalCount: 8,
			hasMore: true,
			loadingOlder: false,
			persistenceActive: true
		});

		flushSync(() =>
			instance.applyFrame({
				cursor: 4,
				event: {
					type: 'moderation',
					event: {
						notification_id: 'del-m3',
						ts: '2026-11-25T12:00:05Z',
						broadcaster_user_id: 'c1',
						broadcaster_user_login: 'room',
						broadcaster_user_name: 'Room',
						action: {
							type: 'message_deleted',
							message_id: 'm3-live',
							target: { user_id: 'u1', login: 'maya', display_name: 'Maya' }
						}
					}
				}
			})
		);
		expect(metaSnapshots.at(-1)).toEqual({
			loadedCount: 1,
			totalCount: 7,
			hasMore: true,
			loadingOlder: false,
			persistenceActive: true
		});

		// Snapshot where all loaded entries are hidden deleted messages with has_more: true
		// auto-loads the next older page so the card doesn't stall on an empty view.
		flushSync(() =>
			instance.applyFrame({
				cursor: 5,
				event: {
					type: 'snapshot',
					messages: [{ ...chatEntry(5, 'del-only', 'gone', 0), deleted: true }],
					pagination: { oldest_cursor: 90, has_more: true, total_count: 2, deleted_count: 1 }
				}
			})
		);
		await tick();
		await tick();
		await tick();
		expect(onLoadOlder).toHaveBeenCalledTimes(1);
		expect(metaSnapshots.at(-1)).toEqual({
			loadedCount: 1,
			totalCount: 1,
			hasMore: false,
			loadingOlder: false,
			persistenceActive: true
		});

		// Empty Reset (e.g., from Clear history) clears messages, zeroes persisted counts,
		// and resets historyBoundary so subsequent live messages do not render a stale divider.
		flushSync(() =>
			instance.applyFrame({
				cursor: 6,
				event: {
					type: 'reset',
					messages: [],
					pagination: { oldest_cursor: null, has_more: false, total_count: 0, deleted_count: 0 }
				}
			})
		);
		expect(target.querySelectorAll('[data-chat-message-index]')).toHaveLength(0);
		expect(target.querySelector('[data-chat-history-divider]')).toBeNull();
		expect(metaSnapshots.at(-1)).toEqual({
			loadedCount: 0,
			totalCount: 0,
			hasMore: false,
			loadingOlder: false,
			persistenceActive: true
		});

		flushSync(() =>
			instance.applyFrame({
				cursor: 7,
				event: { type: 'message', message: chatEntry(7, 'm7-after-clear', 'fresh', 0) }
			})
		);
		expect(target.querySelectorAll('[data-chat-message-index]')).toHaveLength(1);
		expect(target.querySelector('[data-chat-history-divider]')).toBeNull();
		expect(metaSnapshots.at(-1)).toEqual({
			loadedCount: 1,
			totalCount: 1,
			hasMore: false,
			loadingOlder: false,
			persistenceActive: true
		});
	});

	it('defers row ResizeObserver layout updates to requestAnimationFrame and cancels pending frames on unmount', () => {
		const frames = new Map<number, FrameRequestCallback>();
		let nextFrame = 0;
		const observers: { callback: ResizeObserverCallback; targets: Set<Element> }[] = [];

		vi.stubGlobal(
			'ResizeObserver',
			class {
				private readonly record: { callback: ResizeObserverCallback; targets: Set<Element> };
				constructor(callback: ResizeObserverCallback) {
					this.record = { callback, targets: new Set() };
					observers.push(this.record);
				}
				observe(target: Element) {
					this.record.targets.add(target);
				}
				unobserve(target: Element) {
					this.record.targets.delete(target);
				}
				disconnect() {
					this.record.targets.clear();
				}
			}
		);
		vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => {
			const id = ++nextFrame;
			frames.set(id, callback);
			return id;
		});
		const cancelFrameSpy = vi.fn((id: number) => {
			frames.delete(id);
		});
		vi.stubGlobal('cancelAnimationFrame', cancelFrameSpy);

		try {
			const target = document.createElement('div');
			document.body.appendChild(target);
			const instance = mount(ChatTimeline, {
				target,
				props: {
					provider: 'twitch',
					users: createLocalUsersStore().store,
					chatSettings: { ...DEFAULT_APP_SETTINGS.chat, batch_live_messages: false },
					emoteSettings: DEFAULT_APP_SETTINGS.emotes,
					translationLayout: 'language_tag',
					showBadges: false,
					virtualize: true
				}
			});
			mounted = instance;

			const viewport = target.querySelector<HTMLElement>('[data-chat-timeline]')!;
			let viewportHeight = 400;
			let viewportWidth = 600;
			Object.defineProperties(viewport, {
				clientHeight: { configurable: true, get: () => viewportHeight },
				clientWidth: { configurable: true, get: () => viewportWidth },
				scrollHeight: { configurable: true, get: () => 500 * 28 }
			});

			const history = Array.from({ length: 200 }, (_, index) =>
				chatEntry(index + 1, `m-${index + 1}`, `message ${index + 1}`, index)
			);
			flushSync(() =>
				instance.applyFrame({
					cursor: 200,
					event: { type: 'snapshot', messages: history }
				})
			);

			const rowObserver = observers.at(-1)!;
			const mountedBefore = target.querySelectorAll('[data-chat-message-index]').length;

			// Shrinking viewport height inside rowResizeObserver queues rAF instead of mutating DOM synchronously.
			viewportHeight = 160;
			rowObserver.callback(
				[{ target: viewport } as unknown as ResizeObserverEntry],
				{} as ResizeObserver
			);
			expect(target.querySelectorAll('[data-chat-message-index]').length).toBe(mountedBefore);
			expect(frames.size).toBe(1);

			// Flushing the scheduled animation frame updates the virtualized slice.
			const pending = [...frames];
			frames.clear();
			for (const [, cb] of pending) cb(performance.now());
			expect(target.querySelectorAll('[data-chat-message-index]').length).toBeLessThan(
				mountedBefore
			);

			// Queue another resize and unmount before the frame runs to confirm cleanup cancels it.
			viewportWidth = 420;
			rowObserver.callback(
				[{ target: viewport } as unknown as ResizeObserverEntry],
				{} as ResizeObserver
			);
			expect(frames.size).toBe(1);
			unmount(instance);
			mounted = undefined;
			expect(cancelFrameSpy).toHaveBeenCalled();
			expect(frames.size).toBe(0);
		} finally {
			vi.unstubAllGlobals();
		}
	});
});
