// @vitest-environment jsdom
import { afterEach, describe, expect, it } from 'vitest';
import { getTabbableElements, moveFocusRelative } from '#lib/chat/focus-navigation.ts';

afterEach(() => {
	document.body.innerHTML = '';
});

describe('focus-navigation', () => {
	it('moves focus forward and backward across visible enabled controls with wrap-around', () => {
		document.body.innerHTML = `
			<button id="first">First</button>
			<input id="chat" type="text" />
			<button id="disabled" disabled>Disabled</button>
			<button id="negative" tabindex="-1">Negative</button>
			<div style="display: none"><button id="hidden-child">Hidden</button></div>
			<div inert><button id="inert-child">Inert</button></div>
			<button id="picker">Emotes</button>
		`;

		const first = document.getElementById('first')!;
		const chat = document.getElementById('chat')!;
		const picker = document.getElementById('picker')!;

		expect(getTabbableElements(document).map((el) => el.id)).toEqual(['first', 'chat', 'picker']);

		chat.focus();
		expect(moveFocusRelative(chat, 1)).toBe(true);
		expect(document.activeElement).toBe(picker);

		expect(moveFocusRelative(picker, 1)).toBe(true);
		expect(document.activeElement).toBe(first);

		expect(moveFocusRelative(first, -1)).toBe(true);
		expect(document.activeElement).toBe(picker);
	});

	it('respects positive tabindex order before tabindex 0', () => {
		document.body.innerHTML = `
			<button id="dom-first">DOM first</button>
			<button id="tab-two" tabindex="2">Tab 2</button>
			<button id="tab-one" tabindex="1">Tab 1</button>
		`;
		expect(getTabbableElements(document).map((el) => el.id)).toEqual([
			'tab-one',
			'tab-two',
			'dom-first'
		]);
	});

	it('returns false when no other tabbable element exists', () => {
		document.body.innerHTML = `<input id="only" type="text" />`;
		const only = document.getElementById('only')!;
		only.focus();
		expect(moveFocusRelative(only, 1)).toBe(false);
		expect(document.activeElement).toBe(only);
	});
});
