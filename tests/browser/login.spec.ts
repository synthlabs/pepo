import assert from 'node:assert/strict';
import { test } from '../support/browser/fixtures';

const TEST_CODE = 'RCHBGSBT';
const TEST_URI = `https://www.twitch.tv/activate?device-code=${TEST_CODE}`;
const TEST_TOKEN = {
	access_token: 'access',
	client_id: 'client',
	login: 'jerod',
	user_id: '42',
	refresh_token: 'refresh',
	expires_in: 3600,
	profile_image_url: '',
	scopes: null
};

for (const theme of ['dark', 'light'] as const) {
	test(`login flow interactions, solid outline, midline reveal, and button morph (${theme})`, async ({
		app
	}) => {
		const { page, evaluate, waitFor, waitForAnimations } = app;
		await app.viewport(960, 720);
		await page.goto('/?harness=login', { waitUntil: 'domcontentloaded' });
		await waitFor('window.loginNative?.ready && !!document.querySelector("[data-login-button]")');
		await evaluate(`document.documentElement.classList.toggle('dark', ${theme === 'dark'})`);

		// Remember the exact logo and primary action button DOM nodes to prove zero remount.
		await evaluate(`
			window.__initialLogo = document.querySelector('[data-login-logo]');
			window.__initialLoginButton = document.querySelector('[data-login-button]');
		`);

		// Screen 1 hierarchy: 160px optically centered goose + borderless icon-only Twitch button.
		const screen1Metrics = await evaluate<{
			logoWidth: number;
			logoHeight: number;
			logoTop: number;
			logoBottom: number;
			buttonWidth: number;
			buttonHeight: number;
			buttonLabel: string;
			buttonAriaLabel: string | null;
			buttonBg: string;
			buttonBorder: string;
		}>(`(() => {
			const logo = document.querySelector('[data-login-logo]').getBoundingClientRect();
			const button = document.querySelector('[data-login-button]');
			const buttonRect = button.getBoundingClientRect();
			const buttonStyle = getComputedStyle(button);
			return {
				logoWidth: Math.round(logo.width),
				logoHeight: Math.round(logo.height),
				logoTop: Math.round(logo.top),
				logoBottom: Math.round(logo.bottom),
				buttonWidth: Math.round(buttonRect.width),
				buttonHeight: Math.round(buttonRect.height),
				buttonLabel: button.textContent.trim(),
				buttonAriaLabel: button.getAttribute('aria-label'),
				buttonBg: buttonStyle.backgroundColor,
				buttonBorder: buttonStyle.borderTopWidth
			};
		})()`);
		assert.equal(screen1Metrics.logoWidth, 160);
		assert.equal(screen1Metrics.logoHeight, 160);
		assert.equal(screen1Metrics.buttonWidth, 36);
		assert.equal(screen1Metrics.buttonHeight, 36);
		assert.equal(screen1Metrics.buttonLabel, '');
		assert.equal(screen1Metrics.buttonAriaLabel, 'Sign in with Twitch');
		assert.equal(screen1Metrics.buttonBg, 'rgba(0, 0, 0, 0)');
		assert.equal(screen1Metrics.buttonBorder, '0px');

		// Flat at rest (DESIGN.md Float-Only Shadow Rule).
		assert.equal(
			await evaluate(
				`document.querySelector('[data-login-logo]').getAttribute('data-highlighted')`
			),
			'false'
		);
		assert.equal(
			await evaluate(`getComputedStyle(document.querySelector('[data-login-logo]')).filter`),
			'none'
		);

		// Hovering the icon-only Twitch button shows the "Sign in with Twitch" tooltip without scaling the goose.
		await page.locator('[data-login-button]').hover();
		await waitFor(
			`document.querySelector('[data-login-tooltip]')?.textContent?.trim() === 'Sign in with Twitch'`
		);
		assert.equal(
			await evaluate(
				`document.querySelector('[data-login-logo]').getAttribute('data-highlighted')`
			),
			'false'
		);
		assert.equal(
			await evaluate(
				`Math.round(document.querySelector('[data-login-logo]').getBoundingClientRect().width)`
			),
			160
		);
		assert.equal(
			await evaluate(`getComputedStyle(document.querySelector('[data-login-logo]')).filter`),
			'none'
		);

		// Hovering the goose logo grows it slightly without adding any outline/filter, then shrinks back on unhover.
		await page.locator('[data-login-logo-trigger]').hover();
		await waitFor(
			`document.querySelector('[data-login-logo]').getAttribute('data-highlighted') === 'true'`
		);
		await waitForAnimations('[data-login-logo]');
		const logoHoverMetrics = await evaluate<{ width: number; filter: string }>(`(() => {
			const logo = document.querySelector('[data-login-logo]');
			return {
				width: Math.round(logo.getBoundingClientRect().width),
				filter: getComputedStyle(logo).filter
			};
		})()`);
		assert(
			logoHoverMetrics.width > 164 && logoHoverMetrics.width <= 174,
			`expected subtle hover grow (~170px), got ${logoHoverMetrics.width}`
		);
		assert.equal(logoHoverMetrics.filter, 'none');

		// Moving pointer away shrinks the goose back to 160px.
		await page.mouse.move(10, 10);
		await waitFor(
			`document.querySelector('[data-login-logo]').getAttribute('data-highlighted') === 'false'`
		);
		await waitForAnimations('[data-login-logo]');
		assert.equal(
			await evaluate(
				`Math.round(document.querySelector('[data-login-logo]').getBoundingClientRect().width)`
			),
			160
		);

		// Clicking the goose logo still starts login.
		await page.locator('[data-login-logo-trigger]').hover();
		await waitFor(
			`document.querySelector('[data-login-logo]').getAttribute('data-highlighted') === 'true'`
		);
		await page.locator('[data-login-logo-trigger]').click();

		// waitingForDeviceCode: goose eases down to 144px anchored at top, Twitch icon swaps to compact spinner.
		await waitFor(
			`document.querySelector('[data-login-phase]')?.getAttribute('data-login-phase') === 'waitingForDeviceCode'`
		);
		await waitForAnimations('[data-login-logo]');
		const waitingMetrics = await evaluate<{
			logoHeight: number;
			logoTop: number;
			sameLogo: boolean;
			sameButton: boolean;
			expanded: string | null;
			busy: string | null;
			ariaLabel: string | null;
			hasSpinner: boolean;
		}>(`(() => {
			const logo = document.querySelector('[data-login-logo]');
			const logoRect = logo.getBoundingClientRect();
			const statusButton = document.querySelector('[data-login-status]');
			return {
				logoHeight: Math.round(logoRect.height),
				logoTop: Math.round(logoRect.top),
				sameLogo: logo === window.__initialLogo,
				sameButton: statusButton === window.__initialLoginButton,
				expanded: statusButton?.getAttribute('data-expanded') ?? null,
				busy: statusButton?.getAttribute('aria-busy') ?? null,
				ariaLabel: statusButton?.getAttribute('aria-label') ?? null,
				hasSpinner: !!document.querySelector('[data-login-spinner]')
			};
		})()`);
		assert.equal(waitingMetrics.logoHeight, 144);
		assert.equal(
			waitingMetrics.logoTop,
			screen1Metrics.logoTop,
			'goose should ease down anchored at top during waitingForDeviceCode'
		);
		assert.equal(waitingMetrics.sameLogo, true);
		assert.equal(waitingMetrics.sameButton, true);
		assert.equal(waitingMetrics.expanded, 'false');
		assert.equal(waitingMetrics.busy, 'true');
		assert.equal(waitingMetrics.ariaLabel, 'Starting sign-in…');
		assert.equal(waitingMetrics.hasSpinner, true);

		// Cancel during waitingForDeviceCode returns cleanly to Screen 1.
		await waitFor(`!!document.querySelector('[data-login-cancel]')`);
		await page.locator('[data-login-cancel]').click();
		await waitFor(
			`document.querySelector('[data-login-phase]')?.getAttribute('data-login-phase') === 'unauthorized'`
		);
		await evaluate(`loginNative.resolveNextLogin({ status: 'error', error: 'stale failure' })`);
		await page.waitForTimeout(50);
		assert.equal(await evaluate(`document.querySelector('[data-login-error]')`), null);
		assert.equal(await evaluate<number>(`loginNative.cancelCalls`), 1);

		// Cancel during showingDeviceCode (before browser auto-open) returns cleanly to Screen 1.
		await page.locator('[data-login-button]').click();
		await waitFor(
			`document.querySelector('[data-login-phase]')?.getAttribute('data-login-phase') === 'waitingForDeviceCode'`
		);
		await evaluate(
			`loginNative.setAuth({ phase: 'showingDeviceCode', device_code: ${JSON.stringify(TEST_CODE)}, verification_uri: ${JSON.stringify(TEST_URI)}, token: null })`
		);
		await waitFor(`!!document.querySelector('[data-device-code-button]')`);
		await waitForAnimations('[data-login-logo]');
		await waitForAnimations('.login-action-label-wrap');
		assert.equal(
			await evaluate(
				`document.querySelector('[data-login-phase]')?.getAttribute('data-login-phase')`
			),
			'deviceCode'
		);
		assert.equal(
			await evaluate(
				`document.querySelector('[data-login-phase]')?.getAttribute('data-auth-phase')`
			),
			'showingDeviceCode'
		);
		assert.equal(
			await evaluate(`document.querySelector('[data-open-browser-button]')?.disabled`),
			true
		);
		assert.equal(
			await evaluate(`document.querySelector('[data-open-browser-button]')?.textContent?.trim()`),
			'Open in browser'
		);
		await page.locator('[data-login-cancel]').click();
		await waitFor(
			`document.querySelector('[data-login-phase]')?.getAttribute('data-login-phase') === 'unauthorized'`
		);
		await evaluate(`loginNative.resolveNextLogin({ status: 'ok', data: { kind: 'cancelled' } })`);
		await page.waitForTimeout(50);
		assert.equal(await evaluate(`document.querySelector('[data-login-error]')`), null);

		// Walk showingDeviceCode -> waitingForAuth and verify midline shrink-up + persistent button morph.
		await page.locator('[data-login-button]').click();
		await waitFor(
			`document.querySelector('[data-login-phase]')?.getAttribute('data-login-phase') === 'waitingForDeviceCode'`
		);
		await evaluate(
			`loginNative.setAuth({ phase: 'showingDeviceCode', device_code: ${JSON.stringify(TEST_CODE)}, verification_uri: ${JSON.stringify(TEST_URI)}, token: null })`
		);
		await waitFor(`!!document.querySelector('[data-device-code-button]')`);
		await waitForAnimations('[data-login-logo]');
		await waitForAnimations('.login-code-slide');
		await waitForAnimations('.login-action-label-wrap');
		await waitForAnimations('.login-url-reveal');
		await evaluate(
			`window.__deviceCodeButton = document.querySelector('[data-device-code-button]')`
		);

		const screen2Metrics = await evaluate<{
			logoHeight: number;
			logoTop: number;
			logoBottom: number;
			sameLogo: boolean;
			samePrimaryButton: boolean;
			openBg: string;
			openBorder: string;
			codeText: string;
		}>(`(() => {
			const logo = document.querySelector('[data-login-logo]');
			const logoRect = logo.getBoundingClientRect();
			const openButton = document.querySelector('[data-open-browser-button]');
			const openStyle = getComputedStyle(openButton);
			return {
				logoHeight: Math.round(logoRect.height),
				logoTop: Math.round(logoRect.top),
				logoBottom: Math.round(logoRect.bottom),
				sameLogo: logo === window.__initialLogo,
				samePrimaryButton: openButton === window.__initialLoginButton,
				openBg: openStyle.backgroundColor,
				openBorder: openStyle.borderTopWidth,
				codeText: document.querySelector('[data-device-code]')?.textContent?.trim() ?? ''
			};
		})()`);
		assert.equal(screen2Metrics.sameLogo, true);
		assert.equal(screen2Metrics.samePrimaryButton, true);
		assert.equal(screen2Metrics.logoHeight, 104);
		assert.equal(
			screen2Metrics.logoTop,
			screen1Metrics.logoTop,
			'goose should shrink upward anchored at top'
		);
		assert(
			screen2Metrics.logoBottom < screen1Metrics.logoBottom - 40,
			'goose bottom should lift upward to open the midline'
		);
		assert.equal(screen2Metrics.openBg, 'rgba(0, 0, 0, 0)');
		assert.equal(screen2Metrics.openBorder, '0px');
		assert.equal(screen2Metrics.codeText, TEST_CODE);

		// Hovering device code shows instructional tooltip; clicking copies code & flips to "Copied!".
		await page.locator('[data-device-code-button]').hover();
		await waitFor(
			`document.querySelector('[data-device-code-tooltip]')?.textContent?.trim() === 'Enter this code on Twitch to confirm your login.'`
		);
		await page.locator('[data-device-code-button]').click();
		await waitFor(
			`document.querySelector('[data-device-code-tooltip]')?.textContent?.trim() === 'Copied!'`
		);
		assert.deepEqual(await evaluate<string[]>(`loginNative.copiedTexts`), [TEST_CODE]);

		// Transition to waitingForAuth keeps exact DOM nodes + copy feedback and activates Open in browser.
		await evaluate(
			`loginNative.setAuth({ phase: 'waitingForAuth', device_code: ${JSON.stringify(TEST_CODE)}, verification_uri: ${JSON.stringify(TEST_URI)}, token: null })`
		);
		await waitFor(
			`document.querySelector('[data-login-phase]')?.getAttribute('data-auth-phase') === 'waitingForAuth'`
		);
		assert.equal(
			await evaluate(`document.querySelector('[data-login-logo]') === window.__initialLogo`),
			true
		);
		assert.equal(
			await evaluate(
				`document.querySelector('[data-device-code-button]') === window.__deviceCodeButton`
			),
			true
		);
		assert.equal(
			await evaluate(
				`document.querySelector('[data-open-browser-button]') === window.__initialLoginButton`
			),
			true
		);
		assert.equal(
			await evaluate(`document.querySelector('[data-device-code-tooltip]')?.textContent?.trim()`),
			'Copied!'
		);
		assert.equal(
			await evaluate(`document.querySelector('[data-open-browser-button]')?.disabled`),
			false
		);

		// Clicking Open in browser calls plugin-opener with exact verification_uri.
		await page.locator('[data-open-browser-button]').click();
		await waitFor(`loginNative.openedUrls.length === 1`);
		assert.deepEqual(await evaluate<string[]>(`loginNative.openedUrls`), [TEST_URI]);

		// Clicking fallback activation URL copies the full URL and flips its bottom tooltip to "Copied!".
		await page.locator('[data-activation-url-button]').click();
		await waitFor(
			`document.querySelector('[data-activation-url-tooltip]')?.textContent?.trim() === 'Copied!'`
		);
		assert.deepEqual(await evaluate<string[]>(`loginNative.copiedTexts`), [TEST_CODE, TEST_URI]);

		// Open-in-browser failure shows inline recovery message without cancelling the flow.
		await evaluate(`loginNative.openUrlError = 'xdg-open failed'`);
		await page.locator('[data-open-browser-button]').click();
		await waitFor(`!!document.querySelector('[data-open-browser-error]')`);
		await evaluate(`loginNative.openUrlError = null`);

		// Cancel from Screen 2 returns cleanly to Screen 1.
		await page.locator('[data-login-cancel]').click();
		await waitFor(
			`document.querySelector('[data-login-phase]')?.getAttribute('data-login-phase') === 'unauthorized'`
		);
		await evaluate(`loginNative.resolveNextLogin({ status: 'ok', data: { kind: 'cancelled' } })`);
		await page.waitForTimeout(50);
		assert.equal(await evaluate(`document.querySelector('[data-login-error]')`), null);

		// Active login failure shows error alert on Screen 1.
		await page.locator('[data-login-button]').click();
		await waitFor(
			`document.querySelector('[data-login-phase]')?.getAttribute('data-login-phase') === 'waitingForDeviceCode'`
		);
		await evaluate(
			`loginNative.resolveNextLogin({ status: 'error', error: 'Could not contact Twitch to start sign-in. Try again.' })`
		);
		await waitFor(`!!document.querySelector('[data-login-error]')`);
		assert.equal(
			await evaluate(`document.querySelector('[data-login-error]')?.textContent?.trim()`),
			'Could not contact Twitch to start sign-in. Try again.'
		);

		// Successful sign-in holds goose at 96px and plays the infinity -> check beats before navigating to /app.
		await page.locator('[data-login-button]').click();
		await waitFor(
			`document.querySelector('[data-login-phase]')?.getAttribute('data-login-phase') === 'waitingForDeviceCode'`
		);
		await evaluate(
			`loginNative.setAuth({ phase: 'authorized', device_code: '', verification_uri: '', token: ${JSON.stringify(TEST_TOKEN)} })`
		);
		await waitFor(
			`document.querySelector('[data-post-auth-step]')?.getAttribute('data-post-auth-step') === 'infinity'`
		);
		assert.equal(
			await evaluate(`document.querySelector('[data-login-logo]') === window.__initialLogo`),
			true
		);
		assert.equal(
			await evaluate(`document.querySelector('[data-login-status]')?.getAttribute('aria-label')`),
			'Signing in…'
		);
		await waitForAnimations('[data-login-logo]');
		assert.equal(
			await evaluate(
				`Math.round(document.querySelector('[data-login-logo]').getBoundingClientRect().height)`
			),
			96
		);
		await evaluate(
			`loginNative.resolveNextLogin({ status: 'ok', data: { kind: 'authorized', token: ${JSON.stringify(TEST_TOKEN)} } })`
		);
		await waitFor(
			`document.querySelector('[data-post-auth-step]')?.getAttribute('data-post-auth-step') === 'check'`
		);
		assert.equal(
			await evaluate(`document.querySelector('[data-login-status]')?.getAttribute('aria-label')`),
			'Signed in'
		);
		await waitFor(`loginNative.navigations.includes('/app')`);
	});
}

