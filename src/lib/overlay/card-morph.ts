import { prefersReducedMotion } from '$lib/motion.svelte';

export { prefersReducedMotion };

export interface MorphRect {
	left: number;
	top: number;
	width: number;
	height: number;
}

export interface MorphHandle {
	cancel: () => void;
}

export interface CardMorphOptions {
	cardEl: HTMLElement;
	innerEl: HTMLElement;
	scrimEl?: HTMLElement | null;
	fromRect: MorphRect | null;
	targetRect: MorphRect | null;
	onComplete: () => void;
}

export const CARD_EXPAND_DURATION_MS = 360;
export const CARD_EXPAND_EASING = 'cubic-bezier(0.4, 0, 0.2, 1)';
export const CARD_COLLAPSE_DURATION_MS = 260;
export const CARD_COLLAPSE_EASING = 'cubic-bezier(0.4, 0, 0.2, 1)';
export const OVERLAY_CLOSE_ANCHOR_SIZE_PX = 36;
const SCRIM_FADE_DURATION_MS = 220;
const INNER_REVEAL_DURATION_MS = 220;
const INNER_REVEAL_DELAY_MS = 120;
const INNER_DISMISS_DURATION_MS = 130;
const FALLBACK_FADE_DURATION_MS = 200;

export function createCornerAnchorRect(options: {
	left: number;
	bottom: number;
	size?: number;
}): MorphRect {
	const size = options.size ?? OVERLAY_CLOSE_ANCHOR_SIZE_PX;
	return {
		left: options.left,
		top: options.bottom - size,
		width: size,
		height: size
	};
}

export function captureElementRect(el: HTMLElement | null | undefined): MorphRect | null {
	if (!el || !el.isConnected) return null;
	const rect = el.getBoundingClientRect();
	if (rect.width <= 0 || rect.height <= 0) return null;
	return {
		left: rect.left,
		top: rect.top,
		width: rect.width,
		height: rect.height
	};
}

function lockCardGeometry(cardEl: HTMLElement, innerEl: HTMLElement, rect: MorphRect): () => void {
	const prevCard = {
		position: cardEl.style.position,
		zIndex: cardEl.style.zIndex,
		margin: cardEl.style.margin,
		left: cardEl.style.left,
		top: cardEl.style.top,
		width: cardEl.style.width,
		height: cardEl.style.height
	};
	const prevInner = {
		width: innerEl.style.width,
		height: innerEl.style.height,
		flexShrink: innerEl.style.flexShrink
	};

	cardEl.style.position = 'fixed';
	cardEl.style.zIndex = '40';
	cardEl.style.margin = '0';
	cardEl.style.left = `${rect.left}px`;
	cardEl.style.top = `${rect.top}px`;
	cardEl.style.width = `${rect.width}px`;
	cardEl.style.height = `${rect.height}px`;

	// Lock inner dimensions during flight so @container queries never reflow mid-morph.
	innerEl.style.width = `${rect.width}px`;
	innerEl.style.height = `${rect.height}px`;
	innerEl.style.flexShrink = '0';

	return () => {
		cardEl.style.position = prevCard.position;
		cardEl.style.zIndex = prevCard.zIndex;
		cardEl.style.margin = prevCard.margin;
		cardEl.style.left = prevCard.left;
		cardEl.style.top = prevCard.top;
		cardEl.style.width = prevCard.width;
		cardEl.style.height = prevCard.height;

		innerEl.style.width = prevInner.width;
		innerEl.style.height = prevInner.height;
		innerEl.style.flexShrink = prevInner.flexShrink;
	};
}

