export interface MentionQueryMatch {
	query: string;
	start: number;
	end: number;
}

export interface MentionCompletionResult {
	value: string;
	caret: number;
	insertedText: string;
}

const TRAILING_MENTION_RE = /@([\p{L}\p{N}_]+)$/u;
const LEADING_WORD_CHAR_RE = /^[\p{L}\p{N}_]/u;
const VALID_BEFORE_AT_RE = /[\s([{<"',;:!?]/;

export function parseMentionQuery(
	input: string,
	caret: number | null,
	minChars = 1
): MentionQueryMatch | null {
	if (caret === null || caret < 0 || caret > input.length) return null;
	const safeMinChars = Number.isFinite(minChars) && minChars > 0 ? Math.floor(minChars) : 1;

	const afterCaret = input.slice(caret);
	if (afterCaret.length > 0 && LEADING_WORD_CHAR_RE.test(afterCaret)) return null;

	const beforeCaret = input.slice(0, caret);
	const match = beforeCaret.match(TRAILING_MENTION_RE);
	if (!match) return null;

	const query = match[1];
	if (Array.from(query).length < safeMinChars) return null;

	const start = caret - match[0].length;
	if (start > 0) {
		const beforeAt = beforeCaret.slice(0, start);
		const prevChar = Array.from(beforeAt).at(-1);
		if (prevChar && !VALID_BEFORE_AT_RE.test(prevChar)) return null;
		const lastToken =
			beforeAt
				.split(/\s/)
				.at(-1)
				?.replace(/^[([{<'"]+/, '') ?? '';
		if (lastToken.includes('://') || lastToken.toLowerCase().startsWith('www.')) {
			return null;
		}
	}

	return { query, start, end: caret };
}

export function applyMentionCompletion(
	input: string,
	match: MentionQueryMatch,
	login: string
): MentionCompletionResult {
	const before = input.slice(0, match.start);
	const after = input.slice(match.end);
	const mention = `@${login.toLowerCase()}`;
	const insertedText = /^\s/.test(after) ? mention : `${mention} `;
	return {
		value: before + insertedText + after,
		caret: match.start + insertedText.length,
		insertedText
	};
}
