import { describe, expect, it } from 'vitest';
import { applyMentionCompletion, parseMentionQuery } from '#lib/chat/mention-macro.ts';

describe('parseMentionQuery', () => {
	it('returns null for empty input, null/out-of-range caret, or bare @', () => {
		expect(parseMentionQuery('', 0)).toBeNull();
		expect(parseMentionQuery('@ma', null)).toBeNull();
		expect(parseMentionQuery('@ma', -1)).toBeNull();
		expect(parseMentionQuery('@ma', 4)).toBeNull();
		expect(parseMentionQuery('@', 1)).toBeNull();
		expect(parseMentionQuery('hello @', 7)).toBeNull();
	});

	it('matches 1+ character queries at start of input, after whitespace, and after opening punctuation', () => {
		expect(parseMentionQuery('@m', 2)).toEqual({ query: 'm', start: 0, end: 2 });
		expect(parseMentionQuery('hello @MaYa_2', 13)).toEqual({
			query: 'MaYa_2',
			start: 6,
			end: 13
		});
		expect(parseMentionQuery('hi (@ma)', 7)).toEqual({ query: 'ma', start: 4, end: 7 });
		expect(parseMentionQuery('say "@ma"', 8)).toEqual({ query: 'ma', start: 5, end: 8 });
	});

	it('matches Unicode display-name queries such as Korean and Cyrillic', () => {
		expect(parseMentionQuery('@마', 2)).toEqual({ query: '마', start: 0, end: 2 });
		expect(parseMentionQuery('hi @Мая', 7)).toEqual({ query: 'Мая', start: 3, end: 7 });
	});

	it('matches mid-sentence at the caret when followed by whitespace or punctuation', () => {
		expect(parseMentionQuery('hi @ma world', 6)).toEqual({ query: 'ma', start: 3, end: 6 });
		expect(parseMentionQuery('hi @ma, how are you', 6)).toEqual({
			query: 'ma',
			start: 3,
			end: 6
		});
	});

	it('rejects mid-word carets so editing inside an existing word does not trigger', () => {
		expect(parseMentionQuery('hi @maya', 6)).toBeNull();
		expect(parseMentionQuery('@ma_ya', 3)).toBeNull();
		expect(parseMentionQuery('@마야', 2)).toBeNull();
	});

	it('rejects emails, doubled @@, and URLs', () => {
		expect(parseMentionQuery('name@example', 12)).toBeNull();
		expect(parseMentionQuery('@@bad', 5)).toBeNull();
		expect(parseMentionQuery('https://example.com/@maya', 25)).toBeNull();
		expect(parseMentionQuery('https://example.com/(@maya', 26)).toBeNull();
		expect(parseMentionQuery('www.example.com/(@maya', 22)).toBeNull();
	});

	it('respects custom minimum character counts', () => {
		expect(parseMentionQuery('@a', 2, 2)).toBeNull();
		expect(parseMentionQuery('@ab', 3, 2)).toEqual({ query: 'ab', start: 0, end: 3 });
	});
});

describe('applyMentionCompletion', () => {
	it('inserts lowercase @login with a trailing space at the end of input', () => {
		const match = parseMentionQuery('hi @Ma', 6)!;
		expect(applyMentionCompletion('hi @Ma', match, 'MaYa_2')).toEqual({
			value: 'hi @maya_2 ',
			caret: 11,
			insertedText: '@maya_2 '
		});
	});

	it('omits the trailing space when already followed by whitespace', () => {
		const match = parseMentionQuery('hi @ma world', 6)!;
		expect(applyMentionCompletion('hi @ma world', match, 'Maya')).toEqual({
			value: 'hi @maya world',
			caret: 8,
			insertedText: '@maya'
		});
	});

	it('adds a trailing space before non-whitespace punctuation and preserves surrounding text', () => {
		const match = parseMentionQuery('hi (@ma)', 7)!;
		expect(applyMentionCompletion('hi (@ma)', match, 'maya')).toEqual({
			value: 'hi (@maya )',
			caret: 10,
			insertedText: '@maya '
		});
	});
});
