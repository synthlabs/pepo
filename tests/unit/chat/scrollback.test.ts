import { describe, expect, it } from 'vitest';
import type { ChatTimelineEntry } from '#lib/bindings.ts';
import { showDividerAfter } from '#lib/chat/history-boundary.ts';
import {
	MIN_SCROLLBACK_TRIGGER_PX,
	computeEffectiveHistoryTotal,
	formatHistoryCount,
	preparePrependedEntries,
	resolveBeforeCursor,
	scrollbackTriggerThresholdPx,
	shouldShowBeginningOfHistory
} from '#lib/chat/scrollback.ts';

function chatEntry(
	index: number,
	messageId: string,
	channelSequence = 0,
	ts = '2026-12-27T12:00:00Z'
): Extract<ChatTimelineEntry, { kind: 'chat' }> {
	return {
		kind: 'chat',
		ts,
		broadcaster_user_id: 'c1',
		broadcaster_user_name: 'Room',
		broadcaster_user_login: 'room',
		chatter_user_id: 'u1',
		chatter_user_login: 'maya',
		chatter_user_name: 'Maya',
		message_id: messageId,
		text: messageId,
		fragments: [{ Text: { index: 0, text: messageId } }],
		message_type: 'text',
		badges: [],
		color: '#9146ff',
		translation: null,
		index,
		channel_sequence: channelSequence
	};
}

function systemEntry(
	index: number,
	messageId: string,
	ts = '2026-12-27T12:00:00Z'
): ChatTimelineEntry {
	return {
		kind: 'system',
		index,
		ts,
		message_id: messageId,
		broadcaster_user_id: 'c1',
		broadcaster_user_login: 'room',
		broadcaster_user_name: 'Room',
		segments: [{ type: 'text', text: messageId }],
		icon: 'info'
	};
}