test('saved-session startup plays infinity -> check beats before navigating to /app', async ({
	app
}) => {
	const { page, evaluate, waitFor } = app;
	await app.viewport(960, 720);
	await page.goto('/?harness=login&quick=authorized', { waitUntil: 'domcontentloaded' });
	await waitFor(
		`document.querySelector('[data-post-auth-step]')?.getAttribute('data-post-auth-step') === 'infinity'`
	);
	assert.equal(await evaluate<boolean>(`loginNative.navigations.includes('/app')`), false);
	await waitFor(
		`document.querySelector('[data-post-auth-step]')?.getAttribute('data-post-auth-step') === 'check'`
	);
	await waitFor(`loginNative.navigations.includes('/app')`);
});

test('login flow honors prefers-reduced-motion', async ({ app }) => {
	const { page, evaluate, waitFor } = app;
	await page.emulateMedia({ reducedMotion: 'reduce' });
	await app.viewport(960, 720);
	await page.goto('/?harness=login', { waitUntil: 'domcontentloaded' });
	await waitFor('window.loginNative?.ready && !!document.querySelector("[data-login-logo]")');

	assert.equal(
		await evaluate(
			`getComputedStyle(document.querySelector('[data-login-logo]')).transitionDuration`
		),
		'0s'
	);
	await page.locator('[data-login-logo-trigger]').hover();
	await waitFor(
		`document.querySelector('[data-login-logo]').getAttribute('data-highlighted') === 'true'`
	);
	assert.equal(
		await evaluate(
			`Math.round(document.querySelector('[data-login-logo]').getBoundingClientRect().width)`
		),
		160
	);
	assert.equal(
		await evaluate(
			`getComputedStyle(document.querySelector('.login-code-slide')).transitionDuration`
		),
		'0s'
	);
	assert.equal(
		await evaluate(
			`getComputedStyle(document.querySelector('.login-action-label-wrap')).transitionDuration`
		),
		'0s'
	);
});

