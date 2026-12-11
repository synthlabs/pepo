export interface EmoteQueryMatch {
	query: string;
	start: number;
	end: number;
}

export interface EmoteCompletionResult {
	value: string;
	caret: number;
	insertedText: string;
}

const TRAILING_COLON_RE = /:([A-Za-z0-9_]+)$/;
const TRAILING_WORD_RE = /([A-Za-z0-9_]+)$/;
const LEADING_WORD_CHAR_RE = /^[\p{L}\p{N}_]/u;
const VALID_BEFORE_EMOTE_RE = /[\s([{<"',;!?]/;

function safeMinimumChars(minChars: number): number {
	return Number.isFinite(minChars) && minChars > 0 ? Math.floor(minChars) : 2;
}

function hasValidTokenBoundary(beforeCaret: string, start: number): boolean {
	if (start === 0) return true;
	const beforeToken = beforeCaret.slice(0, start);
	const prevChar = Array.from(beforeToken).at(-1);
	if (!prevChar || !VALID_BEFORE_EMOTE_RE.test(prevChar)) return false;
	const lastToken =
		beforeToken
			.split(/\s/)
			.at(-1)
			?.replace(/^[([{<'"]+/, '') ?? '';
	if (lastToken.includes('://') || lastToken.toLowerCase().startsWith('www.')) {
		return false;
	}
	return true;
}

function parseEmoteToken(
	input: string,
	caret: number | null,
	pattern: RegExp,
	minChars: number
): EmoteQueryMatch | null {
	if (caret === null || caret < 0 || caret > input.length) return null;

	const afterCaret = input.slice(caret);
	if (afterCaret.length > 0 && LEADING_WORD_CHAR_RE.test(afterCaret)) return null;

	const beforeCaret = input.slice(0, caret);
	const match = beforeCaret.match(pattern);
	if (!match) return null;

	const query = match[1];
	if (query.length < safeMinimumChars(minChars)) return null;

	const start = caret - match[0].length;
	if (!hasValidTokenBoundary(beforeCaret, start)) return null;

	return { query, start, end: caret };
}

export function parseColonQuery(
	input: string,
	caret: number | null,
	minChars = 2
): EmoteQueryMatch | null {
	return parseEmoteToken(input, caret, TRAILING_COLON_RE, minChars);
}

export function parseColonMacro(input: string, minChars = 2): string | null {
	return parseColonQuery(input, input.length, minChars)?.query ?? null;
}

export function parseBareEmoteQuery(
	input: string,
	caret: number | null,
	minChars = 2
): EmoteQueryMatch | null {
	return parseEmoteToken(input, caret, TRAILING_WORD_RE, minChars);
}

export function applyEmoteCompletion(
	input: string,
	range: Pick<EmoteQueryMatch, 'start' | 'end'>,
	emoteName: string
): EmoteCompletionResult {
	const before = input.slice(0, range.start);
	const after = input.slice(range.end);
	const insertedText = /^\s/.test(after) ? emoteName : `${emoteName} `;
	return {
		value: before + insertedText + after,
		caret: range.start + insertedText.length,
		insertedText
	};
}