export function runCardExpandMorph(options: CardMorphOptions): MorphHandle {
	const { cardEl, innerEl, scrimEl, fromRect, targetRect, onComplete } = options;
	if (prefersReducedMotion() || typeof cardEl.animate !== 'function' || !targetRect) {
		onComplete();
		return { cancel() {} };
	}

	let cancelled = false;
	const animations: Animation[] = [];
	const releaseLock = fromRect ? lockCardGeometry(cardEl, innerEl, targetRect) : () => {};

	if (scrimEl && typeof scrimEl.animate === 'function') {
		animations.push(
			scrimEl.animate([{ opacity: 0 }, { opacity: 1 }], {
				duration: SCRIM_FADE_DURATION_MS,
				easing: 'ease-out'
			})
		);
	}

	if (fromRect) {
		animations.push(
			cardEl.animate(
				[
					{
						left: `${fromRect.left}px`,
						top: `${fromRect.top}px`,
						width: `${fromRect.width}px`,
						height: `${fromRect.height}px`
					},
					{
						left: `${targetRect.left}px`,
						top: `${targetRect.top}px`,
						width: `${targetRect.width}px`,
						height: `${targetRect.height}px`
					}
				],
				{
					duration: CARD_EXPAND_DURATION_MS,
					easing: CARD_EXPAND_EASING
				}
			)
		);
		if (typeof innerEl.animate === 'function') {
			animations.push(
				innerEl.animate(
					[
						{ opacity: 0, transform: 'translateY(6px)' },
						{ opacity: 1, transform: 'translateY(0)' }
					],
					{
						duration: INNER_REVEAL_DURATION_MS,
						delay: INNER_REVEAL_DELAY_MS,
						fill: 'backwards',
						easing: 'ease-out'
					}
				)
			);
		}
	} else {
		animations.push(
			cardEl.animate(
				[
					{ opacity: 0, transform: 'scale(0.97)' },
					{ opacity: 1, transform: 'scale(1)' }
				],
				{
					duration: FALLBACK_FADE_DURATION_MS,
					easing: CARD_EXPAND_EASING
				}
			)
		);
	}

	void Promise.allSettled(animations.map((animation) => animation.finished)).then(() => {
		if (cancelled) return;
		releaseLock();
		onComplete();
	});

	return {
		cancel() {
			if (cancelled) return;
			cancelled = true;
			for (const animation of animations) {
				animation.cancel();
			}
			releaseLock();
		}
	};
}

export function runCardCollapseMorph(options: CardMorphOptions): MorphHandle {
	const { cardEl, innerEl, scrimEl, fromRect, targetRect, onComplete } = options;
	if (prefersReducedMotion() || typeof cardEl.animate !== 'function' || !fromRect) {
		onComplete();
		return { cancel() {} };
	}

	let cancelled = false;
	const animations: Animation[] = [];
	const releaseLock = targetRect ? lockCardGeometry(cardEl, innerEl, fromRect) : () => {};

	if (scrimEl && typeof scrimEl.animate === 'function') {
		animations.push(
			scrimEl.animate([{ opacity: 1 }, { opacity: 0 }], {
				duration: SCRIM_FADE_DURATION_MS,
				fill: 'forwards',
				easing: 'ease-out'
			})
		);
	}

	if (targetRect) {
		if (typeof innerEl.animate === 'function') {
			animations.push(
				innerEl.animate([{ opacity: 1 }, { opacity: 0 }], {
					duration: INNER_DISMISS_DURATION_MS,
					fill: 'forwards',
					easing: 'ease-out'
				})
			);
		}
		animations.push(
			cardEl.animate(
				[
					{
						left: `${fromRect.left}px`,
						top: `${fromRect.top}px`,
						width: `${fromRect.width}px`,
						height: `${fromRect.height}px`,
						opacity: 1
					},
					{
						opacity: 0.85,
						offset: 0.45
					},
					{
						left: `${targetRect.left}px`,
						top: `${targetRect.top}px`,
						width: `${targetRect.width}px`,
						height: `${targetRect.height}px`,
						opacity: 0
					}
				],
				{
					duration: CARD_COLLAPSE_DURATION_MS,
					fill: 'forwards',
					easing: CARD_COLLAPSE_EASING
				}
			)
		);
	} else {
		animations.push(
			cardEl.animate(
				[
					{ opacity: 1, transform: 'scale(1)' },
					{ opacity: 0, transform: 'scale(0.96)' }
				],
				{
					duration: FALLBACK_FADE_DURATION_MS,
					fill: 'forwards',
					easing: CARD_COLLAPSE_EASING
				}
			)
		);
	}

	void Promise.allSettled(animations.map((animation) => animation.finished)).then(() => {
		if (cancelled) return;
		releaseLock();
		onComplete();
	});

	return {
		cancel() {
			if (cancelled) return;
			cancelled = true;
			for (const animation of animations) {
				animation.cancel();
			}
			releaseLock();
		}
	};
}