test('login-to-app handoff moves and scales the goose from 96px to 80px and fades the checkmark', async ({
	app
}) => {
	const { page, evaluate, waitFor, waitForAnimations } = app;
	await page.addInitScript(() => {
		const recorded: Array<{
			target: 'logo' | 'check';
			keyframes: Array<Record<string, unknown>>;
			options: Record<string, unknown> | number | undefined;
		}> = [];
		(window as unknown as Record<string, unknown>).__recordedHandoffAnimations = recorded;
		const originalAnimate = Element.prototype.animate;
		Element.prototype.animate = function (keyframes, options) {
			if (this.hasAttribute('data-home-logo') || this.hasAttribute('data-handoff-check')) {
				recorded.push({
					target: this.hasAttribute('data-home-logo') ? 'logo' : 'check',
					keyframes: Array.isArray(keyframes) ? (keyframes as Array<Record<string, unknown>>) : [],
					options: typeof options === 'object' && options !== null ? { ...options } : options
				});
			}
			return originalAnimate.call(this, keyframes, options);
		};
	});

	await app.viewport(960, 720);
	await page.goto('/?harness=login&quick=authorized&handoff=1', { waitUntil: 'domcontentloaded' });
	await waitFor(
		`document.querySelector('[data-post-auth-step]')?.getAttribute('data-post-auth-step') === 'check'`
	);
	await waitForAnimations('[data-login-logo]');
	assert.equal(
		await evaluate(
			`Math.round(document.querySelector('[data-login-logo]').getBoundingClientRect().height)`
		),
		96
	);

	await waitFor(`!!document.querySelector('[data-home-logo]')`);
	const recorded = await evaluate<
		Array<{
			target: 'logo' | 'check';
			keyframes: Array<{ transform?: string }>;
			options?: { duration?: number };
		}>
	>(`window.__recordedHandoffAnimations`);

	const logoAnim = recorded.find((entry) => entry.target === 'logo');
	const checkAnim = recorded.find((entry) => entry.target === 'check');
	assert(logoAnim, 'expected /app home logo FLIP animation');
	assert(checkAnim, 'expected /app handoff checkmark fade animation');
	assert.equal(logoAnim.options?.duration, 520);
	assert.equal(logoAnim.keyframes.length, 2);
	assert.equal(logoAnim.keyframes[1]?.transform, 'translate(0px, 0px) scale(1, 1)');

	const startTransform = logoAnim.keyframes[0]?.transform ?? '';
	const match = startTransform.match(
		/^translate\((-?[\d.]+)px,\s*(-?[\d.]+)px\)\s+scale\(([\d.]+),\s*([\d.]+)\)$/
	);
	assert(match, `unexpected start transform: ${startTransform}`);
	const dx = Number(match[1]);
	const dy = Number(match[2]);
	const sx = Number(match[3]);
	const sy = Number(match[4]);
	assert(Math.abs(dx) > 50, `expected horizontal handoff movement, got dx=${dx}`);
	assert(Math.abs(dy) > 10, `expected vertical handoff movement, got dy=${dy}`);
	assert(Math.abs(sx - 1.2) < 0.02, `expected sx ~1.2 (96/80), got ${sx}`);
	assert(Math.abs(sy - 1.2) < 0.02, `expected sy ~1.2 (96/80), got ${sy}`);

	await waitForAnimations('[data-home-logo]');
	await waitFor(`!document.querySelector('[data-handoff-check]')`);
	const settled = await evaluate<{ width: number; height: number }>(`(() => {
		const rect = document.querySelector('[data-home-logo]').getBoundingClientRect();
		return { width: Math.round(rect.width), height: Math.round(rect.height) };
	})()`);
	assert.equal(settled.width, 80);
	assert.equal(settled.height, 80);
});

