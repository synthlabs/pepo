const TABBABLE_SELECTOR = [
	'a[href]',
	'area[href]',
	'button:not([disabled])',
	'input:not([disabled]):not([type="hidden"])',
	'select:not([disabled])',
	'textarea:not([disabled])',
	'iframe',
	'[tabindex]:not([tabindex="-1"])',
	'[contenteditable]:not([contenteditable="false"])'
].join(',');

function isHiddenOrInert(element: HTMLElement): boolean {
	if (element.hasAttribute('hidden') || element.closest('[hidden], [inert]')) {
		return true;
	}
	if (typeof element.checkVisibility === 'function') {
		return !element.checkVisibility({ checkOpacity: false, checkVisibilityCSS: true });
	}
	let current: HTMLElement | null = element;
	while (current) {
		const style = getComputedStyle(current);
		if (style.display === 'none' || style.visibility === 'hidden') return true;
		current = current.parentElement;
	}
	return false;
}

export function getTabbableElements(root: Document | HTMLElement = document): HTMLElement[] {
	const candidates = Array.from(root.querySelectorAll<HTMLElement>(TABBABLE_SELECTOR)).filter(
		(element) => element.tabIndex >= 0 && !isHiddenOrInert(element)
	);
	return candidates
		.map((element, order) => ({ element, order, tabIndex: element.tabIndex }))
		.sort((a, b) => {
			if (a.tabIndex === b.tabIndex) return a.order - b.order;
			if (a.tabIndex === 0) return 1;
			if (b.tabIndex === 0) return -1;
			return a.tabIndex - b.tabIndex;
		})
		.map((entry) => entry.element);
}

export function moveFocusRelative(from: HTMLElement, direction: 1 | -1 = 1): boolean {
	const tabbable = getTabbableElements(from.ownerDocument);
	const currentIndex = tabbable.indexOf(from);
	if (currentIndex === -1 || tabbable.length < 2) return false;
	const target = tabbable[(currentIndex + direction + tabbable.length) % tabbable.length];
	target.focus();
	return from.ownerDocument.activeElement === target;
}
