import assert from 'node:assert/strict';
import { test } from '../support/browser/fixtures';

interface SidebarHeaderCase {
	name: string;
	width: number;
	open?: boolean;
	theme?: string;
	'no-language'?: boolean;
	'no-tags'?: boolean;
	long?: boolean;
}

const cases: SidebarHeaderCase[] = [
	{ name: 'collapsed-dark', width: 1200, open: false },
	{ name: 'collapsed-light', width: 1200, open: false, theme: 'light' },
	{ name: 'expanded-dark', width: 1200 },
	{ name: 'expanded-light', width: 1200, theme: 'light' },
	{ name: 'fallback-tags', width: 1200, 'no-language': true },
	{ name: 'language-only', width: 1200, 'no-tags': true },
	{ name: 'no-metadata', width: 1200, 'no-language': true, 'no-tags': true },
	{ name: 'narrow-desktop', width: 820, long: true },
	{ name: 'mobile', width: 375, long: true },
	{ name: 'small-mobile', width: 320, long: true }
];

for (const scenario of cases) {
	test(`sidebar and channel header (${scenario.name})`, async ({ app }) => {
		const { cdp, evaluate, waitFor } = app;
		const send = cdp as (method: string, params?: Record<string, unknown>) => Promise<unknown>;

		await app.viewport(scenario.width, 600);
		const params = new URLSearchParams(
			Object.entries(scenario).map(([key, value]) => [key, String(value)])
		);
		params.set('harness', 'sidebar-header');
		await app.page.goto(`/?${params.toString()}`, { waitUntil: 'domcontentloaded' });
		await waitFor(
			'document.querySelector("[data-header-viewers]")?.textContent.trim() === "4,646"'
		);
		await app.waitForAnimations(
			'[data-sidebar="panel"], [data-sidebar="header"], [data-sidebar-search]'
		);

		const layout = await evaluate<{
			overflow: boolean;
			height: number;
			pills: number;
			label: string | undefined;
			trigger: boolean;
		}>(`({
			overflow: document.documentElement.scrollWidth > innerWidth,
			height: document.querySelector('[data-preview-header]').getBoundingClientRect().height,
			pills: document.querySelector('[data-header-tags]')?.children.length ?? 0,
			label: document.querySelector('[data-header-tags]')?.textContent.trim(),
			trigger: !!document.querySelector('[data-header-tags-trigger]')
		})`);

		assert.equal(layout.overflow, false, scenario.name + ' horizontal overflow');
		assert.equal(layout.height, 48, scenario.name + ' header height');
		if (scenario.width === 1200) {
			assert.equal(
				layout.pills,
				scenario['no-language'] && scenario['no-tags'] ? 0 : 1,
				scenario.name + ' one pill'
			);
			assert.equal(
				layout.label,
				scenario['no-language'] ? (scenario['no-tags'] ? undefined : 'Tags') : 'English'
			);
			assert.equal(layout.trigger, !scenario['no-tags'], scenario.name + ' tooltip availability');
		}

		if (scenario.open === false) {
			const styles: {
				width: number;
				height: number;
				left: number;
				railWidth: number;
				background: string;
				color: string;
				radius: string;
			}[] = [];
			for (const selector of [
				'[data-sidebar="header"] [data-sidebar="trigger"]',
				'[data-sidebar-home]',
				'[data-sidebar="header"] [data-popover-trigger]',
				'[data-sidebar="content"] [data-sidebar="menu-button"]',
				'[data-sidebar="footer"] [data-sidebar="menu-button"]'
			]) {
				assert(
					await evaluate(`!!document.querySelector(${JSON.stringify(selector)})`),
					`Missing ${selector}`
				);
				const center = await evaluate<{ x: number; y: number }>(
					`(() => { const r = document.querySelector(${JSON.stringify(selector)}).getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; })()`
				);
				await send('Input.dispatchMouseEvent', { type: 'mouseMoved', ...center });
				await waitFor(
					`getComputedStyle(document.querySelector(${JSON.stringify(selector)})).backgroundColor !== 'rgba(0, 0, 0, 0)'`
				);
				await app.waitForAnimations(selector);
				styles.push(
					await evaluate(`(() => {
						const el = document.querySelector(${JSON.stringify(selector)}), r = el.getBoundingClientRect(), s = getComputedStyle(el);
						const rail = document.querySelector('[data-sidebar="sidebar"]').getBoundingClientRect();
						return { width: r.width, height: r.height, left: r.left, railWidth: rail.width,
							background: s.backgroundColor, color: s.color, radius: s.borderRadius };
					})()`)
				);
			}
			for (const style of styles) {
				assert.equal(style.height, 40, scenario.name + ' 40px hover height');
				assert.equal(style.left, 0, scenario.name + ' full rail hover');
				assert.equal(style.width, style.railWidth, scenario.name + ' full rail hover width');
				assert.equal(style.background, styles[3].background, scenario.name + ' shared hover color');
				assert.notEqual(
					style.background,
					'rgba(0, 0, 0, 0)',
					scenario.name + ' visible hover background'
				);
				assert.equal(style.color, styles[3].color, scenario.name + ' shared hover foreground');
				assert.equal(style.radius, styles[3].radius, scenario.name + ' shared corner radius');
			}
			const centers = await evaluate<number[]>(
				`Array.from(document.querySelectorAll('[data-sidebar="header"] svg')).map(el => { const r = el.getBoundingClientRect(); return r.y + r.height / 2; })`
			);
			assert.deepEqual(
				centers.sort((a, b) => a - b),
				[24, 72, 120],
				scenario.name + ' collapse, Home, Search icon centers'
			);
		}

		if (scenario.width >= 768) {
			type Rect = {
				x: number;
				y: number;
				width: number;
				height: number;
				right: number;
				bottom: number;
			};
			const controls = await evaluate<{
				search: Rect;
				home: Rect;
				toggle: Rect;
				header: Rect;
				sidebar: Rect;
			}>(`(() => {
				const rect = selector => {
					const r = document.querySelector(selector).getBoundingClientRect();
					return { x: r.x, y: r.y, width: r.width, height: r.height, right: r.right, bottom: r.bottom };
				};
				return {
					search: rect('[data-sidebar-search] input, [data-sidebar-search] [data-popover-trigger]'),
					home: rect('[data-sidebar-home]'),
					toggle: rect('[data-sidebar="header"] [data-sidebar="trigger"]'),
					header: rect('[data-sidebar="header"]'),
					sidebar: rect('[data-sidebar="panel"]')
				};
			})()`);
			assert.equal(
				controls.sidebar.width,
				scenario.open === false ? 48 : 256,
				scenario.name + ' sidebar width'
			);
			assert.equal(
				controls.header.height,
				scenario.open === false ? 144 : 48,
				scenario.name + ' controls height'
			);
			if (scenario.open === false) {
				assert(controls.toggle.bottom <= controls.home.y, scenario.name + ' collapse above Home');
				assert(controls.home.bottom <= controls.search.y, scenario.name + ' Home above Search');
			} else {
				assert(controls.search.right <= controls.home.x, scenario.name + ' Search before Home');
				assert(controls.home.right <= controls.toggle.x, scenario.name + ' Home before collapse');
				assert.equal(controls.search.y, controls.home.y, scenario.name + ' aligned Home');
				assert.equal(controls.home.y, controls.toggle.y, scenario.name + ' aligned collapse');
			}

			await send('Input.dispatchMouseEvent', {
				type: 'mouseMoved',
				x: controls.home.x + controls.home.width / 2,
				y: controls.home.y + controls.home.height / 2
			});
			const homeTooltip = `Array.from(document.querySelectorAll('[data-tooltip-content]')).some(el => el.textContent.trim() === 'Home' && el.dataset.state !== 'closed' && el.getBoundingClientRect().width > 0)`;
			await waitFor(homeTooltip);
			await send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: scenario.width - 5, y: 400 });
			await evaluate(
				`document.querySelector('[data-sidebar="header"] [data-sidebar="trigger"]').focus()`
			);
			for (const type of ['keyDown', 'keyUp']) {
				await send('Input.dispatchKeyEvent', { type, key: 'Tab', code: 'Tab', modifiers: 8 });
			}
			await waitFor(`document.activeElement === document.querySelector('[data-sidebar-home]')`);
			await waitFor(homeTooltip);
			assert.equal(
				await evaluate(`getComputedStyle(document.activeElement).boxShadow !== 'none'`),
				true,
				scenario.name + ' Home keyboard focus ring'
			);
			await evaluate('document.activeElement.blur()');

			if (scenario.open === false) {
				await evaluate(
					`document.querySelector('[data-sidebar-search] [data-popover-trigger]').click()`
				);
				await waitFor(`document.activeElement === document.querySelector('#search-floating')`);
				assert.equal(
					await evaluate(`!!document.querySelector('[data-sidebar-home]')`),
					true,
					scenario.name + ' Home remains beside popover'
				);
				assert.equal(
					await evaluate(
						`document.querySelector('[data-sidebar="header"]').getBoundingClientRect().height`
					),
					144
				);
				for (const type of ['keyDown', 'keyUp']) {
					await send('Input.dispatchKeyEvent', { type, key: 'Escape', code: 'Escape' });
				}
				await waitFor(`!document.querySelector('#search-floating')`);
			} else {
				await evaluate(`(() => {
					const input = document.querySelector('[data-sidebar-search] input');
					input.value = 'maya'; input.dispatchEvent(new Event('input', { bubbles: true })); input.focus();
				})()`);
				await waitFor(`!document.querySelector('[data-sidebar-home]')`);
				await waitFor(
					`document.querySelector('[data-sidebar-search] input')?.getBoundingClientRect().width === ${controls.search.width + 40}`
				);
				assert.equal(
					await evaluate(
						`document.querySelector('[data-sidebar-search] input').getBoundingClientRect().width`
					),
					controls.search.width + 40,
					scenario.name + ' focused input expands'
				);
				for (const type of ['keyDown', 'keyUp']) {
					await send('Input.dispatchKeyEvent', { type, key: 'Tab', code: 'Tab' });
				}
				await waitFor(`document.activeElement?.textContent.trim() === 'Clear search'`);
				assert.equal(
					await evaluate(`!!document.querySelector('[data-sidebar-home]')`),
					false,
					scenario.name + ' clear button keeps Home hidden'
				);
				await evaluate('document.activeElement.click()');
				await waitFor(
					`document.activeElement === document.querySelector('[data-sidebar-search] input') && document.activeElement.value === ''`
				);
				assert.equal(
					await evaluate(`!!document.querySelector('[data-sidebar-home]')`),
					false,
					scenario.name + ' cleared input keeps focus layout'
				);
				await evaluate(
					`document.querySelector('[data-sidebar="header"] [data-sidebar="trigger"]').focus()`
				);
				await waitFor(`!!document.querySelector('[data-sidebar-home]')`);
				await waitFor(
					`document.querySelector('[data-sidebar-search] input')?.getBoundingClientRect().width === ${controls.search.width}`
				);
				assert.equal(
					await evaluate(
						`document.querySelector('[data-sidebar-search] input').getBoundingClientRect().width`
					),
					controls.search.width,
					scenario.name + ' empty input shrinks on blur'
				);
				await evaluate(`(() => {
					const input = document.querySelector('[data-sidebar-search] input');
					input.focus(); input.value = 'maya'; input.dispatchEvent(new Event('input', { bubbles: true }));
				})()`);
				await waitFor(`!document.querySelector('[data-sidebar-home]')`);
				await evaluate(
					`document.querySelector('[data-sidebar="header"] [data-sidebar="trigger"]').focus()`
				);
				await waitFor(`!!document.querySelector('[data-sidebar-home]')`);
				await waitFor(
					`document.querySelector('[data-sidebar-search] input')?.getBoundingClientRect().width === ${controls.search.width}`
				);
				assert.equal(
					await evaluate(
						`document.querySelector('[data-sidebar-search] input').getBoundingClientRect().width`
					),
					controls.search.width,
					scenario.name + ' filled input shrinks on blur'
				);
				assert.equal(
					await evaluate(`document.querySelector('[data-sidebar-search] input').value`),
					'maya',
					scenario.name + ' blur preserves query'
				);
			}
		}

		if (layout.trigger) {
			const center = await evaluate<{ x: number; y: number }>(
				`(() => { const r = document.querySelector('[data-header-tags-trigger]').getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; })()`
			);
			await send('Input.dispatchMouseEvent', { type: 'mouseMoved', ...center });
			const tooltip = await waitFor<{ tags: string[]; overflow: boolean }>(`(() => {
				const el = document.querySelector('[data-header-tags-tooltip]'); if (!el?.getBoundingClientRect().width) return null;
				return { tags: Array.from(el.children).map(tag => tag.textContent), overflow: Array.from(el.children).some(tag => tag.scrollWidth > tag.clientWidth + 1) };
			})()`);
			assert.deepEqual(tooltip.tags, [
				'Hair',
				'DropsEnabled',
				'AnExceptionallyLongTagThatShouldRemainFullyReadable'
			]);
			assert.equal(tooltip.overflow, false, scenario.name + ' wrapped full tag text');
			await send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: scenario.width - 5, y: 400 });
			await send('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Escape', code: 'Escape' });
		}

		if (scenario.name === 'expanded-dark') {
			const result = await evaluate(`(async () => {
				const wait = (fn) => new Promise((resolve, reject) => {
					const deadline = performance.now() + 5000;
					const tick = () => {
						const value = fn();
						if (value) resolve(value);
						else if (performance.now() > deadline) reject(new Error('Timed out waiting for sidebar transition'));
						else requestAnimationFrame(tick);
					};
					tick();
				});
				const input = document.querySelector('[data-sidebar="header"] input');
				const toggle = document.querySelector('[data-sidebar="header"] [data-sidebar="trigger"]');
				const rect = node => node.getBoundingClientRect();
				const aligned = rect(input).y === rect(toggle).y && rect(input).height === rect(toggle).height;
				input.value = 'maya'; input.dispatchEvent(new Event('input', { bubbles: true })); input.focus();
				toggle.click();
				const collapsed = await wait(() => {
					const trigger = document.querySelector('[data-popover-trigger]');
					return trigger && document.activeElement === trigger ? trigger : null;
				});
				const collapsedFocus = document.activeElement === collapsed;
				toggle.click();
				const expanded = await wait(() => {
					const field = document.querySelector('[data-sidebar="header"] input');
					return field && document.activeElement === field ? field : null;
				});
				return {
					aligned,
					collapsedFocus,
					value: expanded.value,
					expandedFocus: document.activeElement === expanded
				};
			})()`);
			assert.deepEqual(
				result,
				{ aligned: true, collapsedFocus: true, value: 'maya', expandedFocus: true },
				'search query and focus survive both transitions'
			);
			await evaluate(
				`document.querySelector('[data-sidebar="header"] [data-sidebar="trigger"]').focus()`
			);
			await waitFor(`!!document.querySelector('[data-sidebar-home]')`);
		}

		if (scenario.width < 768) {
			await evaluate(`document.querySelector('[data-mobile-opener]').click()`);
			await waitFor(`document.querySelector('[data-mobile="true"] input')`);
			assert.equal(
				await evaluate(`document.querySelector('[data-mobile="true"] input').readOnly`),
				false,
				'editable mobile search'
			);
			assert.equal(
				await evaluate(`!!document.querySelector('[data-popover-trigger]')`),
				false,
				'inline mobile search'
			);
		}
	});
}

