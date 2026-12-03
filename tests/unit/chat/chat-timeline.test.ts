import { afterEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { ChatTimelineEntry, FeedFrame } from '$lib/bindings';
import ChatTimeline from '$lib/components/chat/chat-timeline.svelte';
import { DEFAULT_APP_SETTINGS } from '$lib/settings';

function chatEntry(
	index: number,
	messageId: string,
	text: string,
	channelSequence = 0
): ChatTimelineEntry {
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
				chatSettings: DEFAULT_APP_SETTINGS.chat,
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
});
