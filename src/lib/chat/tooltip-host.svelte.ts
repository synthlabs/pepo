import { getContext, setContext } from 'svelte';
import type { BadgeRef, Emote } from '#lib/bindings.ts';
import { isInsideRect, isPointInSafeTransit, type Point } from './tooltip-safe-polygon';

export const CHAT_TOOLTIP_TRIGGER_ATTR = 'data-chat-tooltip-trigger';

const CHAT_TOOLTIP_HOST_CONTEXT = Symbol('chat-tooltip-host');
const TRANSIT_INTENT_TIMEOUT_MS = 180;
const PERSISTENT_OBSERVER_ROOT_SELECTOR = '[data-chat-timeline], [data-user-card]';

export type ChatTooltipPayload =
	{ kind: 'badge'; badgeRef: BadgeRef } | { kind: 'emote'; emote: Emote; showTier?: boolean };

export interface ChatTooltipControllerOptions {
	contentId: string;
	getDelayDuration: () => number;
	getSkipDelayDuration: () => number;
}

export class ChatTooltipController {
	open = $state(false);
	anchor = $state<HTMLElement | null>(null);
	payload = $state<ChatTooltipPayload | null>(null);

	readonly contentId: string;
	readonly #getDelayDuration: () => number;
	readonly #getSkipDelayDuration: () => number;

	#contentNode: HTMLElement | null = null;
	#describedAnchor: HTMLElement | null = null;
	#pendingAnchor: HTMLElement | null = null;
	#pendingPayload: ChatTooltipPayload | null = null;
	#dismissedByClickAnchor: HTMLElement | null = null;
	#isOpenDelayed = true;
	#openedViaFocus = false;
	#isPointerDown = false;
	#lastPointerType: string | null = null;
	#isFocusScrollPending = false;
	#focusScrollRafId: number | null = null;
	#openTimer: ReturnType<typeof setTimeout> | null = null;
	#skipDelayTimer: ReturnType<typeof setTimeout> | null = null;
	#transitExitPoint: Point | null = null;
	#transitExitTarget: 'content' | 'trigger' | null = null;
	#transitLeaveRafId: number | null = null;
	#transitIntentTimer: ReturnType<typeof setTimeout> | null = null;
	#removeTransitListener: (() => void) | null = null;
	#removePointerUpListener: (() => void) | null = null;
	#removeWindowListeners: (() => void) | null = null;
	#disconnectObserver: MutationObserver | null = null;
	#observedRoot: Node | null = null;
	#disposed = false;

	constructor(options: ChatTooltipControllerOptions) {
		this.contentId = options.contentId;
		this.#getDelayDuration = options.getDelayDuration;
		this.#getSkipDelayDuration = options.getSkipDelayDuration;
	}

	setContentNode = (node: HTMLElement | null): void => {
		this.#contentNode = node;
	};

