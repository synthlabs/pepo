import { describe, expect, it } from 'vitest';
import { roomHistoryKey, SentMessageHistoryStore } from '#lib/chat/sent-history.ts';

describe('roomHistoryKey', () => {
	it('normalizes provider and channel casing and surrounding whitespace', () => {
		expect(roomHistoryKey('Twitch', 'Maya')).toBe('twitch:maya');
		expect(roomHistoryKey(' twitch ', '  MaYa  ')).toBe('twitch:maya');
	});
});

describe('SentMessageHistoryStore & SentHistoryNavigator', () => {
	it('is an unhandled no-op when history is empty', () => {
		const store = new SentMessageHistoryStore();
		const nav = store.createNavigator('twitch:maya');

		expect(nav.previous('')).toEqual({ handled: false, value: null });
		expect(nav.previous('unsent draft')).toEqual({ handled: false, value: null });
		expect(nav.next()).toEqual({ handled: false, value: null });
	});

	it('traverses newest-to-oldest with previous() and back to empty with next()', () => {
		const store = new SentMessageHistoryStore();
		store.record('twitch:maya', 'one');
		store.record('twitch:maya', 'two');
		store.record('twitch:maya', 'three');

		const nav = store.createNavigator('twitch:maya');

		expect(nav.previous('')).toEqual({ handled: true, value: 'three' });
		expect(nav.previous('three')).toEqual({ handled: true, value: 'two' });
		expect(nav.previous('two')).toEqual({ handled: true, value: 'one' });
		// Clamping at oldest entry is handled without clobbering the current value.
		expect(nav.previous('one')).toEqual({ handled: true, value: null });

		expect(nav.next()).toEqual({ handled: true, value: 'two' });
		expect(nav.next()).toEqual({ handled: true, value: 'three' });
		expect(nav.next()).toEqual({ handled: true, value: '' });
		expect(nav.next()).toEqual({ handled: false, value: null });
	});

	it('saves an unsent draft on entry and restores it when stepping past newest', () => {
		const store = new SentMessageHistoryStore();
		store.record('twitch:maya', 'first');
		store.record('twitch:maya', 'second');

		const nav = store.createNavigator('twitch:maya');

		expect(nav.previous('work in progress')).toEqual({ handled: true, value: 'second' });
		expect(nav.previous('second')).toEqual({ handled: true, value: 'first' });
		expect(nav.next()).toEqual({ handled: true, value: 'second' });
		expect(nav.next()).toEqual({ handled: true, value: 'work in progress' });
		expect(nav.next()).toEqual({ handled: false, value: null });

		// Entering again captures the new unsent draft.
		expect(nav.previous('updated draft')).toEqual({ handled: true, value: 'second' });
		expect(nav.next()).toEqual({ handled: true, value: 'updated draft' });
	});

	it('discards unsubmitted edits on Up/Down without mutating stored history', () => {
		const store = new SentMessageHistoryStore();
		store.record('twitch:maya', 'one');
		store.record('twitch:maya', 'two');

		const nav = store.createNavigator('twitch:maya');

		expect(nav.previous('draft')).toEqual({ handled: true, value: 'two' });
		// User edits 'two' -> 'two edited', then presses Up.
		expect(nav.previous('two edited')).toEqual({ handled: true, value: 'one' });
		// Pressing Down returns the original untouched 'two'.
		expect(nav.next()).toEqual({ handled: true, value: 'two' });
		// Pressing Down again restores original 'draft'.
		expect(nav.next()).toEqual({ handled: true, value: 'draft' });
		expect(store.entries('twitch:maya')).toEqual(['one', 'two']);
	});

	it('collapses consecutive identical sends, preserves non-consecutive duplicates, and ignores empty messages', () => {
		const store = new SentMessageHistoryStore();
		store.record('twitch:maya', '');
		store.record('', 'ignored');
		store.record('twitch:maya', 'LUL');
		store.record('twitch:maya', 'LUL');
		store.record('twitch:maya', 'KEKW');
		store.record('twitch:maya', 'LUL');
		store.record('twitch:maya', 'LUL ');

		expect(store.entries('twitch:maya')).toEqual(['LUL', 'KEKW', 'LUL', 'LUL ']);
	});

	it('retains history without an entry cap', () => {
		const store = new SentMessageHistoryStore();
		for (let i = 1; i <= 250; i += 1) {
			store.record('twitch:maya', `msg-${i}`);
		}
		expect(store.entries('twitch:maya')).toHaveLength(250);
		expect(store.entries('twitch:maya')[0]).toBe('msg-1');
		expect(store.entries('twitch:maya')[249]).toBe('msg-250');
	});

	it('isolates history per channel and survives new navigator instances', () => {
		const store = new SentMessageHistoryStore();
		store.record('twitch:maya', 'maya-1');
		store.record('twitch:other', 'other-1');

		const otherNav = store.createNavigator('twitch:other');
		expect(otherNav.previous('')).toEqual({ handled: true, value: 'other-1' });
		expect(otherNav.previous('other-1')).toEqual({ handled: true, value: null });

		const mayaNav = store.createNavigator('twitch:maya');
		expect(mayaNav.previous('')).toEqual({ handled: true, value: 'maya-1' });
		expect(mayaNav.next()).toEqual({ handled: true, value: '' });
	});

	it('resets cursor and saved draft on explicit reset() and invalidates active navigators on clear()', () => {
		const store = new SentMessageHistoryStore();
		store.record('twitch:maya', 'first');
		store.record('twitch:maya', 'second');

		const nav = store.createNavigator('twitch:maya');
		expect(nav.previous('draft')).toEqual({ handled: true, value: 'second' });

		nav.reset();
		expect(nav.next()).toEqual({ handled: false, value: null });
		expect(nav.previous('new draft')).toEqual({ handled: true, value: 'second' });

		store.clear();
		expect(store.entries('twitch:maya')).toEqual([]);
		expect(nav.next()).toEqual({ handled: false, value: null });
		expect(nav.previous('after clear')).toEqual({ handled: false, value: null });

		store.record('twitch:maya', 'fresh');
		expect(nav.previous('after clear')).toEqual({ handled: true, value: 'fresh' });
		expect(nav.next()).toEqual({ handled: true, value: 'after clear' });
	});
});