test('login-to-app handoff honors prefers-reduced-motion', async ({ app }) => {
	const { page, evaluate, waitFor } = app;
	await page.emulateMedia({ reducedMotion: 'reduce' });
	await page.addInitScript(() => {
		const recorded: string[] = [];
		(window as unknown as Record<string, unknown>).__recordedHandoffAnimations = recorded;
		const originalAnimate = Element.prototype.animate;
		Element.prototype.animate = function (keyframes, options) {
			if (this.hasAttribute('data-home-logo') || this.hasAttribute('data-handoff-check')) {
				recorded.push(this.hasAttribute('data-home-logo') ? 'logo' : 'check');
			}
			return originalAnimate.call(this, keyframes, options);
		};
	});

	await app.viewport(960, 720);
	await page.goto('/?harness=login&quick=authorized&handoff=1', { waitUntil: 'domcontentloaded' });
	await waitFor(`!!document.querySelector('[data-home-logo]')`);

	assert.deepEqual(await evaluate<string[]>(`window.__recordedHandoffAnimations`), []);
	assert.equal(await evaluate(`document.querySelector('[data-handoff-check]')`), null);
	const settled = await evaluate<{ width: number; height: number }>(`(() => {
		const rect = document.querySelector('[data-home-logo]').getBoundingClientRect();
		return { width: Math.round(rect.width), height: Math.round(rect.height) };
	})()`);
	assert.equal(settled.width, 80);
	assert.equal(settled.height, 80);
});
