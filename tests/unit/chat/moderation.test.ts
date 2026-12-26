import { describe, expect, it } from 'vitest';
import type { ChatTimelineEntry, ModerationEvent } from '#lib/bindings.ts';
import {
	applyModerationToEntries,
	filterVisibleEntries,
	hasVisibleTranslation
} from '#lib/chat/moderation.ts';

function chat(
	index: number,
	id: string,
	overrides: Partial<Extract<ChatTimelineEntry, { kind: 'chat' }>> = {}
): Extract<ChatTimelineEntry, { kind: 'chat' }> {
	return {
		kind: 'chat',
		ts: '2026-12-25T12:00:00Z',
		broadcaster_user_id: 'c1',
		broadcaster_user_name: 'Alpha',
		broadcaster_user_login: 'alpha',
		chatter_user_id: 'u1',
		chatter_user_login: 'alice',
		chatter_user_name: 'Alice',
		message_id: id,
		text: `msg ${id}`,
		fragments: [{ Text: { index: 0, text: `msg ${id}` } }],
		message_type: 'text',
		badges: [],
		color: '#ffffff',
		translation: null,
		index,
		channel_sequence: index,
		deleted: false,
		...overrides
	};
}

function notice(index: number, id: string, channelId = 'c1', login = 'alpha'): ChatTimelineEntry {
	return {
		kind: 'system',
		index,
		ts: '2026-12-25T12:00:01Z',
		message_id: id,
		broadcaster_user_id: channelId,
		broadcaster_user_login: login,
		broadcaster_user_name: login,
		segments: [{ type: 'text', text: 'Moderation notice' }],
		icon: 'info'
	};
}

function modEvent(
	action: ModerationEvent['action'],
	overrides: Partial<ModerationEvent> = {}
): ModerationEvent {
	return {
		notification_id: 'mod-1',
		ts: '2026-12-25T12:00:02Z',
		broadcaster_user_id: 'c1',
		broadcaster_user_login: 'alpha',
		broadcaster_user_name: 'Alpha',
		action,
		...overrides
	};
}

describe('chat moderation helpers', () => {
	it('marks only the matching single chat message deleted and preserves identity for untouched entries', () => {
		const entries: ChatTimelineEntry[] = [
			chat(1, 'm1'),
			chat(2, 'm2', { chatter_user_id: 'u2', chatter_user_login: 'bob' }),
			notice(3, 'm2'),
			chat(4, 'm2', { broadcaster_user_id: 'c2', broadcaster_user_login: 'beta' })
		];

		const first = applyModerationToEntries(
			entries,
			modEvent({
				type: 'message_deleted',
				target: { user_id: 'u2', login: 'bob', display_name: 'Bob' },
				message_id: 'm2'
			}),
			{ clearOnChatCleared: false }
		);

		expect(first.changed).toBe(true);
		expect(first.newlyDeletedCount).toBe(1);
		expect(first.affectedMessageIds).toEqual(['m2']);
		expect(first.affectedIndices).toEqual([2]);
		expect(first.entries[0]).toBe(entries[0]);
		expect(first.entries[1].kind === 'chat' && first.entries[1].deleted).toBe(true);
		expect(first.entries[2]).toBe(entries[2]);
		expect(first.entries[3]).toBe(entries[3]);

		// Applying the same delete again is idempotent.
		const second = applyModerationToEntries(
			first.entries,
			modEvent({
				type: 'message_deleted',
				target: { user_id: 'u2', login: 'bob', display_name: 'Bob' },
				message_id: 'm2'
			}),
			{ clearOnChatCleared: false }
		);
		expect(second.changed).toBe(false);
		expect(second.newlyDeletedCount).toBe(0);
		expect(second.entries).toBe(first.entries);
	});

	it('marks all matching user chat messages deleted with id-first and login fallback without touching notices or other rooms', () => {
		const entries: ChatTimelineEntry[] = [
			chat(1, 'm1', { chatter_user_id: 'u1', chatter_user_login: 'alice' }),
			chat(2, 'm2', { chatter_user_id: '', chatter_user_login: 'ALICE' }),
			chat(3, 'm3', { chatter_user_id: 'u2', chatter_user_login: 'bob' }),
			notice(4, 'sys1'),
			chat(5, 'm4', {
				broadcaster_user_id: 'c2',
				broadcaster_user_login: 'beta',
				chatter_user_id: 'u1',
				chatter_user_login: 'alice'
			})
		];

		const result = applyModerationToEntries(
			entries,
			modEvent({
				type: 'user_messages_cleared',
				target: { user_id: 'u1', login: 'alice', display_name: 'Alice' }
			}),
			{ clearOnChatCleared: false }
		);

		expect(result.changed).toBe(true);
		expect(result.newlyDeletedCount).toBe(2);
		expect(result.affectedMessageIds).toEqual(['m1', 'm2']);
		expect(result.entries[0].kind === 'chat' && result.entries[0].deleted).toBe(true);
		expect(result.entries[1].kind === 'chat' && result.entries[1].deleted).toBe(true);
		expect(result.entries[2]).toBe(entries[2]);
		expect(result.entries[3]).toBe(entries[3]);
		expect(result.entries[4]).toBe(entries[4]);
	});

	it('ignores chat_cleared when opt-in is off and clears chat plus notices in that channel when on', () => {
		const entries: ChatTimelineEntry[] = [
			chat(1, 'm1'),
			notice(2, 'sys1'),
			chat(3, 'm2', { broadcaster_user_id: 'c2', broadcaster_user_login: 'beta' })
		];

		const ignored = applyModerationToEntries(entries, modEvent({ type: 'chat_cleared' }), {
			clearOnChatCleared: false
		});
		expect(ignored.changed).toBe(false);
		expect(ignored.clearedChannel).toBe(false);
		expect(ignored.entries).toBe(entries);

		const cleared = applyModerationToEntries(entries, modEvent({ type: 'chat_cleared' }), {
			clearOnChatCleared: true
		});
		expect(cleared.changed).toBe(true);
		expect(cleared.clearedChannel).toBe(true);
		expect(cleared.removedEntries).toEqual([entries[0], entries[1]]);
		expect(cleared.entries).toEqual([entries[2]]);
	});

	it('filters deleted chat messages only in remove mode and computes visible translation state', () => {
		const translatedDeleted = chat(1, 'm1', {
			deleted: true,
			translation: { source_language: 'ru', target_language: 'en', translated_text: 'hi' }
		});
		const kept = chat(2, 'm2');
		const sys = notice(3, 'sys1');
		const entries: ChatTimelineEntry[] = [translatedDeleted, kept, sys];

		expect(filterVisibleEntries(entries, 'muted')).toBe(entries);
		expect(filterVisibleEntries(entries, 'marker')).toBe(entries);
		expect(filterVisibleEntries(entries, 'remove')).toEqual([kept, sys]);

		const revealed = new Set<number>([1]);
		expect(hasVisibleTranslation(translatedDeleted, 'muted', new Set())).toBe(true);
		expect(hasVisibleTranslation(translatedDeleted, 'marker', new Set())).toBe(false);
		expect(hasVisibleTranslation(translatedDeleted, 'marker', revealed)).toBe(true);
		expect(hasVisibleTranslation(translatedDeleted, 'remove', revealed)).toBe(false);
	});
});
