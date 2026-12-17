import { cubicOut } from 'svelte/easing';
import {
	DEFAULT_DOCK_GAP_PX,
	type PillDockEdge,
	type PillDockVisibleState
} from '#lib/chat/pill-dock.ts';

export const DOCK_ENTER_DURATION_MS = 180;
export const DOCK_EXIT_DURATION_MS = 140;
export const DOCK_MORPH_DURATION_MS = 180;

const DOCK_EASING = 'cubic-bezier(0.33, 1, 0.68, 1)';
const STACKED_SLIDE_OFFSET_PX = 8;

export interface DockRevealParams {
	edge: PillDockEdge;
	dockEl: HTMLElement | undefined;
	gapPx?: number;
	duration: number;
	exiting?: boolean;
}

function getActiveDockChildren(dockEl: HTMLElement | undefined, current: Element): HTMLElement[] {
	if (!dockEl) return [];
	return [...dockEl.children].filter(
		(child): child is HTMLElement =>
			child instanceof HTMLElement &&
			(child === current || child.dataset.chatDockExiting !== 'true')
	);
}

function sharesRow(a: DOMRect, b: DOMRect): boolean {
	const tolerance = Math.max(a.height, b.height, 1) * 0.75;
	return Math.abs(a.top - b.top) < tolerance;
}

export function dockReveal(node: Element, params: DockRevealParams) {
	const { edge, dockEl, gapPx = DEFAULT_DOCK_GAP_PX, duration, exiting = false } = params;
	if (node instanceof HTMLElement) {
		if (exiting) {
			node.dataset.chatDockExiting = 'true';
		} else {
			delete node.dataset.chatDockExiting;
		}
	}

	const rect = node.getBoundingClientRect();
	const fullWidth = rect.width;
	const fullHeight = rect.height;
	if (duration <= 0 || fullWidth <= 0 || fullHeight <= 0) {
		return { duration: 0 };
	}

	const activeChildren = getActiveDockChildren(dockEl, node);
	const otherChildren = activeChildren.filter((child) => child !== node);
	const hasSibling = otherChildren.length > 0;

	if (!hasSibling) {
		const startWidth = Math.min(fullHeight, fullWidth);
		return {
			duration,
			easing: cubicOut,
			css: (t: number) => {
				const width = startWidth + (fullWidth - startWidth) * t;
				const opacity = Math.min(1, t * 2.5);
				return `width: ${width.toFixed(2)}px; opacity: ${opacity.toFixed(3)}; overflow: hidden;`;
			}
		};
	}

	const parentRect = dockEl?.getBoundingClientRect();
	const otherRects = otherChildren.map((child) => ({
		child,
		rect: child.getBoundingClientRect()
	}));
	const hasRowSiblingAbove = otherRects.some((entry) => entry.rect.bottom <= rect.top + 2);
	const hasRowSiblingBelow = otherRects.some((entry) => entry.rect.top >= rect.bottom - 2);
	const isStacked = Boolean(
		hasRowSiblingAbove || hasRowSiblingBelow || (parentRect && parentRect.height > fullHeight * 1.5)
	);

	if (isStacked) {
		const gapProp = hasRowSiblingAbove ? 'margin-top' : 'margin-bottom';
		const slideSign = edge === 'bottom' ? 1 : -1;
		return {
			duration,
			easing: cubicOut,
			css: (t: number, u: number) =>
				`height: ${(fullHeight * t).toFixed(2)}px; ${gapProp}: ${(-gapPx * u).toFixed(2)}px; transform: translate3d(0, ${(slideSign * STACKED_SLIDE_OFFSET_PX * u).toFixed(2)}px, 0); opacity: ${t.toFixed(3)}; overflow: hidden;`
		};
	}

	const activeIndex = activeChildren.indexOf(node as HTMLElement);
	const prevSibling = activeIndex > 0 ? activeChildren[activeIndex - 1] : null;
	const nextSibling =
		activeIndex >= 0 && activeIndex < activeChildren.length - 1
			? activeChildren[activeIndex + 1]
			: null;
	const hasSameRowPrev = Boolean(
		prevSibling && sharesRow(rect, prevSibling.getBoundingClientRect())
	);
	const hasSameRowNext = Boolean(
		nextSibling && sharesRow(rect, nextSibling.getBoundingClientRect())
	);

	if (hasSameRowPrev && hasSameRowNext) {
		return {
			duration,
			easing: cubicOut,
			css: (t: number, u: number) => {
				const width = fullWidth * t;
				const opacity = Math.min(1, t * 3.2);
				return `width: ${width.toFixed(2)}px; margin-inline: ${(-gapPx * 0.5 * u).toFixed(2)}px; justify-content: center; opacity: ${opacity.toFixed(3)}; overflow: hidden;`;
			}
		};
	}

	const growsLeft = hasSameRowNext;
	const align = growsLeft ? 'flex-end' : 'flex-start';
	const gapProp = growsLeft ? 'margin-right' : 'margin-left';
	return {
		duration,
		easing: cubicOut,
		css: (t: number, u: number) => {
			const width = fullWidth * t;
			const opacity = Math.min(1, t * 3.2);
			return `width: ${width.toFixed(2)}px; ${gapProp}: ${(-gapPx * u).toFixed(2)}px; justify-content: ${align}; opacity: ${opacity.toFixed(3)}; overflow: hidden;`;
		}
	};
}