	handleTriggerPointerEnter = (event: PointerEvent, payload: ChatTooltipPayload): void => {
		if (this.#disposed || event.pointerType === 'touch') return;
		const trigger = event.currentTarget;
		if (!(trigger instanceof HTMLElement)) return;
		this.#activateFromPointer(trigger, payload);
	};

	handleTriggerPointerMove = (event: PointerEvent, payload: ChatTooltipPayload): void => {
		if (this.#disposed || event.pointerType === 'touch') return;
		const trigger = event.currentTarget;
		if (!(trigger instanceof HTMLElement)) return;
		if (this.#dismissedByClickAnchor === trigger) return;
		if (this.open && this.anchor === trigger) {
			this.#clearTransit();
			return;
		}
		if (this.#pendingAnchor === trigger) return;
		this.#activateFromPointer(trigger, payload);
	};

	handleTriggerPointerLeave = (event: PointerEvent): void => {
		if (this.#disposed) return;
		const trigger = event.currentTarget;
		if (!(trigger instanceof HTMLElement)) return;
		if (this.#dismissedByClickAnchor === trigger) {
			this.#dismissedByClickAnchor = null;
		}
		if (this.#pendingAnchor === trigger) {
			this.#cancelPendingOpen();
			this.#syncWatchers();
		}
		if (!this.open || this.anchor !== trigger || this.#openedViaFocus) return;

		const relatedTarget = event.relatedTarget;
		if (relatedTarget instanceof Element) {
			if (this.#contentNode?.contains(relatedTarget)) return;
			if (relatedTarget.closest(`[${CHAT_TOOLTIP_TRIGGER_ATTR}]`)) {
				if (this.#getSkipDelayDuration() > 0) return;
				this.close();
				return;
			}
		}

		this.#startTransit([event.clientX, event.clientY], 'content');
	};

	handleTriggerPointerDown = (event: PointerEvent): void => {
		if (this.#disposed) return;
		const trigger = event.currentTarget;
		if (!(trigger instanceof HTMLElement)) return;
		this.#lastPointerType = event.pointerType;
		this.#isPointerDown = true;
		this.#dismissedByClickAnchor = trigger;
		this.#removePointerUpListener?.();
		const doc = trigger.ownerDocument;
		const handlePointerUp = () => {
			this.#isPointerDown = false;
			this.#removePointerUpListener = null;
		};
		doc.addEventListener('pointerup', handlePointerUp, { once: true });
		this.#removePointerUpListener = () => {
			doc.removeEventListener('pointerup', handlePointerUp);
			this.#removePointerUpListener = null;
		};
		this.#cancelPendingOpen();
		if (this.open) {
			this.close();
		} else {
			this.#syncWatchers();
		}
	};

	handleTriggerFocus = (event: FocusEvent, payload: ChatTooltipPayload): void => {
		if (this.#disposed || this.#isPointerDown || this.#lastPointerType === 'touch') return;
		const trigger = event.currentTarget;
		if (!(trigger instanceof HTMLElement)) return;
		this.#cancelPendingOpen();
		this.#clearSkipDelayTimer();
		this.#clearTransit();
		this.#dismissedByClickAnchor = null;
		this.#openedViaFocus = true;
		this.#isOpenDelayed = false;
		this.anchor = trigger;
		this.payload = payload;
		this.open = true;
		this.#ignoreFocusScroll();
		this.#syncDescribedBy();
		this.#syncWatchers();
	};

	handleTriggerBlur = (event: FocusEvent): void => {
		this.#lastPointerType = null;
		if (this.#disposed) return;
		const trigger = event.currentTarget;
		if (!(trigger instanceof HTMLElement)) return;
		if (this.#pendingAnchor === trigger) {
			this.#cancelPendingOpen();
			this.#syncWatchers();
		}
		if (this.open && this.anchor === trigger) {
			this.close();
		}
	};

	handleTriggerClick = (event: MouseEvent): void => {
		if (this.#disposed) return;
		const trigger = event.currentTarget;
		if (trigger instanceof HTMLElement) {
			this.#dismissedByClickAnchor = trigger;
		}
		this.#cancelPendingOpen();
		if (this.open) {
			this.close();
		} else {
			this.#syncWatchers();
		}
	};

	handleContentPointerEnter = (): void => {
		if (this.#disposed) return;
		this.#clearTransit();
	};

	handleContentPointerLeave = (event: PointerEvent): void => {
		if (this.#disposed || !this.open || this.#openedViaFocus) return;
		const relatedTarget = event.relatedTarget;
		if (relatedTarget instanceof Element) {
			if (this.anchor?.contains(relatedTarget)) {
				this.#clearTransit();
				return;
			}
			if (relatedTarget.closest(`[${CHAT_TOOLTIP_TRIGGER_ATTR}]`)) {
				this.#clearTransit();
				return;
			}
		}
		this.#startTransit([event.clientX, event.clientY], 'trigger');
	};

	handleExternalClose = (): void => {
		this.close();
	};

	handleCloseComplete = (): void => {
		if (this.open) return;
		this.anchor = null;
		this.payload = null;
		this.#syncDescribedBy();
		this.#syncWatchers();
	};

	close = (): void => {
		this.#cancelPendingOpen();
		this.#clearTransit();
		this.#openedViaFocus = false;
		const wasOpen = this.open;
		this.open = false;
		if (wasOpen) {
			this.#startSkipDelayTimer();
		}
		if (this.anchor && !this.anchor.isConnected) {
			this.anchor = null;
			this.payload = null;
		}
		this.#syncDescribedBy();
		this.#syncWatchers();
	};

	closeDisconnected = (): void => {
		this.#cancelPendingOpen();
		this.#clearTransit();
		this.#openedViaFocus = false;
		const wasOpen = this.open;
		this.open = false;
		this.anchor = null;
		this.payload = null;
		if (wasOpen) {
			this.#startSkipDelayTimer();
		}
		this.#syncDescribedBy();
		this.#syncWatchers();
	};

	dispose = (): void => {
		this.#disposed = true;
		this.#cancelPendingOpen();
		this.#clearSkipDelayTimer();
		this.#clearTransit();
		this.#clearFocusScrollGuard();
		this.#removePointerUpListener?.();
		this.#disconnectWatchers();
		this.open = false;
		this.anchor = null;
		this.payload = null;
		this.#syncDescribedBy();
	};

	#activateFromPointer(trigger: HTMLElement, payload: ChatTooltipPayload): void {
		this.#clearTransit();
		if (this.#dismissedByClickAnchor && this.#dismissedByClickAnchor !== trigger) {
			this.#dismissedByClickAnchor = null;
		}
		if (this.open && this.anchor === trigger) {
			this.payload = payload;
			return;
		}
		if (this.open) {
			this.#cancelPendingOpen();
			this.#clearSkipDelayTimer();
			this.#openedViaFocus = false;
			this.anchor = trigger;
			this.payload = payload;
			this.#syncDescribedBy();
			this.#syncWatchers();
			return;
		}

		this.#cancelPendingOpen();
		this.#clearSkipDelayTimer();
		const delay = this.#getDelayDuration();
		if (!this.#isOpenDelayed || delay <= 0) {
			this.#openImmediately(trigger, payload);
			return;
		}

		this.#pendingAnchor = trigger;
		this.#pendingPayload = payload;
		this.#syncWatchers();
		this.#openTimer = setTimeout(() => {
			this.#openTimer = null;
			if (this.#disposed || this.#pendingAnchor !== trigger || !trigger.isConnected) {
				this.#pendingAnchor = null;
				this.#pendingPayload = null;
				this.#syncWatchers();
				return;
			}
			const nextPayload = this.#pendingPayload ?? payload;
			this.#pendingAnchor = null;
			this.#pendingPayload = null;
			this.#openImmediately(trigger, nextPayload);
		}, delay);
	}

	#openImmediately(trigger: HTMLElement, payload: ChatTooltipPayload): void {
		if (!trigger.isConnected) {
			this.closeDisconnected();
			return;
		}
		this.#openedViaFocus = false;
		this.#isOpenDelayed = false;
		this.anchor = trigger;
		this.payload = payload;
		this.open = true;
		this.#syncDescribedBy();
		this.#syncWatchers();
	}

	#cancelPendingOpen(): void {
		if (this.#openTimer !== null) {
			clearTimeout(this.#openTimer);
			this.#openTimer = null;
		}
		this.#pendingAnchor = null;
		this.#pendingPayload = null;
	}

	#clearSkipDelayTimer(): void {
		if (this.#skipDelayTimer !== null) {
			clearTimeout(this.#skipDelayTimer);
			this.#skipDelayTimer = null;
		}
	}

	#startSkipDelayTimer(): void {
		this.#clearSkipDelayTimer();
		const skipDuration = this.#getSkipDelayDuration();
		if (skipDuration <= 0) {
			this.#isOpenDelayed = true;
			return;
		}
		this.#skipDelayTimer = setTimeout(() => {
			this.#skipDelayTimer = null;
			this.#isOpenDelayed = true;
		}, skipDuration);
	}

	#clearFocusScrollGuard(): void {
		if (this.#focusScrollRafId !== null) {
			cancelAnimationFrame(this.#focusScrollRafId);
			this.#focusScrollRafId = null;
		}
		this.#isFocusScrollPending = false;
	}

	#ignoreFocusScroll(): void {
		this.#clearFocusScrollGuard();
		this.#isFocusScrollPending = true;
		if (typeof requestAnimationFrame === 'undefined') {
			this.#isFocusScrollPending = false;
			return;
		}
		this.#focusScrollRafId = requestAnimationFrame(() => {
			this.#focusScrollRafId = null;
			this.#isFocusScrollPending = false;
		});
	}

	#startTransit(exitPoint: Point, exitTarget: 'content' | 'trigger'): void {
		this.#clearTransit();
		const trigger = this.anchor;
		const content = this.#contentNode;
		if (!this.open || this.#openedViaFocus || !trigger || !content) {
			if (this.open && !this.#openedViaFocus) this.close();
			return;
		}
		this.#transitExitPoint = exitPoint;
		this.#transitExitTarget = exitTarget;

		const doc = trigger.ownerDocument;
		const onPointerMove = (moveEvent: PointerEvent) => {
			this.#handleTransitPointerMove([moveEvent.clientX, moveEvent.clientY]);
		};
		doc.addEventListener('pointermove', onPointerMove);
		this.#removeTransitListener = () => {
			doc.removeEventListener('pointermove', onPointerMove);
			this.#removeTransitListener = null;
		};

		if (typeof requestAnimationFrame !== 'undefined') {
			this.#transitLeaveRafId = requestAnimationFrame(() => {
				this.#transitLeaveRafId = null;
				if (!this.#transitExitPoint || !this.#transitExitTarget) return;
				this.#clearTransit();
				this.close();
			});
		} else {
			this.#scheduleTransitIntentTimeout();
		}
	}

	#scheduleTransitIntentTimeout(): void {
		if (this.#transitIntentTimer !== null) {
			clearTimeout(this.#transitIntentTimer);
		}
		this.#transitIntentTimer = setTimeout(() => {
			this.#transitIntentTimer = null;
			if (!this.#transitExitPoint || !this.#transitExitTarget) return;
			this.#clearTransit();
			this.close();
		}, TRANSIT_INTENT_TIMEOUT_MS);
	}