describe('scrollback pagination helpers', () => {
	it('assigns strictly ascending negative indices, preserves channel_sequence parity, deduplicates, and keeps HistoryBoundary intact', () => {
		const existing: ChatTimelineEntry[] = [
			chatEntry(1, 'm4', 0),
			systemEntry(2, 'sys2'),
			chatEntry(3, 'm5', 1),
			chatEntry(4, 'm6-live', 2)
		];
		const boundary = { cursor: 3, hasHistory: true };

		// Page 1 contains duplicate m4, duplicate within page, a system row, and 2 older chats.
		const page1 = preparePrependedEntries(
			[
				chatEntry(0, 'm2', 0),
				systemEntry(0, 'sys1'),
				chatEntry(0, 'm3', 0),
				chatEntry(0, 'm3', 0),
				chatEntry(0, 'm4', 0)
			],
			existing,
			0
		);
		expect(page1.nextPrependIndex).toBe(-3);
		expect(page1.entries.map((entry) => [entry.message_id, entry.index])).toEqual([
			['m2', -3],
			['sys1', -2],
			['m3', -1]
		]);
		// Existing oldest chat had channel_sequence 0 -> m3 gets -1 (odd), m2 gets -2 (even).
		expect(
			page1.entries.filter((entry) => entry.kind === 'chat').map((entry) => entry.channel_sequence)
		).toEqual([-2, -1]);

		const afterPage1 = [...page1.entries, ...existing];
		// Every adjacent pair of chat rows alternates parity cleanly across the seam.
		const chatParities1 = afterPage1
			.filter((entry) => entry.kind === 'chat')
			.map((entry) => Math.abs(entry.channel_sequence % 2));
		expect(chatParities1).toEqual([0, 1, 0, 1, 0]);

		// HistoryBoundary stays anchored immediately after m5 (index 3), before m6-live (index 4).
		expect(
			afterPage1.map((_, position) => showDividerAfter(afterPage1, position, boundary, true))
		).toEqual([false, false, false, false, false, true, false]);

		// Page 2 prepends even older entry -> continues monotonically below -3.
		const page2 = preparePrependedEntries(
			[chatEntry(0, 'm1', 0)],
			afterPage1,
			page1.nextPrependIndex
		);
		expect(page2.nextPrependIndex).toBe(-4);
		expect(page2.entries[0].index).toBe(-4);
		expect(page2.entries[0].kind === 'chat' && page2.entries[0].channel_sequence).toBe(-3);
	});

	it('resolves entry_id cursor first and falls back to message cursor when oldestCursor is null', () => {
		const oldest = chatEntry(10, 'msg-10', 4, '2026-12-27T12:10:00Z');
		expect(resolveBeforeCursor(42, oldest)).toEqual({ type: 'entry_id', entry_id: 42 });
		expect(resolveBeforeCursor(null, oldest)).toEqual({
			type: 'message',
			kind: 'chat',
			message_id: 'msg-10',
			ts: '2026-12-27T12:10:00Z',
			broadcaster_id: 'c1'
		});
		expect(resolveBeforeCursor(null, systemEntry(11, 'sys-11', '2026-12-27T12:11:00Z'))).toEqual({
			type: 'message',
			kind: 'system',
			message_id: 'sys-11',
			ts: '2026-12-27T12:11:00Z',
			broadcaster_id: 'c1'
		});
		expect(resolveBeforeCursor(null, undefined)).toBeNull();
	});

	it('computes effective persisted history totals and formats loaded vs total counts', () => {
		const base = {
			persistenceActive: true,
			persistedTotalCount: 1240,
			persistedDeletedCount: 15,
			deletedDisplayMode: 'muted' as const,
			hasMore: true,
			loadingOlder: false,
			visibleCount: 100
		};
		expect(computeEffectiveHistoryTotal(base)).toBe(1240);
		expect(computeEffectiveHistoryTotal({ ...base, deletedDisplayMode: 'remove' })).toBe(1225);
		expect(computeEffectiveHistoryTotal({ ...base, hasMore: false, visibleCount: 14 })).toBe(14);
		expect(computeEffectiveHistoryTotal({ ...base, persistenceActive: false })).toBeNull();
		expect(computeEffectiveHistoryTotal({ ...base, persistedTotalCount: null })).toBeNull();
		// Never reports a total lower than currently visible entries.
		expect(
			computeEffectiveHistoryTotal({
				...base,
				persistedTotalCount: 20,
				persistedDeletedCount: 15,
				deletedDisplayMode: 'remove',
				visibleCount: 12
			})
		).toBe(12);

		expect(formatHistoryCount(14, null)).toBe('14');
		expect(formatHistoryCount(14, 14)).toBe('14');
		expect(formatHistoryCount(100, 1240)).toBe(
			`${(100).toLocaleString()} / ${(1240).toLocaleString()}`
		);
	});

	it('computes scrollback trigger threshold and beginning-of-history visibility rules', () => {
		expect(scrollbackTriggerThresholdPx(200)).toBe(MIN_SCROLLBACK_TRIGGER_PX);
		expect(scrollbackTriggerThresholdPx(640)).toBe(640);
		expect(scrollbackTriggerThresholdPx(640, 120)).toBe(120);

		const base = {
			hasLoader: true,
			persistenceSupported: true,
			persistenceEnabled: true,
			loadingOlder: false,
			loadError: null,
			hasMore: false,
			visibleCount: 5,
			loadedAnyOlderPage: false,
			initialFilledLimit: false
		};
		// Hidden on fresh/short rooms that never hit message_limit or loaded an older page.
		expect(shouldShowBeginningOfHistory(base)).toBe(false);
		expect(shouldShowBeginningOfHistory({ ...base, loadedAnyOlderPage: true })).toBe(true);
		expect(shouldShowBeginningOfHistory({ ...base, initialFilledLimit: true })).toBe(true);
		expect(shouldShowBeginningOfHistory({ ...base, loadedAnyOlderPage: true, hasMore: true })).toBe(
			false
		);
		expect(
			shouldShowBeginningOfHistory({ ...base, loadedAnyOlderPage: true, persistenceEnabled: false })
		).toBe(false);
		expect(
			shouldShowBeginningOfHistory({ ...base, loadedAnyOlderPage: true, loadError: 'boom' })
		).toBe(false);
	});
});