for (const open of [true, false] as const) {
	test(`sidebar channel cache recovery, updates, and overflow (${open ? 'expanded' : 'collapsed'})`, async ({
		app
	}) => {
		const { evaluate, waitFor } = app;
		await app.viewport(1200, 600);
		await app.page.goto(`/?harness=sidebar-header&cache=loading&open=${open}`, {
			waitUntil: 'domcontentloaded'
		});
		await waitFor(`!!document.querySelector('[data-sidebar-following-state="loading"]')`);
		await app.waitForAnimations(
			'[data-sidebar="panel"], [data-sidebar="header"], [data-sidebar-search]'
		);
		assert.equal(
			await evaluate('document.documentElement.scrollWidth > innerWidth'),
			false,
			'loading state horizontal overflow'
		);

		await evaluate(`sidebarNative.setCache({
			channels: {},
			load_state: 'error',
			last_refreshed_at: null
		})`);
		await waitFor(`!!document.querySelector('[data-sidebar-following-state="error"]')`);
		assert.equal(
			await evaluate('document.documentElement.scrollWidth > innerWidth'),
			false,
			'error state horizontal overflow'
		);
		if (open) {
			await evaluate(`document.querySelector('[data-sidebar-open-background-activity]').click()`);
			assert.equal(
				await evaluate('sidebarNative.networkOpens'),
				1,
				'error state button opens shared Background activity'
			);
		}

		// Offline-to-online recovery populates Following without remounting the sidebar.
		await evaluate(`window.initialSidebar = document.querySelector('[data-sidebar="sidebar"]');
		sidebarNative.setCache({
			channels: {
				zeta: {
					broadcaster_id: '2',
					login: 'zeta',
					display_name: 'Zeta',
					profile_image_url: '',
					is_live: false,
					is_partner: false,
					is_followed: true,
					is_joined: false,
					stream: null
				},
				maya: {
					broadcaster_id: '1',
					login: 'maya',
					display_name: 'Maya',
					profile_image_url: '',
					is_live: true,
					is_partner: true,
					is_followed: true,
					is_joined: true,
					stream: {
						game_id: 'g',
						game_name: 'Game',
						id: 's1',
						language: 'en',
						is_mature: false,
						started_at: '2026-01-01T00:00:00Z',
						tags: [],
						thumbnail_url: '',
						title: 'Recovered live',
						user_id: '1',
						user_name: 'Maya',
						user_login: 'maya',
						viewer_count: 150
					}
				}
			},
			load_state: 'ready',
			last_refreshed_at: 1700000000000
		})`);
		await waitFor(`document.querySelectorAll('[data-sidebar-following-list] a').length === 2`);
		assert.equal(
			await evaluate(
				`window.initialSidebar === document.querySelector('[data-sidebar="sidebar"]')`
			),
			true,
			'recovery preserves sidebar instance without remounting'
		);
		assert.deepEqual(
			await evaluate(
				`Array.from(document.querySelectorAll('[data-sidebar-following-list] a'), a => a.getAttribute('href'))`
			),
			['/app/chat/twitch/maya', '/app/chat/twitch/zeta'],
			'live followed channel sorts before offline followed channel'
		);

		// Follow/unfollow, metadata update, and active non-followed extra channel.
		await evaluate(`sidebarNative.setPath('/app/chat/twitch/summit1g');
		sidebarNative.setCache({
			channels: {
				maya: {
					broadcaster_id: '1',
					login: 'maya',
					display_name: 'Maya Renamed',
					profile_image_url: '',
					is_live: false,
					is_partner: true,
					is_followed: true,
					is_joined: false,
					stream: null
				},
				summit1g: {
					broadcaster_id: '9',
					login: 'summit1g',
					display_name: 'summit1g',
					profile_image_url: '',
					is_live: true,
					is_partner: true,
					is_followed: false,
					is_joined: true,
					stream: null
				}
			},
			load_state: 'ready',
			last_refreshed_at: 1700000001000
		})`);
		await waitFor(
			`document.querySelectorAll('[data-sidebar-following-list] a').length === 1 && !!document.querySelector('[data-sidebar-extra-channel] a[href="/app/chat/twitch/summit1g"]')`
		);
		assert.equal(
			await evaluate(
				`document.querySelector('[data-sidebar-following-list] a')?.textContent.includes('Maya Renamed')`
			),
			true,
			'display name updates reactively'
		);

		await evaluate(`sidebarNative.setPath('/app')`);
		await waitFor(`!document.querySelector('[data-sidebar-extra-channel]')`);
		assert.equal(
			await evaluate('document.documentElement.scrollWidth > innerWidth'),
			false,
			'populated state horizontal overflow'
		);
	});
}