	#handleTransitPointerMove(point: Point): void {
		if (!this.#transitExitPoint || !this.#transitExitTarget) return;
		const trigger = this.anchor;
		const content = this.#contentNode;
		if (!this.open || !trigger || !content) {
			this.#clearTransit();
			return;
		}

		if (this.#transitLeaveRafId !== null) {
			cancelAnimationFrame(this.#transitLeaveRafId);
			this.#transitLeaveRafId = null;
		}
		this.#scheduleTransitIntentTimeout();

		const triggerRect = trigger.getBoundingClientRect();
		const contentRect = content.getBoundingClientRect();
		if (this.#transitExitTarget === 'content' && isInsideRect(point, contentRect)) {
			this.#clearTransit();
			return;
		}
		if (this.#transitExitTarget === 'trigger' && isInsideRect(point, triggerRect)) {
			this.#clearTransit();
			return;
		}

		const safe = isPointInSafeTransit({
			point,
			exitPoint: this.#transitExitPoint,
			exitTarget: this.#transitExitTarget,
			triggerRect,
			contentRect
		});
		if (!safe) {
			this.#clearTransit();
			this.close();
		}
	}

	#clearTransit(): void {
		this.#transitExitPoint = null;
		this.#transitExitTarget = null;
		if (this.#transitLeaveRafId !== null) {
			cancelAnimationFrame(this.#transitLeaveRafId);
			this.#transitLeaveRafId = null;
		}
		if (this.#transitIntentTimer !== null) {
			clearTimeout(this.#transitIntentTimer);
			this.#transitIntentTimer = null;
		}
		this.#removeTransitListener?.();
	}

	// O(1) DOM update so 1,000+ mounted badges/emotes never subscribe to reactive host state.
	#syncDescribedBy(): void {
		const target = this.open && this.anchor ? this.anchor : null;
		if (this.#describedAnchor && this.#describedAnchor !== target) {
			if (this.#describedAnchor.getAttribute('aria-describedby') === this.contentId) {
				this.#describedAnchor.removeAttribute('aria-describedby');
			}
			this.#describedAnchor = null;
		}
		if (target && this.#describedAnchor !== target) {
			target.setAttribute('aria-describedby', this.contentId);
			this.#describedAnchor = target;
		}
	}

	#trackedNode(): HTMLElement | null {
		return this.open ? this.anchor : this.#pendingAnchor;
	}

