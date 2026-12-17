import { prefersReducedMotion } from '#lib/motion.svelte.ts';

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
	handoff?: boolean;
	onComplete: () => void;
}

export interface CardContentRevealOptions {
	innerEl: HTMLElement;
	onComplete: () => void;
}

export const CARD_EXPAND_DURATION_MS = 440;
export const CARD_EXPAND_EASING = 'cubic-bezier(0.2, 0, 0, 1)';
export const CARD_COLLAPSE_DURATION_MS = 320;
export const CARD_COLLAPSE_EASING = 'cubic-bezier(0.55, 0, 0.18, 1)';
export const CARD_CONTENT_REVEAL_DURATION_MS = 140;
export const CARD_CONTENT_REVEAL_EASING = 'ease-out';
export const COMPACT_OVERLAY_WIDTH_REM = 23.5;
export const COMPACT_OVERLAY_HEIGHT_REM = 34;
export const OVERLAY_CLOSE_ANCHOR_SIZE_PX = 36;
export const OVERLAY_REVEAL_BASE_DELAY_MS = 90;
export const OVERLAY_REVEAL_STAGGER_MS = 35;
export const OVERLAY_REVEAL_DURATION_MS = 280;
export const OVERLAY_REVEAL_EASING = 'cubic-bezier(0.16, 1, 0.3, 1)';
const SCRIM_FADE_DURATION_MS = 260;
const INNER_DISMISS_DURATION_MS = 150;
const FALLBACK_FADE_DURATION_MS = 200;

interface RevealBeat {
	key: string;
	chrome: HTMLElement[];
	motion: HTMLElement[];
	combined: HTMLElement[];
}

function revealTransformsForBeat(key: string): { from: string; to: string } {
	if (key === 'header') {
		return { from: 'translateY(5px)', to: 'translateY(0)' };
	}
	if (key === 'nav') {
		return { from: 'translateY(8px)', to: 'translateY(0)' };
	}
	return { from: 'translateY(10px) scale(0.992)', to: 'translateY(0) scale(1)' };
}

function resolveRevealBeats(innerEl: HTMLElement): RevealBeat[] {
	const selector =
		'[data-overlay-reveal-chrome], [data-overlay-reveal-motion], [data-overlay-reveal]';
	const beats = new Map<string, RevealBeat>();
	const ensureBeat = (key: string): RevealBeat => {
		let beat = beats.get(key);
		if (!beat) {
			beat = { key, chrome: [], motion: [], combined: [] };
			beats.set(key, beat);
		}
		return beat;
	};

	for (const el of innerEl.querySelectorAll<HTMLElement>(selector)) {
		const chromeKey = el.dataset.overlayRevealChrome;
		if (chromeKey) ensureBeat(chromeKey).chrome.push(el);
		const motionKey = el.dataset.overlayRevealMotion;
		if (motionKey) ensureBeat(motionKey).motion.push(el);
		const combinedKey = el.dataset.overlayReveal;
		if (combinedKey) ensureBeat(combinedKey).combined.push(el);
	}

	const bodySlot = innerEl.querySelector<HTMLElement>('[data-overlay-body]');
	if (bodySlot && !bodySlot.querySelector(selector)) {
		ensureBeat('body').combined.push(bodySlot);
	}

	if (beats.size === 0) {
		return [{ key: 'body', chrome: [], motion: [], combined: [innerEl] }];
	}

	return [...beats.values()];
}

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

