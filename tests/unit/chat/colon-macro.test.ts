import { describe, expect, it } from 'vitest';
import {
	applyEmoteCompletion,
	parseBareEmoteQuery,
	parseColonMacro,
	parseColonQuery
} from '#lib/chat/colon-macro.ts';

describe('parseColonMacro', () => {
	it('returns null for empty input', () => {
		expect(parseColonMacro('')).toBeNull();
	});

	it('returns null when there is no colon', () => {
		expect(parseColonMacro('hello world')).toBeNull();
	});

	it('returns null for one-character queries (regex requires \\w{2,})', () => {
		expect(parseColonMacro(':a')).toBeNull();
	});

	it('uses the configured minimum query length', () => {
		expect(parseColonMacro(':a', 1)).toBe('a');
		expect(parseColonMacro(':ab', 3)).toBeNull();
		expect(parseColonMacro(':abc', 3)).toBe('abc');
	});

	it('matches a colon-prefixed query at the start of the string', () => {
		expect(parseColonMacro(':foo')).toBe('foo');
	});

	it('matches a colon-prefixed query after whitespace', () => {
		expect(parseColonMacro('hello :foo')).toBe('foo');
	});

	it('returns null when the colon is glued to a preceding word (e.g. URL ports, time)', () => {
		expect(parseColonMacro('http://example.com:foo')).toBeNull();
		expect(parseColonMacro('12:30')).toBeNull();
	});

	it('returns null when the colon-query is not at the end', () => {
		expect(parseColonMacro(':foo bar')).toBeNull();
	});

	it('only returns the most recent colon-query', () => {
		expect(parseColonMacro(':first word :second')).toBe('second');
	});

	it('returns null for trailing non-word characters', () => {
		expect(parseColonMacro(':foo!')).toBeNull();
	});

	it('locks current ASCII-only \\w behavior - non-ASCII trailing chars do not match', () => {
		expect(parseColonMacro(':café')).toBeNull();
	});
});

describe('parseColonQuery', () => {
	it('matches mid-sentence at the caret and after opening punctuation', () => {
		expect(parseColonQuery('hello :ka world', 9)).toEqual({ query: 'ka', start: 6, end: 9 });
		expect(parseColonQuery('hi (:ka)', 7)).toEqual({ query: 'ka', start: 4, end: 7 });
		expect(parseColonQuery('say ":ka"', 8)).toEqual({ query: 'ka', start: 5, end: 8 });
	});

	it('rejects null/out-of-range carets, mid-word carets, doubled colons, and URLs', () => {
		expect(parseColonQuery(':ka', null)).toBeNull();
		expect(parseColonQuery(':ka', -1)).toBeNull();
		expect(parseColonQuery(':ka', 4)).toBeNull();
		expect(parseColonQuery('hi :kappa', 6)).toBeNull();
		expect(parseColonQuery(':kaé', 3)).toBeNull();
		expect(parseColonQuery('::ka', 4)).toBeNull();
		expect(parseColonQuery('https://example.com/(:ka', 24)).toBeNull();
		expect(parseColonQuery('www.example.com/(:ka', 20)).toBeNull();
	});
});

describe('parseBareEmoteQuery', () => {
	it('returns null for empty input, invalid caret, or queries below minimum length', () => {
		expect(parseBareEmoteQuery('', 0)).toBeNull();
		expect(parseBareEmoteQuery('ka', null)).toBeNull();
		expect(parseBareEmoteQuery('ka', -1)).toBeNull();
		expect(parseBareEmoteQuery('ka', 3)).toBeNull();
		expect(parseBareEmoteQuery('k', 1)).toBeNull();
		expect(parseBareEmoteQuery('hello   ', 8)).toBeNull();
	});

	it('matches ASCII word tokens at start, after whitespace, and mid-sentence at caret', () => {
		expect(parseBareEmoteQuery('ka', 2)).toEqual({ query: 'ka', start: 0, end: 2 });
		expect(parseBareEmoteQuery('hello ka_2', 10)).toEqual({ query: 'ka_2', start: 6, end: 10 });
		expect(parseBareEmoteQuery('hello ka world', 8)).toEqual({ query: 'ka', start: 6, end: 8 });
		expect(parseBareEmoteQuery('hi (ka)', 6)).toEqual({ query: 'ka', start: 4, end: 6 });
		expect(parseBareEmoteQuery('k', 1, 1)).toEqual({ query: 'k', start: 0, end: 1 });
	});

	it('rejects mid-word carets and tokens preceded by :, @, /, punctuation joins, or URLs', () => {
		expect(parseBareEmoteQuery('kappa', 2)).toBeNull();
		expect(parseBareEmoteQuery('kaé', 2)).toBeNull();
		expect(parseBareEmoteQuery(':ka', 3)).toBeNull();
		expect(parseBareEmoteQuery('@ka', 3)).toBeNull();
		expect(parseBareEmoteQuery('/ka', 3)).toBeNull();
		expect(parseBareEmoteQuery('foo-ka', 6)).toBeNull();
		expect(parseBareEmoteQuery('foo.ka', 6)).toBeNull();
		expect(parseBareEmoteQuery('https://example.com/ka', 22)).toBeNull();
		expect(parseBareEmoteQuery('https://example.com/(ka', 23)).toBeNull();
		expect(parseBareEmoteQuery('www.example.com/(ka', 19)).toBeNull();
		expect(parseBareEmoteQuery('café', 4)).toBeNull();
	});
});

describe('applyEmoteCompletion', () => {
	it('replaces the target range with emote name and trailing space at end of input', () => {
		expect(applyEmoteCompletion('hello ka', { start: 6, end: 8 }, 'Kappa')).toEqual({
			value: 'hello Kappa ',
			caret: 12,
			insertedText: 'Kappa '
		});
		expect(applyEmoteCompletion('hello :ka', { start: 6, end: 9 }, 'Kappa')).toEqual({
			value: 'hello Kappa ',
			caret: 12,
			insertedText: 'Kappa '
		});
	});

	it('omits duplicate trailing space when already followed by whitespace', () => {
		expect(applyEmoteCompletion('hello ka world', { start: 6, end: 8 }, 'Kappa')).toEqual({
			value: 'hello Kappa world',
			caret: 11,
			insertedText: 'Kappa'
		});
		expect(applyEmoteCompletion('hello :ka world', { start: 6, end: 9 }, 'Kappa')).toEqual({
			value: 'hello Kappa world',
			caret: 11,
			insertedText: 'Kappa'
		});
	});

	it('adds a trailing space before non-whitespace punctuation and preserves surrounding text', () => {
		expect(applyEmoteCompletion('hi (ka)', { start: 4, end: 6 }, 'Kappa')).toEqual({
			value: 'hi (Kappa )',
			caret: 10,
			insertedText: 'Kappa '
		});
	});
});