test('sidebar active indicator slides between channels, tracks collapse and mobile, and respects reduced motion', async ({
	app
}) => {
	const { evaluate, page, waitFor } = app;

	await app.viewport(1200, 600);
	await page.goto('/?harness=sidebar-header&path=/app/chat/twitch/alpha', {
		waitUntil: 'domcontentloaded'
	});
	await waitFor('!!document.querySelector("[data-sidebar-following-list]")');
	await evaluate(`sidebarNative.setCache({
		channels: {
			alpha: {
				broadcaster_id: '1',
				login: 'alpha',
				display_name: 'Alpha',
				profile_image_url: '',
				is_live: false,
				is_partner: false,
				is_followed: true,
				is_joined: false,
				stream: null
			},
			beta: {
				broadcaster_id: '2',
				login: 'beta',
				display_name: 'Beta',
				profile_image_url: '',
				is_live: false,
				is_partner: false,
				is_followed: true,
				is_joined: false,
				stream: null
			},
			gamma: {
				broadcaster_id: '3',
				login: 'gamma',
				display_name: 'Gamma',
				profile_image_url: '',
				is_live: false,
				is_partner: false,
				is_followed: true,
				is_joined: false,
				stream: null
			},
			guest: {
				broadcaster_id: '4',
				login: 'guest',
				display_name: 'Guest',
				profile_image_url: '',
				is_live: true,
				is_partner: false,
				is_followed: false,
				is_joined: true,
				stream: null
			}
		},
		load_state: 'ready',
		last_refreshed_at: 1700000000000
	})`);
	await waitFor(
		`document.querySelector('[data-sidebar-active-indicator]')?.getAttribute('data-state') === 'visible'`
	);
	await app.waitForAnimations(
		'[data-sidebar="panel"], [data-sidebar="header"], [data-sidebar-search], [data-sidebar-active-indicator], [data-sidebar-active-indicator-bar]'
	);
	// Wait two frames so post-mount presence transitions are enabled.
	await evaluate('new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)))');

	const measureAlignment = async (href: string) =>
		evaluate<{
			indicatorTop: number;
			indicatorLeft: number;
			indicatorWidth: number;
			indicatorHeight: number;
			itemTop: number;
			itemHeight: number;
			sidebarLeft: number;
			state: string | null;
			sliding: string | null;
			barOpacity: string;
		}>(`(() => {
			const indicator = document.querySelector('[data-sidebar-active-indicator]');
			const bar = document.querySelector('[data-sidebar-active-indicator-bar]');
			const item = document.querySelector('a[href="${href}"]')?.closest('[data-sidebar="menu-item"]');
			const sidebar = document.querySelector('[data-sidebar="sidebar"]');
			const ir = indicator.getBoundingClientRect();
			const tr = item.getBoundingClientRect();
			const sr = sidebar.getBoundingClientRect();
			return {
				indicatorTop: ir.top,
				indicatorLeft: ir.left,
				indicatorWidth: ir.width,
				indicatorHeight: ir.height,
				itemTop: tr.top,
				itemHeight: tr.height,
				sidebarLeft: sr.left,
				state: indicator.getAttribute('data-state'),
				sliding: indicator.getAttribute('data-sliding'),
				barOpacity: getComputedStyle(bar).opacity
			};
		})()`);

	const assertAligned = (m: Awaited<ReturnType<typeof measureAlignment>>, label: string) => {
		assert.equal(m.state, 'visible', `${label} visible`);
		assert.equal(m.barOpacity, '1', `${label} bar opacity`);
		assert.equal(m.indicatorWidth, 4, `${label} 4px width`);
		assert(
			Math.abs(m.indicatorLeft - m.sidebarLeft) < 1,
			`${label} left aligned (${m.indicatorLeft} vs ${m.sidebarLeft})`
		);
		assert(
			Math.abs(m.indicatorTop - m.itemTop) < 1,
			`${label} top aligned (${m.indicatorTop} vs ${m.itemTop})`
		);
		assert(
			Math.abs(m.indicatorHeight - m.itemHeight) < 1,
			`${label} height aligned (${m.indicatorHeight} vs ${m.itemHeight})`
		);
	};

	const activeTransitions = async (selector: string) =>
		evaluate<string[]>(
			`document.querySelector(${JSON.stringify(selector)}).getAnimations().filter(a => 'transitionProperty' in a && a.playState === 'running').map(a => a.transitionProperty)`
		);

	assertAligned(await measureAlignment('/app/chat/twitch/alpha'), 'initial expanded');

	// Switch within Following: runs a real transform transition and settles on Gamma.
	await evaluate(`sidebarNative.setPath('/app/chat/twitch/gamma')`);
	await waitFor(
		`document.querySelector('a[href="/app/chat/twitch/gamma"]')?.getAttribute('aria-current') === 'page'`
	);
	assert(
		(await activeTransitions('[data-sidebar-active-indicator]')).includes('transform'),
		'channel switch animates transform'
	);
	await app.waitForAnimations('[data-sidebar-active-indicator]');
	assertAligned(await measureAlignment('/app/chat/twitch/gamma'), 'after switch to gamma');

	// Switch to unfollowed extra_channel and back across the Following header.
	await evaluate(`sidebarNative.setPath('/app/chat/twitch/guest')`);
	await waitFor(
		`!!document.querySelector('[data-sidebar-extra-channel] a[href="/app/chat/twitch/guest"]')`
	);
	assert(
		(await activeTransitions('[data-sidebar-active-indicator]')).includes('transform'),
		'cross-group switch to extra channel animates transform'
	);
	await app.waitForAnimations('[data-sidebar-active-indicator]');
	assertAligned(await measureAlignment('/app/chat/twitch/guest'), 'after switch to extra guest');

	await evaluate(`sidebarNative.setPath('/app/chat/twitch/beta')`);
	await waitFor(`!document.querySelector('[data-sidebar-extra-channel]')`);
	assert(
		(await activeTransitions('[data-sidebar-active-indicator]')).includes('transform'),
		'cross-group switch back to Following animates transform'
	);
	await app.waitForAnimations('[data-sidebar-active-indicator]');
	assertAligned(await measureAlignment('/app/chat/twitch/beta'), 'after switch back to beta');

	const assertFade = async (path: string, state: 'hidden' | 'visible') => {
		// A Playwright round trip can outlast the entire 150ms fade.
		const recording = await page.evaluateHandle(() => {
			const indicator = document.querySelector<HTMLElement>('[data-sidebar-active-indicator]');
			const bar = indicator?.querySelector('[data-sidebar-active-indicator-bar]');
			if (!indicator || !bar) throw new Error('Missing sidebar indicator or bar');
			const slides: string[] = [];
			const fades: string[] = [];
			const record = (event: TransitionEvent) => {
				if (event.target === indicator) slides.push(event.propertyName);
				if (event.target === bar) fades.push(event.propertyName);
			};
			indicator.addEventListener('transitionrun', record);
			return () => {
				indicator.removeEventListener('transitionrun', record);
				return { slides, fades, opacity: getComputedStyle(bar).opacity };
			};
		});
		try {
			await evaluate(`sidebarNative.setPath(${JSON.stringify(path)})`);
			await waitFor(
				`document.querySelector('[data-sidebar-active-indicator]')?.getAttribute('data-state') === '${state}'`
			);
			await app.waitForAnimations(
				'[data-sidebar-active-indicator], [data-sidebar-active-indicator-bar]'
			);
			const { slides, fades, opacity } = await recording.evaluate((stop) => stop());
			assert.deepEqual(slides, [], `indicator does not slide when becoming ${state}`);
			assert(fades.includes('opacity'), `indicator fades when becoming ${state}`);
			assert.equal(opacity, state === 'hidden' ? '0' : '1');
		} finally {
			await recording.dispose();
		}
	};

	const betaTop = (await measureAlignment('/app/chat/twitch/beta')).indicatorTop;
	await assertFade('/app', 'hidden');
	assert(
		Math.abs(
			(await evaluate<number>(
				`document.querySelector('[data-sidebar-active-indicator]').getBoundingClientRect().top`
			)) - betaTop
		) < 1,
		'indicator stays in place while fading out'
	);

	await assertFade('/app/chat/twitch/alpha', 'visible');
	assertAligned(await measureAlignment('/app/chat/twitch/alpha'), 'after reappearing on alpha');

	// Reordering channels while staying on alpha snaps without sliding.
	await evaluate(`(() => {
		const next = JSON.parse(JSON.stringify(sidebarNative.cache.obj.providers.twitch));
		next.channels.gamma.is_live = true;
		sidebarNative.setCache(next);
	})()`);
	await waitFor(
		`document.querySelector('[data-sidebar-following-list] a')?.getAttribute('href') === '/app/chat/twitch/gamma'`
	);
	assert.deepEqual(
		await activeTransitions('[data-sidebar-active-indicator]'),
		[],
		'list reorder does not slide'
	);
	assertAligned(await measureAlignment('/app/chat/twitch/alpha'), 'after live reorder');

	// Collapse to icon rail, slide while collapsed, and expand back.
	await page.click('[data-sidebar="header"] [data-sidebar="trigger"]');
	await app.waitForAnimations(
		'[data-sidebar="panel"], [data-sidebar="header"], [data-sidebar-search], [data-sidebar="group-label"], [data-sidebar="menu"]'
	);
	await evaluate('new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)))');
	assertAligned(await measureAlignment('/app/chat/twitch/alpha'), 'collapsed icon rail');

	await evaluate(`sidebarNative.setPath('/app/chat/twitch/beta')`);
	await waitFor(
		`document.querySelector('a[href="/app/chat/twitch/beta"]')?.getAttribute('aria-current') === 'page'`
	);
	assert(
		(await activeTransitions('[data-sidebar-active-indicator]')).includes('transform'),
		'channel switch slides while collapsed'
	);
	await app.waitForAnimations('[data-sidebar-active-indicator]');
	assertAligned(await measureAlignment('/app/chat/twitch/beta'), 'after switch while collapsed');

	await page.click('[data-sidebar="header"] [data-sidebar="trigger"]');
	await app.waitForAnimations(
		'[data-sidebar="panel"], [data-sidebar="header"], [data-sidebar-search], [data-sidebar="group-label"], [data-sidebar="menu"]'
	);
	await evaluate('new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)))');
	assertAligned(await measureAlignment('/app/chat/twitch/beta'), 'after re-expanding');

	// Mobile drawer: aligns on open and slides between channels.
	await app.viewport(375, 600);
	await waitFor('!!document.querySelector("[data-mobile-opener]")');
	await page.click('[data-mobile-opener]');
	await waitFor(
		`document.querySelector('[data-sidebar="sidebar"][data-mobile="true"] [data-sidebar-active-indicator]')?.getAttribute('data-state') === 'visible'`
	);
	await app.waitForAnimations('[data-sidebar="sidebar"][data-mobile="true"]');
	await evaluate('new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)))');
	const measureMobile = async (href: string) =>
		evaluate<{
			indicatorTop: number;
			indicatorLeft: number;
			indicatorWidth: number;
			indicatorHeight: number;
			itemTop: number;
			itemHeight: number;
			sidebarLeft: number;
			state: string | null;
			sliding: string | null;
			barOpacity: string;
		}>(`(() => {
			const sidebar = document.querySelector('[data-sidebar="sidebar"][data-mobile="true"]');
			const indicator = sidebar.querySelector('[data-sidebar-active-indicator]');
			const bar = sidebar.querySelector('[data-sidebar-active-indicator-bar]');
			const item = sidebar.querySelector('a[href="${href}"]')?.closest('[data-sidebar="menu-item"]');
			const ir = indicator.getBoundingClientRect();
			const tr = item.getBoundingClientRect();
			const sr = sidebar.getBoundingClientRect();
			return {
				indicatorTop: ir.top,
				indicatorLeft: ir.left,
				indicatorWidth: ir.width,
				indicatorHeight: ir.height,
				itemTop: tr.top,
				itemHeight: tr.height,
				sidebarLeft: sr.left,
				state: indicator.getAttribute('data-state'),
				sliding: indicator.getAttribute('data-sliding'),
				barOpacity: getComputedStyle(bar).opacity
			};
		})()`);
	assertAligned(await measureMobile('/app/chat/twitch/beta'), 'mobile sheet open');

	await evaluate(`sidebarNative.setPath('/app/chat/twitch/gamma')`);
	await waitFor(
		`document.querySelector('[data-sidebar="sidebar"][data-mobile="true"] a[href="/app/chat/twitch/gamma"]')?.getAttribute('aria-current') === 'page'`
	);
	assert(
		(
			await activeTransitions(
				'[data-sidebar="sidebar"][data-mobile="true"] [data-sidebar-active-indicator]'
			)
		).includes('transform'),
		'mobile sheet channel switch animates transform'
	);
	await app.waitForAnimations(
		'[data-sidebar="sidebar"][data-mobile="true"] [data-sidebar-active-indicator]'
	);
	assertAligned(await measureMobile('/app/chat/twitch/gamma'), 'mobile sheet after switch');

	// Reduced motion disables slide and presence transitions completely.
	await app.viewport(1200, 600);
	await waitFor('!!document.querySelector("[data-sidebar=panel]")');
	await page.emulateMedia({ reducedMotion: 'reduce' });
	await evaluate(`sidebarNative.setPath('/app/chat/twitch/alpha')`);
	await waitFor(
		`document.querySelector('a[href="/app/chat/twitch/alpha"]')?.getAttribute('aria-current') === 'page'`
	);
	assert.deepEqual(
		await activeTransitions('[data-sidebar-active-indicator]'),
		[],
		'reduced motion disables slide transition'
	);
	assertAligned(
		await measureAlignment('/app/chat/twitch/alpha'),
		'reduced motion instant alignment'
	);
});