interface SnapshotEntry {
	rect: DOMRect;
	state: PillDockVisibleState;
}

export class DockMotionCoordinator {
	private readonly elements = new Map<string, HTMLElement>();
	private readonly activeAnimations = new Map<string, Animation>();
	private pendingSnapshot: Map<string, SnapshotEntry> | null = null;

	register(id: string, element: HTMLElement): () => void {
		this.elements.set(id, element);
		return () => {
			if (this.elements.get(id) === element) {
				this.elements.delete(id);
			}
			this.cancelAnimation(id);
		};
	}

	isAnimating(id: string): boolean {
		return this.activeAnimations.has(id);
	}

	capture(currentStates: ReadonlyMap<string, PillDockVisibleState>): void {
		const snapshot = new Map<string, SnapshotEntry>();
		for (const [id, state] of currentStates) {
			const element = this.elements.get(id);
			if (!element || !element.isConnected || element.dataset.chatDockExiting === 'true') {
				continue;
			}
			const rect = element.getBoundingClientRect();
			if (rect.width <= 0 || rect.height <= 0) continue;
			snapshot.set(id, { rect, state });
		}
		this.pendingSnapshot = snapshot;
	}

	animateAfterUpdate(
		nextStates: ReadonlyMap<string, PillDockVisibleState>,
		options: { reducedMotion: boolean; duration?: number }
	): void {
		const snapshot = this.pendingSnapshot;
		this.pendingSnapshot = null;
		if (!snapshot || snapshot.size === 0) return;

		const duration = options.reducedMotion ? 0 : (options.duration ?? DOCK_MORPH_DURATION_MS);
		if (duration <= 0) {
			for (const id of nextStates.keys()) {
				this.cancelAnimation(id);
			}
			return;
		}

		let membershipChanged = snapshot.size !== nextStates.size;
		if (!membershipChanged) {
			for (const id of snapshot.keys()) {
				if (!nextStates.has(id)) {
					membershipChanged = true;
					break;
				}
			}
		}

		for (const [id, nextState] of nextStates) {
			const before = snapshot.get(id);
			const element = this.elements.get(id);
			if (!before || !element || !element.isConnected || typeof element.animate !== 'function') {
				continue;
			}

			this.cancelAnimation(id);
			const after = element.getBoundingClientRect();
			if (after.width <= 0 || after.height <= 0) continue;

			const stateChanged = before.state !== nextState;
			if (stateChanged) {
				const dw = Math.abs(before.rect.width - after.width);
				const dh = Math.abs(before.rect.height - after.height);
				if (dw > 1 || dh > 1) {
					this.trackAnimation(
						id,
						element.animate(
							[
								{
									width: `${before.rect.width.toFixed(2)}px`,
									height: `${before.rect.height.toFixed(2)}px`,
									overflow: 'hidden'
								},
								{
									width: `${after.width.toFixed(2)}px`,
									height: `${after.height.toFixed(2)}px`,
									overflow: 'hidden'
								}
							],
							{ duration, easing: DOCK_EASING }
						)
					);
				}
				continue;
			}

			// When a sibling enters or exits, dockReveal already glides flexbox neighbors
			// smoothly without a separate transform FLIP.
			if (membershipChanged) continue;

			const dx = before.rect.left - after.left;
			const dy = before.rect.top - after.top;
			if (Math.abs(dx) > 0.5 || Math.abs(dy) > 0.5) {
				this.trackAnimation(
					id,
					element.animate(
						[
							{ transform: `translate3d(${dx.toFixed(2)}px, ${dy.toFixed(2)}px, 0)` },
							{ transform: 'translate3d(0, 0, 0)' }
						],
						{ duration, easing: DOCK_EASING }
					)
				);
			}
		}
	}

	dispose(): void {
		for (const animation of this.activeAnimations.values()) {
			animation.cancel();
		}
		this.activeAnimations.clear();
		this.elements.clear();
		this.pendingSnapshot = null;
	}

	private trackAnimation(id: string, animation: Animation): void {
		this.activeAnimations.set(id, animation);
		const clear = () => {
			if (this.activeAnimations.get(id) === animation) {
				this.activeAnimations.delete(id);
			}
		};
		if (typeof animation.addEventListener === 'function') {
			animation.addEventListener('finish', clear, { once: true });
			animation.addEventListener('cancel', clear, { once: true });
		} else {
			animation.onfinish = clear;
			animation.oncancel = clear;
		}
	}

	private cancelAnimation(id: string): void {
		const existing = this.activeAnimations.get(id);
		if (!existing) return;
		this.activeAnimations.delete(id);
		existing.cancel();
	}
}