export function resolveOverlaySizeRect(options: {
	size: 'full' | 'compact';
	backdropEl?: HTMLElement | null;
	fallbackBox?: MorphRect | null;
}): MorphRect | null {
	let contentBox: MorphRect | null = null;
	if (options.backdropEl && options.backdropEl.isConnected) {
		const rect = options.backdropEl.getBoundingClientRect();
		if (rect.width > 0 && rect.height > 0) {
			const style = getComputedStyle(options.backdropEl);
			const paddingLeft = parseFloat(style.paddingLeft) || 0;
			const paddingRight = parseFloat(style.paddingRight) || 0;
			const paddingTop = parseFloat(style.paddingTop) || 0;
			const paddingBottom = parseFloat(style.paddingBottom) || 0;
			const width = rect.width - paddingLeft - paddingRight;
			const height = rect.height - paddingTop - paddingBottom;
			if (width > 0 && height > 0) {
				contentBox = {
					left: rect.left + paddingLeft,
					top: rect.top + paddingTop,
					width,
					height
				};
			}
		}
	}
	if (!contentBox && options.fallbackBox) {
		contentBox = { ...options.fallbackBox };
	}
	if (!contentBox) return null;
	if (options.size === 'full') return contentBox;

	const remPx =
		typeof document !== 'undefined'
			? parseFloat(getComputedStyle(document.documentElement).fontSize) || 16
			: 16;
	const width = Math.min(contentBox.width, COMPACT_OVERLAY_WIDTH_REM * remPx);
	const height = Math.min(contentBox.height, COMPACT_OVERLAY_HEIGHT_REM * remPx);
	return {
		left: contentBox.left,
		top: contentBox.top + Math.max(0, contentBox.height - height),
		width,
		height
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
		const revealBeats = resolveRevealBeats(innerEl);
		for (const [index, beat] of revealBeats.entries()) {
			const timing: KeyframeAnimationOptions = {
				duration: OVERLAY_REVEAL_DURATION_MS,
				delay: OVERLAY_REVEAL_BASE_DELAY_MS + index * OVERLAY_REVEAL_STAGGER_MS,
				fill: 'backwards',
				easing: OVERLAY_REVEAL_EASING
			};
			const { from, to } = revealTransformsForBeat(beat.key);
			for (const el of beat.chrome) {
				if (typeof el.animate === 'function') {
					animations.push(el.animate([{ opacity: 0 }, { opacity: 1 }], timing));
				}
			}
			for (const el of beat.motion) {
				if (typeof el.animate === 'function') {
					animations.push(el.animate([{ transform: from }, { transform: to }], timing));
				}
			}
			for (const el of beat.combined) {
				if (typeof el.animate === 'function') {
					animations.push(
						el.animate(
							[
								{ opacity: 0, transform: from },
								{ opacity: 1, transform: to }
							],
							timing
						)
					);
				}
			}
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
	const { cardEl, innerEl, scrimEl, fromRect, targetRect, handoff = false, onComplete } = options;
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
		const cardKeyframes: Keyframe[] = handoff
			? [
					{
						left: `${fromRect.left}px`,
						top: `${fromRect.top}px`,
						width: `${fromRect.width}px`,
						height: `${fromRect.height}px`,
						opacity: 1
					},
					{
						left: `${targetRect.left}px`,
						top: `${targetRect.top}px`,
						width: `${targetRect.width}px`,
						height: `${targetRect.height}px`,
						opacity: 1
					}
				]
			: [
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
				];
		animations.push(
			cardEl.animate(cardKeyframes, {
				duration: CARD_COLLAPSE_DURATION_MS,
				fill: 'forwards',
				easing: CARD_COLLAPSE_EASING
			})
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
		if (!(handoff && targetRect)) {
			releaseLock();
		}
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

export function runCardContentReveal(options: CardContentRevealOptions): MorphHandle {
	const { innerEl, onComplete } = options;
	if (prefersReducedMotion() || typeof innerEl.animate !== 'function') {
		onComplete();
		return { cancel() {} };
	}

	let cancelled = false;
	const animation = innerEl.animate(
		[
			{ opacity: 0, transform: 'translateY(4px)' },
			{ opacity: 1, transform: 'translateY(0)' }
		],
		{
			duration: CARD_CONTENT_REVEAL_DURATION_MS,
			easing: CARD_CONTENT_REVEAL_EASING,
			fill: 'backwards'
		}
	);

	void Promise.allSettled([animation.finished]).then(() => {
		if (cancelled) return;
		onComplete();
	});

	return {
		cancel() {
			if (cancelled) return;
			cancelled = true;
			animation.cancel();
		}
	};
}
