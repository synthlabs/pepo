export const APP_MAIN_SELECTOR = 'main[data-app-main]';
export const CHAT_INPUT_SELECTOR = '[data-chat-input]:not([disabled])';

const FOCUSABLE_CONTROL_SELECTOR = [
	'a[href]',
	'area[href]',
	'button:not([disabled])',
	'input:not([disabled]):not([type="hidden"])',
	'select:not([disabled])',
	'textarea:not([disabled])',
	'summary',
	'iframe',
	'[tabindex]:not([tabindex="-1"])',
	'[contenteditable]:not([contenteditable="false"])'
].join(',');

function isUnavailable(element: HTMLElement): boolean {
	if (
		!element.isConnected ||
		element.hasAttribute('hidden') ||
		element.closest('[hidden], [inert]')
	) {
		return true;
	}
	if (typeof element.checkVisibility === 'function') {
		return !element.checkVisibility({ checkOpacity: false, checkVisibilityCSS: true });
	}
	return false;
}

export function findExternalFocusableTarget(
	target: EventTarget | null,
	excludedRoot?: Element | null
): HTMLElement | null {
	if (!(target instanceof Element)) return null;
	const focusable = target.closest<HTMLElement>(FOCUSABLE_CONTROL_SELECTOR);
	if (!focusable || isUnavailable(focusable)) return null;
	if (excludedRoot?.contains(focusable)) return null;
	return focusable;
}

export function isExternalFocusableTarget(
	target: EventTarget | null,
	excludedRoot?: Element | null
): boolean {
	return findExternalFocusableTarget(target, excludedRoot) !== null;
}

export function resolveAppDismissFocusTarget(root: ParentNode = document): HTMLElement | null {
	const main = root.querySelector<HTMLElement>(APP_MAIN_SELECTOR);
	const chatInput = (main ?? root).querySelector<HTMLElement>(CHAT_INPUT_SELECTOR);
	if (chatInput && !isUnavailable(chatInput)) {
		return chatInput;
	}
	if (main && !isUnavailable(main)) {
		return main;
	}
	return null;
}

export function focusAppDismissTarget(root: ParentNode = document): HTMLElement | null {
	const target = resolveAppDismissFocusTarget(root);
	if (!target) return null;
	target.focus({ preventScroll: true });
	return target;
}
