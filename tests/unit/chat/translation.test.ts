import { describe, expect, it } from 'vitest';
import type {
	ChannelMessage,
	ChatTimelineEntry,
	ChannelMessageTranslation,
	ChannelMessageTranslationUpdate
} from '#lib/bindings.ts';
import {
	applyTranslationUpdate,
	attachPendingTranslation,
	HistoryTranslationBuffer,
	type PendingTranslations,
	isRowOutsideViewport
} from '#lib/chat/translation.ts';

describe('chat translation helpers', () => {
	it('applies a translation by message id', () => {
		const pending = new Map<string, ChannelMessageTranslation>();
		const messages = [message('one'), message('two')];

		const result = applyTranslationUpdate(messages, update('two', 'привет'), pending);

		expect(result.changed).toBe(true);
		expect(result.messages[1].translation?.translated_text).toBe('привет');
		expect(result.messages[1].channel_sequence).toBe(messages[1].channel_sequence);
		expect(result.messages[0]).toBe(messages[0]);
		expect(pending.size).toBe(0);
	});

	it('stores an update until its message arrives', () => {
		const pending = new Map<string, ChannelMessageTranslation>();
		const result = applyTranslationUpdate([], update('late', 'hello'), pending);

		expect(result.changed).toBe(false);
		expect(pending.get('late')?.translated_text).toBe('hello');

		const translatedMessage = attachPendingTranslation(message('late'), pending);

		expect(translatedMessage.translation?.translated_text).toBe('hello');
		expect(pending.size).toBe(0);
	});

	it('ignores blank translated text', () => {
		const pending = new Map<string, ChannelMessageTranslation>();
		const messages = [message('one')];

		const result = applyTranslationUpdate(messages, update('one', '   '), pending);

		expect(result.changed).toBe(false);
		expect(result.messages).toBe(messages);
		expect(pending.size).toBe(0);
	});

	it('replaces an older translation for the same message', () => {
		const pending = new Map<string, ChannelMessageTranslation>();
		const messages = [
			message('one', {
				source_language: 'ru',
				target_language: 'en',
				translated_text: 'old'
			})
		];

		const result = applyTranslationUpdate(messages, update('one', 'new'), pending);

		expect(result.changed).toBe(true);
		expect(result.messages[0].translation?.translated_text).toBe('new');
	});

	it('ignores late translations for deleted messages by default and allows them when opted in', () => {
		const pending = new Map<string, ChannelMessageTranslation>();
		const deleted = { ...message('del'), deleted: true };

		const ignored = applyTranslationUpdate([deleted], update('del', 'late'), pending, false);
		expect(ignored.changed).toBe(false);
		expect(ignored.messages[0].translation).toBeNull();
		expect(pending.size).toBe(0);

		pending.set('del', update('del', 'queued').translation);
		const attachedIgnored = attachPendingTranslation(deleted, pending, false);
		expect(attachedIgnored.translation).toBeNull();
		expect(pending.size).toBe(0);

		const allowed = applyTranslationUpdate([deleted], update('del', 'allowed'), pending, true);
		expect(allowed.changed).toBe(true);
		expect(allowed.messages[0].translation?.translated_text).toBe('allowed');

		pending.set('del', update('del', 'queued-allowed').translation);
		const attachedAllowed = attachPendingTranslation(deleted, pending, true);
		expect(attachedAllowed.translation?.translated_text).toBe('queued-allowed');
	});
});