	#syncWatchers(): void {
		const active = this.#trackedNode();
		if (!active) {
			this.#disconnectWatchers();
			return;
		}
		if (!active.isConnected) {
			this.closeDisconnected();
			return;
		}

		const win = active.ownerDocument.defaultView;
		if (win && !this.#removeWindowListeners) {
			const handleScroll = (event: Event) => {
				if (this.#isFocusScrollPending) return;
				const tracked = this.#trackedNode();
				if (!tracked) return;
				const target = event.target;
				if (!(target instanceof Element || target instanceof Document)) return;
				if (target.contains(tracked)) {
					this.close();
				}
			};
			const handleBlur = () => {
				this.close();
			};
			win.addEventListener('scroll', handleScroll, { capture: true, passive: true });
			win.addEventListener('blur', handleBlur);
			this.#removeWindowListeners = () => {
				win.removeEventListener('scroll', handleScroll, { capture: true });
				win.removeEventListener('blur', handleBlur);
				this.#removeWindowListeners = null;
			};
		}

		if (typeof MutationObserver === 'undefined') return;
		// Observe a persistent ancestor so unmounting [data-emote-picker] itself fires childList.
		const root =
			active.closest(PERSISTENT_OBSERVER_ROOT_SELECTOR) ??
			active.closest('[data-emote-picker]')?.parentElement ??
			active.ownerDocument.body;
		if (!root || this.#observedRoot === root) return;
		this.#disconnectObserver?.disconnect();
		this.#disconnectObserver = new MutationObserver(() => {
			const tracked = this.#trackedNode();
			if (tracked && !tracked.isConnected) {
				this.closeDisconnected();
			}
		});
		this.#disconnectObserver.observe(root, { childList: true, subtree: true });
		this.#observedRoot = root;
	}

	#disconnectWatchers(): void {
		this.#removeWindowListeners?.();
		this.#disconnectObserver?.disconnect();
		this.#disconnectObserver = null;
		this.#observedRoot = null;
	}
}

export function setChatTooltipHost(controller: ChatTooltipController): ChatTooltipController {
	return setContext(CHAT_TOOLTIP_HOST_CONTEXT, controller);
}

export function getChatTooltipHost(): ChatTooltipController | undefined {
	return getContext<ChatTooltipController | undefined>(CHAT_TOOLTIP_HOST_CONTEXT);
}
