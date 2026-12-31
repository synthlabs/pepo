import { flushSync, mount, tick, unmount } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import ChatComposerFixture from '../../../support/unit/fixtures/chat-composer.svelte';

let component: ReturnType<typeof mount> | undefined;
let composerWidth: number;
let statusFullWidth: number;
let statusCompactWidth: number;
let observers: { resize: () => void; disconnect: ReturnType<typeof vi.fn> }[];
let frames: Map<number, FrameRequestCallback>;
let nextFrame: number;

beforeEach(() => {
	composerWidth = 1052;
	statusFullWidth = 230;
	statusCompactWidth = 120;
	observers = [];
	frames = new Map();
	nextFrame = 0;
	vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => {
		const id = ++nextFrame;
		frames.set(id, callback);
		return id;
	});
	vi.stubGlobal('cancelAnimationFrame', (id: number) => {
		frames.delete(id);
	});
	vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (this: Element) {
		let width: number;
		if (this.hasAttribute('data-chat-composer')) {
			width = composerWidth;
		} else {
			const measure = this.getAttribute('data-composer-measure');
			width =
				(
					{
						'actions-full': 112,
						'actions-compact': 68,
						'status-full': statusFullWidth,
						'status-compact': statusCompactWidth,
						leading: 32
					} as Record<string, number>
				)[measure ?? ''] ?? 0;
		}
		return {
			width,
			height: 48,
			top: 0,
			right: width,
			bottom: 48,
			left: 0,
			x: 0,
			y: 0,
			toJSON() {}
		};
	});
	vi.stubGlobal(
		'ResizeObserver',
		class {
			disconnect = vi.fn();
			constructor(callback: ResizeObserverCallback) {
				observers.push({ resize: () => callback([], this), disconnect: this.disconnect });
			}
			observe() {}
			unobserve() {}
		}
	);
});

afterEach(async () => {
	if (component) await unmount(component);
	component = undefined;
	document.body.replaceChildren();
	vi.restoreAllMocks();
	vi.unstubAllGlobals();
});

async function flushUi() {
	flushSync();
	await tick();
}

async function render(props: Record<string, unknown> = {}) {
	const target = document.createElement('div');
	document.body.append(target);
	component = mount(ChatComposerFixture, { target, props });
	await flushUi();
}

function flushAnimationFrames() {
	const pending = [...frames];
	frames.clear();
	for (const [, callback] of pending) callback(performance.now());
}

async function resize(width: number) {
	composerWidth = width;
	for (const observer of observers) observer.resize();
	flushAnimationFrames();
	await flushUi();
}

describe('ChatComposer', () => {
	it('renders a soft-wrapping textarea with hidden scrollbar, unique emote button, and submit Send button', async () => {
		const onsubmit = vi.fn((event: SubmitEvent) => event.preventDefault());
		const ontoggleEmotePicker = vi.fn();
		await render({ onsubmit, ontoggleEmotePicker });

		const textarea = document.querySelector<HTMLTextAreaElement>('[data-chat-input]');
		expect(textarea).not.toBeNull();
		expect(textarea?.tagName).toBe('TEXTAREA');
		expect(textarea?.className).toContain('[scrollbar-width:none]');
		expect(textarea?.className).toContain('[&::-webkit-scrollbar]:hidden');

		// Exactly one button[type="button"] inside <form> preserves browser-test selector contract
		const formButtons = document.querySelectorAll('form button[type="button"]');
		expect(formButtons).toHaveLength(1);
		expect(formButtons[0].hasAttribute('data-chat-emote-trigger')).toBe(true);
		(formButtons[0] as HTMLButtonElement).click();
		expect(ontoggleEmotePicker).toHaveBeenCalledOnce();

		const sendBtn = document.querySelector<HTMLButtonElement>('[data-chat-send]');
		expect(sendBtn).not.toBeNull();
		expect(sendBtn?.type).toBe('submit');
		expect(sendBtn?.disabled).toBe(true);
		expect(sendBtn?.textContent).toContain('Send');
	});

	it('enables Send when draft is non-empty, disables while sendPending, and shows counter from 400 chars', async () => {
		const onsubmit = vi.fn((event: SubmitEvent) => event.preventDefault());
		await render({ value: 'a'.repeat(400), onsubmit });

		const sendBtn = document.querySelector<HTMLButtonElement>('[data-chat-send]')!;
		expect(sendBtn.disabled).toBe(false);
		expect(sendBtn.className).toContain('bg-primary');
		expect(document.querySelector('[data-chat-counter]')?.textContent?.trim()).toBe('400/500');

		sendBtn.click();
		expect(onsubmit).toHaveBeenCalledOnce();

		await unmount(component!);
		component = undefined;
		document.body.replaceChildren();

		await render({ value: 'a'.repeat(500), sendPending: true });
		expect(document.querySelector<HTMLButtonElement>('[data-chat-send]')?.disabled).toBe(true);
		expect(document.querySelector('[data-chat-counter]')?.className).toContain('text-destructive');
	});

	it('keeps optional header outside <form> and transitions status slots cleanly across widths', async () => {
		await render({ hasStatuses: true, showHeader: true, showLeading: true });

		// Reply header sits outside <form> so its dismiss button never collides with form button[type="button"]
		expect(document.querySelector('[data-test-reply-header]')).not.toBeNull();
		expect(document.querySelectorAll('form button[type="button"]')).toHaveLength(1);

		// Wide: full inline statuses, labeled Send, leading visible
		const root = document.querySelector<HTMLElement>('[data-chat-composer]')!;
		expect(root.dataset.composerLayout).toBe('inline-full');
		expect(document.querySelector<HTMLElement>('[data-chat-composer-statuses]')?.dataset).toEqual(
			expect.objectContaining({ statusDensity: 'full', statusPlacement: 'inline' })
		);
		expect(document.querySelector('[data-chat-composer-leading]')).not.toBeNull();
		expect(document.querySelector('[data-chat-send]')?.textContent).toContain('Send');

		// Standard (~772px): medium compact statuses stay inline instead of stacking vertically
		await resize(772);
		expect(root.dataset.composerLayout).toBe('inline-compact');
		expect(document.querySelector<HTMLElement>('[data-chat-composer-statuses]')?.dataset).toEqual(
			expect.objectContaining({ statusDensity: 'compact', statusPlacement: 'inline' })
		);

		// Medium (~552px): statuses slide above Emote + Send into a two-row right cluster
		await resize(552);
		expect(root.dataset.composerLayout).toBe('stacked-medium');
		expect(document.querySelector<HTMLElement>('[data-chat-composer-statuses]')?.dataset).toEqual(
			expect.objectContaining({ statusDensity: 'compact', statusPlacement: 'above-actions' })
		);
		expect(document.querySelector('[data-chat-send]')?.textContent?.trim()).toBe('');

		// Narrow (~352px): hides leading badges and stays tight 2-row right cluster
		await resize(352);
		expect(root.dataset.composerLayout).toBe('stacked-narrow');
		expect(document.querySelector('[data-chat-composer-leading]')).toBeNull();
		expect(document.querySelector<HTMLElement>('[data-chat-composer-statuses]')?.dataset).toEqual(
			expect.objectContaining({ statusDensity: 'compact', statusPlacement: 'above-actions' })
		);

		// Heavy narrow overflow (>42% of width) escalates to summary density
		statusCompactWidth = 185;
		await resize(352);
		expect(document.querySelector<HTMLElement>('[data-chat-composer-statuses]')?.dataset).toEqual(
			expect.objectContaining({ statusDensity: 'summary', statusPlacement: 'above-actions' })
		);
	});
});