test('matching logins link to separate provider rooms and highlight only the active room', async ({
	app
}) => {
	const { evaluate, page, waitFor } = app;
	await page.goto('/?harness=sidebar-header&path=/app/chat/twitch/maya', {
		waitUntil: 'domcontentloaded'
	});
	await waitFor(
		`document.querySelector('a[href="/app/chat/twitch/maya"]')?.getAttribute('aria-current') === 'page'`
	);
	await evaluate(
		`sidebarNative.cache.obj.providers.fixture = JSON.parse(JSON.stringify(sidebarNative.cache.obj.providers.twitch))`
	);
	await waitFor(`!!document.querySelector('a[href="/app/chat/fixture/maya"]')`);
	await evaluate(`sidebarNative.setPath('/app/chat/fixture/maya')`);
	await waitFor(
		`document.querySelector('a[href="/app/chat/fixture/maya"]')?.getAttribute('aria-current') === 'page'`
	);
	assert.equal(
		await evaluate(
			`document.querySelector('a[href="/app/chat/twitch/maya"]')?.getAttribute('aria-current')`
		),
		null
	);
});

test('sidebar rail stays within panel bounds and compositor layer without overhanging main', async ({
	app
}) => {
	const { evaluate, page, waitFor } = app;
	const layerSession = await page.context().newCDPSession(page);
	let latestLayers: Array<{
		layerId: string;
		width: number;
		height: number;
		drawsContent: boolean;
		backendNodeId?: number;
	}> = [];
	layerSession.on('LayerTree.layerTreeDidChange', (event) => {
		if (event.layers) latestLayers = event.layers;
	});

	try {
		await app.viewport(1200, 600);
		await page.goto('/?harness=sidebar-header&open=false', { waitUntil: 'domcontentloaded' });
		await waitFor('!!document.querySelector("[data-sidebar=rail]")');
		await app.waitForAnimations(
			'[data-sidebar="panel"], [data-sidebar="header"], [data-sidebar-search]'
		);
		await layerSession.send('Page.enable');
		await layerSession.send('DOM.enable');
		await layerSession.send('LayerTree.enable');

		const measureBounds = async () =>
			evaluate<{
				panel: { left: number; right: number; width: number };
				rail: { left: number; right: number; width: number };
			}>(`(() => {
				const p = document.querySelector('[data-sidebar="panel"]').getBoundingClientRect();
				const r = document.querySelector('[data-sidebar="rail"]').getBoundingClientRect();
				return {
					panel: { left: p.left, right: p.right, width: p.width },
					rail: { left: r.left, right: r.right, width: r.width }
				};
			})()`);

		const panelLayerWidth = async () => {
			await evaluate(`(() => {
				const panel = document.querySelector('[data-sidebar="panel"]');
				panel.style.willChange = 'transform';
			})()`);
			await evaluate('new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))');
			const doc = await layerSession.send('DOM.getDocument', { depth: -1 });
			const { nodeId } = await layerSession.send('DOM.querySelector', {
				nodeId: doc.root.nodeId,
				selector: '[data-sidebar="panel"]'
			});
			const { node } = await layerSession.send('DOM.describeNode', { nodeId });
			const panelLayer = latestLayers.find(
				(layer) => layer.backendNodeId === node.backendNodeId && layer.drawsContent
			);
			await evaluate(`(() => {
				const panel = document.querySelector('[data-sidebar="panel"]');
				panel.style.willChange = '';
			})()`);
			return panelLayer?.width ?? null;
		};

		const collapsed = await measureBounds();
		assert.equal(collapsed.panel.width, 48, 'collapsed panel width');
		assert(collapsed.rail.width > 0, 'collapsed rail is interactive');
		assert(
			collapsed.rail.left >= collapsed.panel.left && collapsed.rail.right <= collapsed.panel.right,
			`collapsed rail (${collapsed.rail.left}..${collapsed.rail.right}) stays within panel (${collapsed.panel.left}..${collapsed.panel.right})`
		);
		assert.equal(
			await panelLayerWidth(),
			collapsed.panel.width,
			'collapsed panel compositor layer does not overhang main'
		);

		// Hover and click the rail to expand, then verify expanded bounds and layer width.
		await page.mouse.move(collapsed.rail.left + collapsed.rail.width / 2, 200);
		await evaluate('new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))');
		assert.equal(
			await panelLayerWidth(),
			collapsed.panel.width,
			'hovered collapsed panel compositor layer does not overhang main'
		);

		await page.locator('[data-sidebar="rail"]').click();
		await waitFor(
			'document.querySelector("[data-collapsible]")?.getAttribute("data-state") === "expanded"'
		);
		await app.waitForAnimations(
			'[data-sidebar="panel"], [data-sidebar="header"], [data-sidebar-search], [data-sidebar="rail"]'
		);

		const expanded = await measureBounds();
		assert.equal(expanded.panel.width, 256, 'expanded panel width');
		assert(
			expanded.rail.left >= expanded.panel.left && expanded.rail.right <= expanded.panel.right,
			`expanded rail (${expanded.rail.left}..${expanded.rail.right}) stays within panel (${expanded.panel.left}..${expanded.panel.right})`
		);
		assert.equal(
			await panelLayerWidth(),
			expanded.panel.width,
			'expanded panel compositor layer does not overhang main'
		);
	} finally {
		await layerSession.detach().catch(() => {});
	}
});
