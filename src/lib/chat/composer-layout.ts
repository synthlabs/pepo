export type ComposerLayoutMode =
	'inline-full' | 'inline-compact' | 'stacked-medium' | 'stacked-narrow';

export type ComposerStatusPlacement = 'inline' | 'above-actions';
export type ComposerStatusDensity = 'full' | 'compact' | 'summary';

export interface ComposerLayoutInput {
	containerWidth: number;
	hasStatuses: boolean;
	statusFullWidth: number;
	statusCompactWidth: number;
	actionsFullWidth: number;
	actionsCompactWidth: number;
	leadingWidth?: number;
	simpleMode?: boolean;
}

export interface ComposerLayoutState {
	mode: ComposerLayoutMode;
	statusPlacement: ComposerStatusPlacement;
	statusDensity: ComposerStatusDensity;
	sendCompact: boolean;
	showLeading: boolean;
}

export const COMPOSER_TEXTAREA_MAX_HEIGHT_PX = 112;

const CHROME_OVERHEAD_PX = 30;
const INLINE_GAP_PX = 8;
const LEADING_GAP_PX = 8;
const IDLE_COMPACT_SEND_WIDTH_PX = 520;
const IDLE_LEADING_WIDTH_PX = 460;
const INLINE_FULL_MIN_TEXT_PX = 420;
const INLINE_FULL_MIN_TEXT_RATIO = 0.55;
const INLINE_COMPACT_MIN_TEXT_PX = 340;
const INLINE_COMPACT_MIN_TEXT_RATIO = 0.52;
const STACKED_NARROW_WIDTH_PX = 440;
const STACKED_COMPACT_SEND_WIDTH_PX = 560;
const STACKED_LEADING_WIDTH_PX = 500;
const NARROW_SUMMARY_STATUS_RATIO = 0.42;

export function resolveComposerLayout({
	containerWidth,
	hasStatuses,
	statusFullWidth,
	statusCompactWidth,
	actionsFullWidth,
	leadingWidth = 0,
	simpleMode = false
}: ComposerLayoutInput): ComposerLayoutState {
	if (!Number.isFinite(containerWidth) || containerWidth <= 0) {
		return {
			mode: 'inline-full',
			statusPlacement: 'inline',
			statusDensity: 'full',
			sendCompact: false,
			showLeading: !simpleMode
		};
	}

	if (!hasStatuses) {
		return {
			mode: 'inline-full',
			statusPlacement: 'inline',
			statusDensity: 'full',
			sendCompact: containerWidth < IDLE_COMPACT_SEND_WIDTH_PX,
			showLeading: !simpleMode && containerWidth >= IDLE_LEADING_WIDTH_PX
		};
	}

	const leadingReserve = !simpleMode && leadingWidth > 0 ? leadingWidth + LEADING_GAP_PX : 0;

	const remainingFull =
		containerWidth -
		CHROME_OVERHEAD_PX -
		leadingReserve -
		statusFullWidth -
		INLINE_GAP_PX -
		actionsFullWidth;

	if (
		remainingFull >= Math.max(INLINE_FULL_MIN_TEXT_PX, containerWidth * INLINE_FULL_MIN_TEXT_RATIO)
	) {
		return {
			mode: 'inline-full',
			statusPlacement: 'inline',
			statusDensity: 'full',
			sendCompact: false,
			showLeading: !simpleMode
		};
	}

	const remainingCompact =
		containerWidth -
		CHROME_OVERHEAD_PX -
		leadingReserve -
		statusCompactWidth -
		INLINE_GAP_PX -
		actionsFullWidth;

	if (
		remainingCompact >=
		Math.max(INLINE_COMPACT_MIN_TEXT_PX, containerWidth * INLINE_COMPACT_MIN_TEXT_RATIO)
	) {
		return {
			mode: 'inline-compact',
			statusPlacement: 'inline',
			statusDensity: 'compact',
			sendCompact: false,
			showLeading: !simpleMode
		};
	}

	if (containerWidth >= STACKED_NARROW_WIDTH_PX) {
		return {
			mode: 'stacked-medium',
			statusPlacement: 'above-actions',
			statusDensity: 'compact',
			sendCompact: containerWidth < STACKED_COMPACT_SEND_WIDTH_PX,
			showLeading: !simpleMode && containerWidth >= STACKED_LEADING_WIDTH_PX
		};
	}

	const useSummary = statusCompactWidth > containerWidth * NARROW_SUMMARY_STATUS_RATIO;
	return {
		mode: 'stacked-narrow',
		statusPlacement: 'above-actions',
		statusDensity: useSummary ? 'summary' : 'compact',
		sendCompact: true,
		showLeading: false
	};
}

export function normalizeChatDraft(value: string): string {
	if (!/[\r\n]/.test(value)) return value;
	return value.replace(/\r\n?|\n/g, ' ');
}

export function normalizeChatDraftWithCaret(
	value: string,
	caret: number | null
): { value: string; caret: number | null } {
	if (!/[\r\n]/.test(value)) {
		return { value, caret };
	}
	const normalized = value.replace(/\r\n?|\n/g, ' ');
	if (caret === null) {
		return { value: normalized, caret: null };
	}
	const clampedCaret = Math.max(0, Math.min(caret, value.length));
	const prefix = value.slice(0, clampedCaret).replace(/\r\n?|\n/g, ' ');
	return { value: normalized, caret: prefix.length };
}
