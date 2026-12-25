import { describe, expect, it } from 'vitest';
import {
	normalizeChatDraft,
	normalizeChatDraftWithCaret,
	resolveComposerLayout
} from '#lib/chat/composer-layout.ts';

describe('resolveComposerLayout', () => {
	it('defaults cleanly to inline-full before container width is measured', () => {
		expect(
			resolveComposerLayout({
				containerWidth: 0,
				hasStatuses: true,
				statusFullWidth: 220,
				statusCompactWidth: 120,
				actionsFullWidth: 112,
				actionsCompactWidth: 68
			})
		).toEqual({
			mode: 'inline-full',
			statusPlacement: 'inline',
			statusDensity: 'full',
			sendCompact: false,
			showLeading: true
		});
	});

	it('keeps Day-1 idle layout on a single row and compacts Send below 520px', () => {
		const wide = resolveComposerLayout({
			containerWidth: 1052,
			hasStatuses: false,
			statusFullWidth: 0,
			statusCompactWidth: 0,
			actionsFullWidth: 112,
			actionsCompactWidth: 68
		});
		expect(wide).toEqual({
			mode: 'inline-full',
			statusPlacement: 'inline',
			statusDensity: 'full',
			sendCompact: false,
			showLeading: true
		});

		const narrow = resolveComposerLayout({
			containerWidth: 352,
			hasStatuses: false,
			statusFullWidth: 0,
			statusCompactWidth: 0,
			actionsFullWidth: 112,
			actionsCompactWidth: 68
		});
		expect(narrow).toEqual({
			mode: 'inline-full',
			statusPlacement: 'inline',
			statusDensity: 'full',
			sendCompact: true,
			showLeading: false
		});
	});

	it('steps through wide full -> standard compact -> medium stacked -> narrow stacked', () => {
		const base = {
			hasStatuses: true,
			statusFullWidth: 230,
			statusCompactWidth: 120,
			actionsFullWidth: 112,
			actionsCompactWidth: 68,
			leadingWidth: 32
		};

		// Wide: full statuses inline on a single row
		expect(resolveComposerLayout({ ...base, containerWidth: 1052 })).toEqual({
			mode: 'inline-full',
			statusPlacement: 'inline',
			statusDensity: 'full',
			sendCompact: false,
			showLeading: true
		});

		// Standard (~820px window / 772px chat col): shrinks statuses to medium inline instead of stacking
		expect(resolveComposerLayout({ ...base, containerWidth: 772 })).toEqual({
			mode: 'inline-compact',
			statusPlacement: 'inline',
			statusDensity: 'compact',
			sendCompact: false,
			showLeading: true
		});

		// Medium (~600px window / 552px chat col): slides statuses above Emote + Send
		expect(resolveComposerLayout({ ...base, containerWidth: 552 })).toEqual({
			mode: 'stacked-medium',
			statusPlacement: 'above-actions',
			statusDensity: 'compact',
			sendCompact: true,
			showLeading: true
		});

		// Narrow (~400px window / 352px chat col): two-row right cluster, icon-only Send, hides leading badges
		expect(resolveComposerLayout({ ...base, containerWidth: 352 })).toEqual({
			mode: 'stacked-narrow',
			statusPlacement: 'above-actions',
			statusDensity: 'compact',
			sendCompact: true,
			showLeading: false
		});
	});

	it('protects text column width on wide screens when 5 full statuses + counter are active', () => {
		const layout = resolveComposerLayout({
			containerWidth: 1052,
			hasStatuses: true,
			statusFullWidth: 365,
			statusCompactWidth: 185,
			actionsFullWidth: 168,
			actionsCompactWidth: 124,
			leadingWidth: 32
		});
		expect(layout.mode).toBe('inline-compact');
		expect(layout.statusPlacement).toBe('inline');
		expect(layout.statusDensity).toBe('compact');
	});

	it('switches narrow statuses to summary density when compact statuses exceed 42% of width', () => {
		const layout = resolveComposerLayout({
			containerWidth: 352,
			hasStatuses: true,
			statusFullWidth: 365,
			statusCompactWidth: 185,
			actionsFullWidth: 112,
			actionsCompactWidth: 68
		});
		expect(layout).toEqual({
			mode: 'stacked-narrow',
			statusPlacement: 'above-actions',
			statusDensity: 'summary',
			sendCompact: true,
			showLeading: false
		});
	});

	it('hides leading badges in simple mode across all widths', () => {
		const wide = resolveComposerLayout({
			containerWidth: 1052,
			hasStatuses: true,
			statusFullWidth: 200,
			statusCompactWidth: 110,
			actionsFullWidth: 112,
			actionsCompactWidth: 68,
			leadingWidth: 32,
			simpleMode: true
		});
		expect(wide.showLeading).toBe(false);
	});
});

describe('normalizeChatDraft', () => {
	it('returns strings without line breaks unchanged', () => {
		expect(normalizeChatDraft('hello chat')).toBe('hello chat');
	});

	it('flattens LF, CRLF, and CR sequences into single spaces', () => {
		expect(normalizeChatDraft('line one\nline two\r\nline three\rline four')).toBe(
			'line one line two line three line four'
		);
	});

	it('adjusts caret offset when CRLF collapses from two characters to one space', () => {
		expect(normalizeChatDraftWithCaret('ab\r\ncd', 5)).toEqual({
			value: 'ab cd',
			caret: 4
		});
		expect(normalizeChatDraftWithCaret('ab\ncd', 4)).toEqual({
			value: 'ab cd',
			caret: 4
		});
		expect(normalizeChatDraftWithCaret('plain', 3)).toEqual({
			value: 'plain',
			caret: 3
		});
	});
});
