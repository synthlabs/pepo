import { flushSync, mount, unmount } from 'svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import {
	clearLoginHandoff,
	consumeLoginHandoff,
	GOOSE_MOVE_DURATION_MS,
	GOOSE_MOVE_EASING,
	HANDOFF_CHECK_FADE_MS,
	setLoginHandoff,
	type LoginHandoffPayload
} from '#lib/auth-transition.ts';
import AppHomePage from '../../src/routes/app/+page.svelte';

describe('login-to-app handoff helper', () => {
	const mounted: Array<ReturnType<typeof mount>> = [];

	afterEach(() => {
		while (mounted.length > 0) {
			const component = mounted.pop();
			if (component) unmount(component);
		}
		document.body.innerHTML = '';
		clearLoginHandoff();
		vi.restoreAllMocks();
	});

	it('allows shell and logo to consume the stored payload once each', () => {
		const payload: LoginHandoffPayload = {
			logo: { left: 432, top: 180, width: 96, height: 96 },
			check: { left: 468, top: 304, width: 24, height: 24 }
		};
		setLoginHandoff(payload);

		expect(consumeLoginHandoff('shell')).toEqual(payload);
		expect(consumeLoginHandoff('shell')).toBeNull();
		expect(consumeLoginHandoff('logo')).toEqual(payload);
		expect(consumeLoginHandoff('logo')).toBeNull();
	});

	it('expires stale handoffs after TTL', () => {
		const now = vi.spyOn(performance, 'now');
		now.mockReturnValue(1000);
		setLoginHandoff({
			logo: { left: 10, top: 20, width: 96, height: 96 },
			check: null
		});

		now.mockReturnValue(3500);
		expect(consumeLoginHandoff('shell')).toBeNull();
		expect(consumeLoginHandoff('logo')).toBeNull();
	});

	it('clears pending handoff explicitly', () => {
		setLoginHandoff({
			logo: { left: 10, top: 20, width: 96, height: 96 },
			check: null
		});
		clearLoginHandoff();
		expect(consumeLoginHandoff('shell')).toBeNull();
		expect(consumeLoginHandoff('logo')).toBeNull();
	});

	it('runs the /app logo FLIP (position + scale) and checkmark fade immediately without duplicating translateX', async () => {
		Object.defineProperty(window, 'matchMedia', {
			configurable: true,
			writable: true,
			value: vi.fn().mockReturnValue({ matches: false })
		});

		let finishCheck!: () => void;
		const checkFinished = new Promise<void>((resolve) => {
			finishCheck = resolve;
		});

		const calls: Array<{
			tagName: string;
			keyframes: Keyframe[] | PropertyIndexedKeyframes | null;
			options?: number | KeyframeAnimationOptions;
		}> = [];

		const originalAnimate = Element.prototype.animate;
		Element.prototype.animate = vi.fn(function (
			this: Element,
			keyframes: Keyframe[] | PropertyIndexedKeyframes | null,
			options?: number | KeyframeAnimationOptions
		) {
			calls.push({ tagName: this.tagName.toLowerCase(), keyframes, options });
			const isCheck = this.hasAttribute('data-handoff-check');
			return {
				cancel: vi.fn(),
				finished: isCheck ? checkFinished : Promise.resolve()
			} as unknown as Animation;
		}) as typeof Element.prototype.animate;

		const rectSpy = vi
			.spyOn(HTMLElement.prototype, 'getBoundingClientRect')
			.mockReturnValue(new DOMRect(528, 320, 80, 80));

		try {
			setLoginHandoff({
				logo: { left: 432, top: 270, width: 96, height: 96 },
				check: { left: 468, top: 376, width: 24, height: 24 }
			});

			const target = document.createElement('div');
			document.body.appendChild(target);
			mounted.push(mount(AppHomePage, { target }));
			flushSync();

			expect(target.querySelector('[data-handoff-check]')).not.toBeNull();
			const homeLogo = target.querySelector('[data-home-logo]');
			expect(homeLogo?.classList.contains('size-20')).toBe(true);
			expect(homeLogo?.classList.contains('size-24')).toBe(false);

			const logoCall = calls.find((call) => call.tagName === 'img');
			const checkCall = calls.find((call) => call.tagName === 'svg');

			expect(logoCall).toBeDefined();
			expect(logoCall?.keyframes).toEqual([
				{ transform: 'translate(-88px, -42px) scale(1.2, 1.2)' },
				{ transform: 'translate(0px, 0px) scale(1, 1)' }
			]);
			expect(logoCall?.options).toEqual({
				duration: GOOSE_MOVE_DURATION_MS,
				easing: GOOSE_MOVE_EASING
			});

			expect(checkCall).toBeDefined();
			expect(checkCall?.options).toEqual({
				duration: HANDOFF_CHECK_FADE_MS,
				fill: 'forwards',
				easing: 'ease-out'
			});

			finishCheck();
			await checkFinished;
			flushSync();
			expect(target.querySelector('[data-handoff-check]')).toBeNull();
		} finally {
			rectSpy.mockRestore();
			Element.prototype.animate = originalAnimate;
		}
	});
});
