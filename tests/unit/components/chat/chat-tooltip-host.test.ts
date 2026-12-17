import { afterEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import type { BadgeRef, Emote } from '#lib/bindings.ts';
import Badge from '#lib/components/chat/+badge.svelte';
import EmoteView from '#lib/components/chat/+emote.svelte';
import ChatTooltipHostFixture from '../../../support/unit/fixtures/chat-tooltip-host.svelte';

function makeBadge(id: string, title: string, description = '', info = ''): BadgeRef {
	return {
		set_id: id === 'sub' ? 'subscriber' : 'moderator',
		id,
		info,
		badge: {
			set_id: id === 'sub' ? 'subscriber' : 'moderator',
			id,
			image_url_1x: `https://example.test/${id}-1x.png`,
			image_url_2x: `https://example.test/${id}-2x.png`,
			image_url_4x: `https://example.test/${id}-4x.png`,
			title,
			description
		}
	};
}

function makeEmote(name: string, scope = 'Global', tier = '1000'): Emote {
	return {
		id: name,
		name,
		tier,
		emote_type: '',
		emote_set_id: '0',
		format: ['static'],
		scale: ['1.0'],
		theme_mode: ['dark'],
		url: `https://example.test/${name}.png`,
		provider: 'Twitch',
		scope
	};
}

function pointerEvent(
	type: string,
	init: Partial<MouseEventInit & { pointerType: string; relatedTarget: EventTarget | null }> = {}
): Event {
	const event = new MouseEvent(type, {
		bubbles: type !== 'pointerenter' && type !== 'pointerleave',
		cancelable: true,
		clientX: init.clientX ?? 0,
		clientY: init.clientY ?? 0,
		relatedTarget: init.relatedTarget ?? null
	});
	Object.defineProperty(event, 'pointerType', { value: init.pointerType ?? 'mouse' });
	return event;
}

function openTooltipContent(): HTMLElement | null {
	return (
		[...document.querySelectorAll<HTMLElement>('[data-tooltip-content]')].find(
			(el) => el.dataset.state !== 'closed'
		) ?? null
	);
}

let mounted: ReturnType<typeof mount> | undefined;
let originalScrollIntoView: typeof Element.prototype.scrollIntoView | undefined;

afterEach(async () => {
	if (mounted) {
		await unmount(mounted);
		mounted = undefined;
	}
	if (originalScrollIntoView !== undefined) {
		Element.prototype.scrollIntoView = originalScrollIntoView;
		originalScrollIntoView = undefined;
	}
	vi.useRealTimers();
	document.body.innerHTML = '';
});

describe('ChatTooltipHost shared badge/emote/picker tooltips', () => {
	it('mounts zero bits-ui tooltip triggers across hundreds of badges and emotes', () => {
		const target = document.createElement('div');
		document.body.appendChild(target);
		const badges = Array.from({ length: 150 }, (_, i) => makeBadge(`b-${i}`, `Badge ${i}`));
		const emotes = Array.from({ length: 150 }, (_, i) => makeEmote(`Emote${i}`));

		mounted = mount(ChatTooltipHostFixture, {
			target,
			props: { badges, emotes }
		});
		flushSync();

		expect(target.querySelectorAll('[data-chat-tooltip-trigger]').length).toBe(300);
		expect(target.querySelectorAll('[data-tooltip-trigger]').length).toBe(0);
		expect(openTooltipContent()).toBeNull();
	});

	it('respects hover delayDuration, cancels early leaves, and skips delay within skipDelayDuration', async () => {
		vi.useFakeTimers();
		const target = document.createElement('div');
		document.body.appendChild(target);

		mounted = mount(ChatTooltipHostFixture, {
			target,
			props: {
				badges: [makeBadge('sub', 'Subscriber', 'Channel subscriber', '12')],
				emotes: [makeEmote('Kappa', 'Global'), makeEmote('PogChamp', 'Emote Owner')],
				delayDuration: 200,
				skipDelayDuration: 300
			}
		});
		flushSync();

		const triggers = [...target.querySelectorAll<HTMLElement>('[data-chat-tooltip-trigger]')];
		const [badgeTrigger, kappaTrigger, pogTrigger] = triggers;

		// Entering and leaving before delayDuration does not open.
		badgeTrigger.dispatchEvent(pointerEvent('pointerenter'));
		vi.advanceTimersByTime(100);
		badgeTrigger.dispatchEvent(pointerEvent('pointerleave'));
		vi.advanceTimersByTime(200);
		flushSync();
		expect(openTooltipContent()).toBeNull();

		// Staying past delayDuration opens the badge tooltip with details and aria-describedby.
		badgeTrigger.dispatchEvent(pointerEvent('pointerenter'));
		vi.advanceTimersByTime(199);
		flushSync();
		expect(openTooltipContent()).toBeNull();
		vi.advanceTimersByTime(1);
		flushSync();

		const badgeTooltip = openTooltipContent();
		expect(badgeTooltip).not.toBeNull();
		expect(badgeTooltip?.getAttribute('role')).toBe('tooltip');
		expect(badgeTooltip?.textContent).toContain('Subscriber');
		expect(badgeTooltip?.textContent).toContain('Months subscribed: 12');
		expect(badgeTrigger.getAttribute('aria-describedby')).toBe(badgeTooltip?.id);

		// Moving directly to a sibling emote trigger switches immediately without closing.
		badgeTrigger.dispatchEvent(pointerEvent('pointerleave', { relatedTarget: kappaTrigger }));
		kappaTrigger.dispatchEvent(pointerEvent('pointerenter'));
		flushSync();

		const emoteTooltip = openTooltipContent();
		expect(emoteTooltip?.textContent).toContain('Kappa');
		expect(emoteTooltip?.textContent).toContain('Twitch · Global');
		expect(emoteTooltip?.textContent).toContain('Tier: 1000');
		expect(badgeTrigger.getAttribute('aria-describedby')).toBeNull();
		expect(kappaTrigger.getAttribute('aria-describedby')).toBe(emoteTooltip?.id);

		// Leaving and re-entering another trigger within skipDelayDuration opens immediately.
		kappaTrigger.dispatchEvent(pointerEvent('pointerleave', { clientX: 50, clientY: 50 }));
		vi.advanceTimersByTime(25);
		flushSync();
		expect(openTooltipContent()).toBeNull();

		vi.advanceTimersByTime(100);
		pogTrigger.dispatchEvent(pointerEvent('pointerenter'));
		flushSync();
		expect(openTooltipContent()?.textContent).toContain('PogChamp');

		// After skipDelayDuration expires, delayDuration applies again.
		pogTrigger.dispatchEvent(pointerEvent('pointerleave', { clientX: 50, clientY: 50 }));
		vi.advanceTimersByTime(350);
		flushSync();
		expect(openTooltipContent()).toBeNull();

		badgeTrigger.dispatchEvent(pointerEvent('pointerenter'));
		flushSync();
		expect(openTooltipContent()).toBeNull();
		vi.advanceTimersByTime(200);
		flushSync();
		expect(openTooltipContent()?.textContent).toContain('Subscriber');
	});

	it('preserves hoverable tooltip content across the safe-polygon transit corridor', () => {
		vi.useFakeTimers();
		const target = document.createElement('div');
		document.body.appendChild(target);

		mounted = mount(ChatTooltipHostFixture, {
			target,
			props: {
				emotes: [makeEmote('Kappa')],
				delayDuration: 0
			}
		});
		flushSync();

		const trigger = target.querySelector<HTMLElement>('[data-chat-tooltip-trigger]')!;
		trigger.getBoundingClientRect = () =>
			({ left: 100, top: 100, right: 128, bottom: 128, width: 28, height: 28 }) as DOMRect;

		trigger.dispatchEvent(pointerEvent('pointerenter'));
		flushSync();

		const content = openTooltipContent()!;
		expect(content).not.toBeNull();
		content.getBoundingClientRect = () =>
			({ left: 40, top: 40, right: 180, bottom: 92, width: 140, height: 52 }) as DOMRect;

		// Leave trigger upward toward content and move across the gap.
		trigger.dispatchEvent(pointerEvent('pointerleave', { clientX: 114, clientY: 100 }));
		document.dispatchEvent(pointerEvent('pointermove', { clientX: 114, clientY: 96 }));
		flushSync();
		expect(openTooltipContent()).not.toBeNull();

		// Enter content: tooltip stays open indefinitely.
		content.dispatchEvent(pointerEvent('pointerenter'));
		vi.advanceTimersByTime(500);
		flushSync();
		expect(openTooltipContent()).not.toBeNull();

		// Leave content away from trigger: closes when pointer moves outside safe zone.
		content.dispatchEvent(pointerEvent('pointerleave', { clientX: 180, clientY: 60 }));
		document.dispatchEvent(pointerEvent('pointermove', { clientX: 250, clientY: 60 }));
		flushSync();
		expect(openTooltipContent()).toBeNull();
	});

	it('opens immediately on keyboard focus, closes on blur/Escape/scroll/window-blur, and ignores pointerdown focus', () => {
		vi.useFakeTimers();
		const target = document.createElement('div');
		document.body.appendChild(target);

		mounted = mount(ChatTooltipHostFixture, {
			target,
			props: {
				badges: [makeBadge('mod', 'Moderator')],
				emotes: [makeEmote('Kappa')],
				delayDuration: 200
			}
		});
		flushSync();

		const timeline = target.querySelector<HTMLElement>('[data-chat-timeline]')!;
		const [badgeTrigger, emoteTrigger] = [
			...target.querySelectorAll<HTMLElement>('[data-chat-tooltip-trigger]')
		];

		// Keyboard focus opens immediately without waiting for delayDuration.
		badgeTrigger.dispatchEvent(new FocusEvent('focus'));
		flushSync();
		const tooltip = openTooltipContent();
		expect(tooltip?.textContent).toContain('Moderator');
		expect(badgeTrigger.getAttribute('aria-describedby')).toBe(tooltip?.id);

		// Scroll during the same frame as focus is ignored (focus-scroll guard).
		timeline.dispatchEvent(new Event('scroll'));
		flushSync();
		expect(openTooltipContent()).not.toBeNull();

		// Next-frame scroll closes the tooltip.
		vi.advanceTimersByTime(25);
		timeline.dispatchEvent(new Event('scroll'));
		flushSync();
		expect(openTooltipContent()).toBeNull();
		expect(badgeTrigger.getAttribute('aria-describedby')).toBeNull();

		// Blur closes focus-opened tooltip.
		emoteTrigger.dispatchEvent(new FocusEvent('focus'));
		flushSync();
		expect(openTooltipContent()?.textContent).toContain('Kappa');
		emoteTrigger.dispatchEvent(new FocusEvent('blur'));
		flushSync();
		expect(openTooltipContent()).toBeNull();

		// Escape closes open tooltip.
		emoteTrigger.dispatchEvent(new FocusEvent('focus'));
		flushSync();
		expect(openTooltipContent()).not.toBeNull();
		document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
		flushSync();
		expect(openTooltipContent()).toBeNull();

		// Window blur closes open tooltip.
		emoteTrigger.dispatchEvent(new FocusEvent('focus'));
		flushSync();
		expect(openTooltipContent()).not.toBeNull();
		window.dispatchEvent(new Event('blur'));
		flushSync();
		expect(openTooltipContent()).toBeNull();

		// Pointerdown followed by focus does not reopen.
		badgeTrigger.dispatchEvent(pointerEvent('pointerdown'));
		badgeTrigger.dispatchEvent(new FocusEvent('focus'));
		document.dispatchEvent(pointerEvent('pointerup'));
		flushSync();
		expect(openTooltipContent()).toBeNull();
	});

	it('closes cleanly when the active trigger is trimmed from the DOM', async () => {
		const target = document.createElement('div');
		document.body.appendChild(target);

		const instance = mount(ChatTooltipHostFixture, {
			target,
			props: {
				emotes: [makeEmote('Kappa')],
				delayDuration: 0
			}
		});
		mounted = instance;
		flushSync();

		const trigger = target.querySelector<HTMLElement>('[data-chat-tooltip-trigger]')!;
		trigger.dispatchEvent(pointerEvent('pointerenter'));
		flushSync();
		expect(openTooltipContent()?.textContent).toContain('Kappa');

		flushSync(() => instance.setEmotes([]));
		await tick();
		await Promise.resolve();
		flushSync();
		expect(openTooltipContent()).toBeNull();
	});

	it('renders emote picker items without nested buttons, hides tier, and closes on selection or picker hide', async () => {
		originalScrollIntoView = Element.prototype.scrollIntoView;
		Element.prototype.scrollIntoView = vi.fn();
		const target = document.createElement('div');
		document.body.appendChild(target);
		const onPickerSelect = vi.fn();

		const instance = mount(ChatTooltipHostFixture, {
			target,
			props: {
				pickerEmotes: [makeEmote('Kappa', 'Global', '1000')],
				pickerVisible: true,
				delayDuration: 0,
				onPickerSelect
			}
		});
		mounted = instance;
		flushSync();

		const pickerButtons = [
			...target.querySelectorAll<HTMLButtonElement>('[data-emote-picker] button')
		];
		expect(pickerButtons.length).toBe(1);
		expect(target.querySelector('[data-emote-picker] button button')).toBeNull();
		expect(target.querySelectorAll('[data-tooltip-trigger]').length).toBe(0);

		pickerButtons[0].dispatchEvent(pointerEvent('pointerenter'));
		flushSync();
		const tooltip = openTooltipContent();
		expect(tooltip?.textContent).toContain('Kappa');
		expect(tooltip?.textContent).not.toContain('Tier:');

		pickerButtons[0].click();
		flushSync();
		expect(onPickerSelect).toHaveBeenCalledOnce();
		expect(openTooltipContent()).toBeNull();

		// Re-open tooltip, then hide the entire picker (e.g., via keyboard Enter/Escape).
		pickerButtons[0].dispatchEvent(pointerEvent('pointerleave'));
		pickerButtons[0].dispatchEvent(pointerEvent('pointerenter'));
		flushSync();
		expect(openTooltipContent()?.textContent).toContain('Kappa');

		flushSync(() => instance.setPickerVisible(false));
		await tick();
		await Promise.resolve();
		flushSync();
		expect(openTooltipContent()).toBeNull();
	});

	it('renders Badge and Emote cleanly without a ChatTooltipHost ancestor', async () => {
		const target = document.createElement('div');
		document.body.appendChild(target);

		const badge = mount(Badge, {
			target,
			props: { badge_ref: makeBadge('mod', 'Moderator') }
		});
		const emote = mount(EmoteView, {
			target,
			props: { emote: makeEmote('Kappa') }
		});
		try {
			flushSync();
			expect(target.querySelectorAll('button[data-chat-tooltip-trigger]').length).toBe(2);
		} finally {
			await unmount(badge);
			await unmount(emote);
		}
	});
});