describe('historical translation presentation', () => {
	it('preserves mixed notice positions and identity across translation updates and resets', () => {
		const notice: ChatTimelineEntry = {
			kind: 'system',
			index: 2,
			ts: '2026-11-14T19:00:00Z',
			message_id: 'one',
			broadcaster_user_id: '1',
			broadcaster_user_login: 'room',
			broadcaster_user_name: 'Room',
			icon: null,
			segments: [{ type: 'text', text: 'Notice' }]
		};
		const original: ChatTimelineEntry = { ...message('one'), kind: 'chat' };
		const buffer = new HistoryTranslationBuffer();
		const rows = buffer.reset<ChatTimelineEntry>([], [original, notice], 2);
		buffer.defer(original, update('one', 'translated').translation);
		const reset = buffer.reset(
			rows,
			[{ ...original, translation: update('one', 'reset result').translation }, notice],
			20
		);
		expect(reset[1]).toBe(notice);
		expect(reset[0].kind === 'chat' && reset[0].translation).toBeNull();
		const flushed = buffer.flush(reset, () => true);
		expect(flushed.messages[1]).toBe(notice);
		expect(
			flushed.messages[0].kind === 'chat' && flushed.messages[0].translation?.translated_text
		).toBe('reset result');
		const pending: PendingTranslations = new Map();
		const translated = applyTranslationUpdate(
			flushed.messages,
			update('one', 'new result'),
			pending
		);
		expect(translated.messages[1]).toBe(notice);
		expect(
			translated.messages[0].kind === 'chat' && translated.messages[0].translation?.translated_text
		).toBe('new result');
		pending.set(notice.message_id, update('one', 'late result').translation);
		expect(attachPendingTranslation(notice, pending)).toBe(notice);
		expect(pending.size).toBe(1);
		buffer.defer(original, update('one', 'deferred').translation);
		buffer.retain([notice]);
		expect(buffer.size).toBe(0);
	});
	function fixture() {
		const buffer = new HistoryTranslationBuffer();
		const messages = [message('one'), { ...message('two'), index: 2 }];
		buffer.reset([], messages, 2);
		return { buffer, messages };
	}

	it('keeps the initial history boundary across resets and displays cached translations on entry', () => {
		const buffer = new HistoryTranslationBuffer();
		const cached = message('cached', update('cached', 'already translated').translation);
		expect(buffer.reset([], [cached], 2)).toEqual([cached]);
		buffer.reset([cached], [cached, { ...message('live'), index: 3 }], 10);
		expect(buffer.isHistorical(cached)).toBe(true);
		expect(buffer.isHistorical({ index: 3 })).toBe(false);
		expect(buffer.size).toBe(0);
	});

	it('batches eligible rows while retaining visible translations separately from missing messages', () => {
		const { buffer, messages } = fixture();
		buffer.defer(messages[0], update('one', 'first').translation);
		buffer.defer(messages[1], update('two', 'second').translation);
		const result = buffer.flush(messages, (message) => message.message_id === 'one');
		expect(result.changed).toBe(true);
		expect(result.messages[0].translation?.translated_text).toBe('first');
		expect(result.messages[1]).toBe(messages[1]);
		expect(buffer.has('two')).toBe(true);
		expect(buffer.has('one')).toBe(false);
		expect(buffer.flush(result.messages, () => false).changed).toBe(false);
		expect(buffer.flush(result.messages, () => true).messages[1].translation?.translated_text).toBe(
			'second'
		);
		expect(buffer.size).toBe(0);
	});

	it('normalizes results, ignores blanks, and reveals only the latest deferred translation', () => {
		const { buffer, messages } = fixture();
		buffer.defer(messages[0], update('one', 'old').translation);
		buffer.defer(messages[0], update('one', ' latest ').translation);
		buffer.defer(messages[0], update('one', ' ').translation);
		expect(buffer.size).toBe(1);
		expect(buffer.flush(messages, () => true).messages[0].translation?.translated_text).toBe(
			'latest'
		);
	});

	it('drops a deferred replacement when a later update matches the displayed translation', () => {
		const { buffer } = fixture();
		const displayed = message('one', update('one', 'displayed').translation);
		buffer.defer(displayed, update('one', 'replacement').translation);
		buffer.defer(displayed, update('one', 'displayed').translation);
		expect(buffer.size).toBe(0);
	});

	it('preserves displayed originals through resets containing completed historical translations', () => {
		const { buffer, messages } = fixture();
		buffer.defer(messages[0], update('one', 'first result').translation);
		const live = { ...message('live'), index: 3 };
		const incoming = [
			message('one', update('one', 'snapshot result').translation),
			{ ...live, translation: update('live', 'live result').translation }
		];
		const reset = buffer.reset([...messages, live], incoming, 20);
		expect(reset[0].translation).toBeNull();
		expect(reset[1].translation?.translated_text).toBe('live result');
		expect(buffer.flush(reset, () => true).messages[0].translation?.translated_text).toBe(
			'snapshot result'
		);
	});

	it('retains deferred results through untranslated resets and removes evicted entries', () => {
		const { buffer, messages } = fixture();
		buffer.defer(messages[0], update('one', 'first').translation);
		buffer.defer(messages[1], update('two', 'second').translation);
		buffer.reset(messages, [messages[1]], 20);
		expect(buffer.has('one')).toBe(false);
		expect(buffer.has('two')).toBe(true);
		buffer.retain([]);
		expect(buffer.size).toBe(0);
	});

	it('clears all retained work and the history boundary on disposal', () => {
		const { buffer, messages } = fixture();
		buffer.defer(messages[0], update('one', 'deferred').translation);
		buffer.clear();
		expect(buffer.size).toBe(0);
		expect(buffer.isHistorical(messages[0])).toBe(false);
		expect(buffer.flush(messages, () => true).changed).toBe(false);
	});

	it.each([
		[-20, 0, true],
		[100, 120, true],
		[-20, 0.25, false],
		[99.75, 120, false],
		[-20, 120, false],
		[20, 40, false],
		[0, 0, false]
	])('treats a row spanning %s–%s as offscreen=%s', (top, bottom, expected) => {
		expect(isRowOutsideViewport({ top, bottom }, { top: 0, bottom: 100 })).toBe(expected);
	});

	it('waits for measurable geometry before revealing translations', () => {
		expect(isRowOutsideViewport({ top: 100, bottom: 120 }, { top: 0, bottom: 0 })).toBe(false);
	});

	it('drops deferred translations on moderation and skips deleted messages during flush/reset unless opted in', () => {
		const { buffer, messages } = fixture();
		buffer.defer(messages[0], update('one', 'deferred one').translation);
		buffer.defer(messages[1], update('two', 'deferred two').translation);
		buffer.drop((id) => id === 'one');
		expect(buffer.has('one')).toBe(false);
		expect(buffer.has('two')).toBe(true);

		const deletedTwo = { ...messages[1], deleted: true };
		const flushedOff = buffer.flush([messages[0], deletedTwo], () => true, false);
		expect(flushedOff.changed).toBe(false);
		expect(buffer.has('two')).toBe(false);

		buffer.defer(deletedTwo, update('two', 'deferred allowed').translation);
		const flushedOn = buffer.flush([messages[0], deletedTwo], () => true, true);
		expect(flushedOn.changed).toBe(true);
		expect(flushedOn.messages[1].translation?.translated_text).toBe('deferred allowed');

		const existing = {
			...messages[0],
			deleted: true,
			translation: update('one', 'pre-existing').translation
		};
		const reset = buffer.reset([messages[0]], [existing], 20, false);
		expect(reset[0].translation?.translated_text).toBe('pre-existing');
		expect(buffer.has('one')).toBe(false);
	});
});

function message(
	messageId: string,
	translation: ChannelMessageTranslation | null = null
): ChannelMessage {
	return {
		ts: '2026-06-07T00:00:00Z',
		broadcaster_user_id: 'broadcaster-id',
		broadcaster_user_name: 'Broadcaster',
		broadcaster_user_login: 'broadcaster',
		chatter_user_id: 'chatter-id',
		chatter_user_name: 'chatter',
		message_id: messageId,
		text: 'original',
		fragments: [{ Text: { index: 0, text: 'original' } }],
		message_type: 'text',
		badges: [],
		color: '#ffffff',
		translation,
		index: 1,
		channel_sequence: 7
	};
}

function update(messageId: string, translatedText: string): ChannelMessageTranslationUpdate {
	return {
		message_id: messageId,
		translation: {
			source_language: 'ru',
			target_language: 'en',
			translated_text: translatedText
		}
	};
}
