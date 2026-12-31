import assert from 'node:assert/strict';
import { setTimeout as delay } from 'node:timers/promises';
import { test } from '../support/browser/fixtures';

const cases = [
	{ name: 'expanded-dark', width: 1200, open: true, theme: 'dark' },
	{ name: 'collapsed-dark', width: 1200, open: false, theme: 'dark' },
	{ name: 'expanded-light', width: 1200, open: true, theme: 'light' },
	{ name: 'collapsed-light', width: 1200, open: false, theme: 'light' },
	{ name: 'narrow-expanded', width: 820, open: true, theme: 'dark' },
	{ name: 'mobile-dark', width: 375, open: true, theme: 'dark' },
	{ name: 'mobile-light', width: 320, open: false, theme: 'light' }
] as const;

for (const scenario of cases) {
	test(`settings page, navigation, translation models, and sidebar state (${scenario.name})`, async ({
		app
	}) => {
		const { cdp, evaluate, waitFor } = app;
		const send = cdp as (method: string, params?: Record<string, unknown>) => Promise<unknown>;

		const click = async (selector: string) => {
			await evaluate(`document.querySelector(${JSON.stringify(selector)}).click()`);
			await evaluate('new Promise(requestAnimationFrame)');
		};
		const pressKey = async (key: string, code = key) => {
			const virtualKeyCode = { Enter: 13, Escape: 27, Space: 32, Tab: 9 }[code];
			for (const type of ['keyDown', 'keyUp']) {
				await send('Input.dispatchKeyEvent', {
					type,
					key,
					code,
					text: type === 'keyDown' ? { Enter: '\r', Space: ' ' }[code] : undefined,
					windowsVirtualKeyCode: virtualKeyCode,
					nativeVirtualKeyCode: virtualKeyCode
				});
			}
		};
		const openSettings = async (options?: { checkMenuClearance?: boolean }) => {
			if (scenario.width < 768) {
				await evaluate(`document.querySelector('[data-sidebar="trigger"]').click()`);
				await waitFor(
					`!!document.querySelector('[data-sidebar="footer"] [data-sidebar="menu-button"]')`
				);
			}
			await evaluate(
				`document.querySelector('[data-sidebar="footer"] [data-sidebar="menu-button"]').focus()`
			);
			await pressKey('Enter');
			await waitFor(
				`Array.from(document.querySelectorAll('[role="menuitem"]')).some(item => item.textContent.trim() === 'Settings')`
			);
			if (options?.checkMenuClearance && scenario.width >= 768) {
				await app.waitForAnimations('[role="menu"]');
				const clearance = await evaluate<{
					menuLeft: number;
					menuHeight: number;
					sidebarRight: number;
					originX: number;
					originY: number;
					animationName: string;
				}>(`(() => {
					const menu = document.querySelector('[data-account-menu-content]');
					const menuRect = menu.getBoundingClientRect();
					const sidebar = document.querySelector('[data-sidebar="panel"]').getBoundingClientRect();
					const style = getComputedStyle(menu);
					const [originX, originY] = style.transformOrigin.split(' ').map((v) => parseFloat(v));
					return {
						menuLeft: menuRect.left,
						menuHeight: menuRect.height,
						sidebarRight: sidebar.right,
						originX,
						originY,
						animationName: style.animationName
					};
				})()`);
				assert.equal(
					clearance.menuLeft >= clearance.sidebarRight + 4,
					true,
					`${scenario.name} account popover clears sidebar (menuLeft=${clearance.menuLeft}, sidebarRight=${clearance.sidebarRight})`
				);
				assert.equal(
					clearance.originX === 0 && Math.abs(clearance.originY - clearance.menuHeight) <= 1.5,
					true,
					`${scenario.name} account popover anchors to bottom-left corner (origin=${clearance.originX}px ${clearance.originY}px, height=${clearance.menuHeight})`
				);
				assert.equal(
					clearance.animationName,
					'morph-popover-enter',
					`${scenario.name} account popover uses mini-morph enter animation`
				);
			}
			await evaluate(
				`Array.from(document.querySelectorAll('[role="menuitem"]')).find(item => item.textContent.trim() === 'Settings').focus()`
			);
			await pressKey('Enter');
			await waitFor(
				`!!document.querySelector('[data-content-overlay][data-overlay-panel="settings"][data-overlay-state="open"]') && !!document.querySelector('[data-settings-page]')`
			);
			if (scenario.width < 768) {
				await waitFor(`!document.querySelector('[data-sidebar="sidebar"][data-mobile="true"]')`);
			}
			await waitFor(`getComputedStyle(document.body).pointerEvents !== 'none'`);
		};
		const search = async (value: string) => {
			await evaluate(
				`(() => { const input = document.querySelector('[aria-label="Search settings"]'); input.value = ${JSON.stringify(value)}; input.dispatchEvent(new Event('input', { bubbles: true })); })()`
			);
			await evaluate('new Promise(requestAnimationFrame)');
		};

		await app.viewport(scenario.width, 800);
		const params = new URLSearchParams({
			harness: 'settings',
			open: String(scenario.open),
			theme: scenario.theme
		});
		await app.page.goto(`/app?${params}`, { waitUntil: 'domcontentloaded' });
		await waitFor(`!!document.querySelector('img[alt="The project logo"]')`);
		await app.waitForAnimations(
			'[data-sidebar="panel"], [data-sidebar="header"], [data-sidebar-search]'
		);
		await openSettings({ checkMenuClearance: true });
		await waitFor(`document.querySelector('#setting-chat-show_badges')?.disabled === false`);

		const layout = await evaluate<{
			overflow: boolean;
			shellWidth: number;
			direction: string;
			dark: boolean;
			sidebar: number | undefined;
			rows: number;
			inset: boolean;
			fullMainTop: boolean;
			hasShadow: boolean;
			staysOnHome: boolean;
		}>(`(() => {
			const shell = document.querySelector('[data-settings-page]'), nav = document.querySelector('[aria-label="Settings categories"]');
			const mainRect = document.querySelector('main').getBoundingClientRect();
			const backdropRect = document.querySelector('[data-content-overlay-backdrop]').getBoundingClientRect();
			const card = document.querySelector('[data-content-overlay]');
			const cardRect = card.getBoundingClientRect();
			return {
				overflow: document.documentElement.scrollWidth > innerWidth,
				shellWidth: shell.clientWidth,
				direction: getComputedStyle(nav).flexDirection,
				dark: document.documentElement.classList.contains('dark'),
				sidebar: document.querySelector('[data-sidebar="panel"]')?.getBoundingClientRect().width,
				rows: document.querySelectorAll('[data-setting-row]').length,
				inset:
					cardRect.top > mainRect.top &&
					cardRect.left > mainRect.left &&
					cardRect.right < mainRect.right &&
					cardRect.bottom < mainRect.bottom,
				fullMainTop:
					!document.querySelector('[data-channel-header]') &&
					Math.abs(backdropRect.top - mainRect.top) < 1 &&
					cardRect.top - mainRect.top <= 16,
				hasShadow: getComputedStyle(card).boxShadow !== 'none',
				staysOnHome:
					location.pathname === '/app' && !!document.querySelector('img[alt="The project logo"]')
			};
		})()`);
		assert.equal(layout.overflow, false, scenario.name + ' page overflow');
		assert.equal(layout.rows, 11, scenario.name + ' Chat essentials');
		assert.equal(
			layout.direction,
			layout.shellWidth < 640 ? 'row' : 'column',
			scenario.name + ' content-width navigation'
		);
		assert.equal(layout.dark, scenario.theme === 'dark', scenario.name + ' theme');
		assert.equal(layout.inset, true, scenario.name + ' floating card inset inside main');
		assert.equal(layout.fullMainTop, true, scenario.name + ' Home overlay uses full main area');
		assert.equal(layout.hasShadow, true, scenario.name + ' floating card elevation');
		assert.equal(layout.staysOnHome, true, scenario.name + ' underlying home view stays mounted');
		if (scenario.width >= 768) {
			assert.equal(
				layout.sidebar,
				scenario.open ? 256 : 48,
				scenario.name + ' retained sidebar width'
			);
		}

		assert.deepEqual(
			await evaluate(`(() => {
				const header = document.querySelector('[data-content-overlay] header');
				const title = header.querySelector('h1');
				const button = header.querySelector('[data-overlay-close]');
				const icon = button.querySelector('svg');
				const titleRect = title.getBoundingClientRect();
				const buttonRect = button.getBoundingClientRect();
				return {
					headerHeight: header.clientHeight,
					title: title.textContent?.trim(),
					saveStatus: !!header.querySelector('[data-settings-status]'),
					buttonWidth: buttonRect.width,
					iconWidth: icon.getBoundingClientRect().width,
					label: button.ariaLabel,
					closeOnRight: buttonRect.left > titleRect.right
				};
			})()`),
			{
				headerHeight: 47,
				title: 'Settings',
				saveStatus: true,
				buttonWidth: 32,
				iconWidth: 20,
				label: 'Close settings',
				closeOnRight: true
			},
			scenario.name + ' overlay header layout'
		);

		const closeCenter = await evaluate<{ x: number; y: number }>(`(() => {
			const r = document.querySelector('[data-overlay-close]').getBoundingClientRect();
			return { x: r.x + r.width / 2, y: r.y + r.height / 2 };
		})()`);
		await send('Input.dispatchMouseEvent', { type: 'mouseMoved', ...closeCenter });
		await waitFor(`!!document.querySelector('[data-overlay-close-tooltip][data-state$="open"]')`);
		assert.equal(
			await evaluate(`document.querySelector('[data-overlay-close-tooltip]').textContent`),
			'Close',
			scenario.name + ' close hover tooltip'
		);
		await send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: 0, y: 100 });
		await waitFor(`!document.querySelector('[data-overlay-close-tooltip][data-state$="open"]')`);
		await pressKey('Tab');
		await evaluate(`document.querySelector('[data-overlay-close]').focus()`);
		await waitFor(`!!document.querySelector('[data-overlay-close-tooltip][data-state$="open"]')`);
		await pressKey('Enter');
		await waitFor(`!document.querySelector('[data-content-overlay]')`);
		assert.equal(await evaluate(`location.pathname`), '/app', scenario.name + ' stays on Home');
		if (scenario.width >= 768) {
			assert.equal(
				await evaluate(`document.activeElement?.matches('main[data-app-main]')`),
				true,
				scenario.name + ' close focuses main landmark on Home'
			);
			assert.equal(
				await evaluate(`document.activeElement?.hasAttribute('data-account-menu-trigger')`),
				false,
				scenario.name + ' close does not refocus account trigger'
			);
		}

		await openSettings();
		await waitFor(`document.querySelector('#setting-chat-show_badges')?.disabled === false`);

		await search('connector');
		assert.equal(await evaluate(`!!document.querySelector('#setting-translation-layout')`), true);
		await search('');
		assert.equal(
			await evaluate(`window.translationNative.calls.includes('status')`),
			false,
			'disabled startup does not connect model management'
		);
		await click('[data-settings-category="notifications"]');
		assert.equal(
			await evaluate(`document.querySelectorAll('[data-setting-row]').length`),
			5,
			scenario.name + ' Notifications essentials'
		);
		assert.equal(
			await evaluate(`document.documentElement.scrollWidth > innerWidth`),
			false,
			scenario.name + ' Notifications overflow'
		);
		await click('[data-settings-category="translation"]');
		assert.deepEqual(
			await evaluate(
				`Array.from(document.querySelectorAll('[data-setting-row]'), row => row.dataset.settingRow)`
			),
			['translation.enabled', 'translation.target_language', 'translation.layout']
		);
		assert.equal(await evaluate(`!!document.querySelector('[data-model-manager]')`), false);
		assert.equal(await evaluate(`window.translationNative.calls.includes('status')`), false);
		assert.equal(await evaluate(`document.documentElement.scrollWidth > innerWidth`), false);

		if (scenario.name === 'expanded-dark') {
			await evaluate(`window.translationNative.emit({ phase: 'unavailable' })`);
			await click('#setting-translation-enabled');
			await waitFor(`!!document.querySelector('[data-translation-setup-error]')`);
			assert.equal(
				await evaluate(
					`document.querySelector('#setting-translation-enabled').getAttribute('aria-checked')`
				),
				'false'
			);
			await evaluate(`window.translationNative.emit({ phase: 'ready' })`);
		}

		await click('#setting-translation-enabled');
		await waitFor(`!!document.querySelector('[data-reviewed-model]')`);
		assert.equal(
			await evaluate(
				`document.getElementById(document.querySelector('[role="alertdialog"]').getAttribute('aria-describedby')).textContent.replace(/\\s+/g, ' ').trim()`
			),
			'Pepo needs a small language model to translate messages into English.'
		);
		assert.equal(await evaluate(`window.translationNative.calls.includes('start_install')`), false);
		assert.equal(
			await evaluate(
				`document.querySelector('#setting-translation-enabled').getAttribute('aria-checked')`
			),
			'false'
		);
		assert.equal(
			await evaluate(
				`document.querySelector('[role="alertdialog"]').contains(document.activeElement)`
			),
			true
		);
		await evaluate(
			`Array.from(document.querySelectorAll('[role="alertdialog"] button')).find(button => button.textContent.trim() === 'Cancel').click()`
		);
		await waitFor(`!document.querySelector('[role="alertdialog"]')`);
		assert.equal(await evaluate(`window.translationNative.calls.includes('start_install')`), false);

		await click('#setting-translation-enabled');
		await waitFor(`!!document.querySelector('[data-reviewed-model]')`);
		await evaluate(
			`Array.from(document.querySelectorAll('[role="alertdialog"] button')).find(button => button.textContent.trim() === 'Download & enable').click()`
		);
		await waitFor(`!!document.querySelector('[data-translation-setup]')`);
		assert.equal(
			await evaluate(
				`document.querySelector('#setting-translation-enabled').getAttribute('aria-checked')`
			),
			'false'
		);

		if (scenario.name === 'expanded-dark') {
			await click('[data-translation-cancel]');
			await waitFor(`!document.querySelector('[data-translation-setup]')`);
			assert.equal(
				await evaluate(
					`document.querySelector('#setting-translation-enabled').getAttribute('aria-checked')`
				),
				'false'
			);
			await click('#setting-translation-enabled');
			await waitFor(`!!document.querySelector('[data-reviewed-model]')`);
			await evaluate(
				`Array.from(document.querySelectorAll('[role="alertdialog"] button')).find(button => button.textContent.trim() === 'Download & enable').click()`
			);
			await waitFor(`!!document.querySelector('[data-translation-setup]')`);
		}

		await evaluate(`window.translationNative.finish()`);
		await waitFor(
			`document.querySelector('#setting-translation-enabled').getAttribute('aria-checked') === 'true'`
		);

		if (scenario.name === 'expanded-dark') {
			await evaluate(
				`(() => { const select = document.querySelector('#setting-translation-target_language'); select.value = 'rus'; select.dispatchEvent(new Event('change', { bubbles: true })); })()`
			);
			await waitFor(`!!document.querySelector('[data-reviewed-model]')`);
			assert.equal(
				await evaluate(
					`document.getElementById(document.querySelector('[role="alertdialog"]').getAttribute('aria-describedby')).textContent.replace(/\\s+/g, ' ').trim()`
				),
				'Pepo needs a small language model to translate messages into Russian.'
			);
			await evaluate(
				`Array.from(document.querySelectorAll('[role="alertdialog"] button')).find(button => button.textContent.trim() === 'Cancel').click()`
			);
			await waitFor(`!document.querySelector('[role="alertdialog"]')`);
			assert.equal(
				await evaluate(`document.querySelector('#setting-translation-target_language').value`),
				'eng'
			);
		}

		await click('#setting-translation-enabled');
		await waitFor(`window.settingsNative.writes.at(-1)?.translation.enabled === false`);
		await evaluate(`
			window.preparationFlashes = [];
			window.preparationObserver = new MutationObserver(records => {
				for (const record of records) {
					for (const node of record.addedNodes) {
						if (node.textContent?.includes('Preparing translation…')) window.preparationFlashes.push(node.textContent);
					}
				}
			});
			window.preparationObserver.observe(document.body, { childList: true, subtree: true });
		`);
		for (let attempt = 0; attempt < 3; attempt++) {
			if (attempt === 1) {
				await click('[data-settings-category="chat"]');
				await click('[data-settings-category="translation"]');
			}
			await click('#setting-translation-enabled');
			await waitFor(
				`document.querySelector('#setting-translation-enabled').getAttribute('aria-checked') === 'true'`
			);
			await click('#setting-translation-enabled');
			await waitFor(
				`document.querySelector('#setting-translation-enabled').getAttribute('aria-checked') === 'false'`
			);
		}
		await delay(350);
		assert.deepEqual(
			await evaluate(`window.preparationFlashes`),
			[],
			scenario.name + ' preparation flash'
		);
		await evaluate(`window.preparationObserver.disconnect()`);

		for (const activation of ['pointer', 'keyboard'] as const) {
			if (activation === 'pointer') {
				const point = await evaluate<{ x: number; y: number }>(`(() => {
					const button = document.querySelector('[data-open-translation-models]');
					button.scrollIntoView({ block: 'nearest' });
					const rect = button.getBoundingClientRect();
					return { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 };
				})()`);
				for (const type of ['mousePressed', 'mouseReleased']) {
					await send('Input.dispatchMouseEvent', { type, ...point, button: 'left', clickCount: 1 });
				}
			} else {
				await evaluate(`document.querySelector('[data-open-translation-models]').focus()`);
				await pressKey('Enter');
			}
			await waitFor(`document.querySelectorAll('[data-model-row]').length === 2`);
			const position = await evaluate(`(() => {
				const content = document.querySelector('[data-settings-content]');
				const bounds = content.getBoundingClientRect();
				const visible = selector => {
					const rect = document.querySelector(selector).getBoundingClientRect();
					return rect.top >= bounds.top && rect.bottom <= bounds.bottom;
				};
				return {
					scrollTop: content.scrollTop,
					overflows: content.scrollHeight > content.clientHeight,
					focus: document.activeElement.id,
					headingVisible: visible('#settings-category-title'),
					firstSettingVisible: visible('[data-setting-row="translation.translate_history"]')
				};
			})()`);
			assert.deepEqual(
				position,
				{
					scrollTop: 0,
					overflows: true,
					focus: 'settings-category-title',
					headingVisible: true,
					firstSettingVisible: true
				},
				`${scenario.name} Advanced opens at the top via ${activation}`
			);
			await evaluate(`document.querySelector('[data-settings-content]').scrollTop = 200`);
			assert.equal(
				await evaluate(`document.querySelector('[data-overlay-back]')?.getAttribute('aria-label')`),
				'Back to Translation'
			);
			await click('[data-overlay-back]');
			assert.equal(
				await evaluate(`document.activeElement.hasAttribute('data-open-translation-models')`),
				true
			);
		}

		await search('models');
		await click('[data-open-translation-models]');
		await waitFor(`document.querySelectorAll('[data-model-row]').length === 2`);
		for (const field of [
			'translate_history',
			'translate_deleted_messages',
			'detection_policy',
			'queue_policy',
			'queue_capacity',
			'max_in_flight'
		]) {
			assert.equal(
				await evaluate(`!!document.querySelector('#setting-translation-${field}')`),
				true
			);
		}
		await evaluate(`(() => {
			const input = document.querySelector('#setting-translation-queue_capacity');
			input.value = '257'; input.dispatchEvent(new Event('input', { bubbles: true }));
			input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
		})()`);
		await waitFor(
			`document.querySelector('#setting-translation-queue_capacity').getAttribute('aria-invalid') === 'true'`
		);
		await evaluate(`(() => {
			const input = document.querySelector('#setting-translation-queue_capacity');
			input.value = '32'; input.dispatchEvent(new Event('input', { bubbles: true }));
			input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
			const select = document.querySelector('#setting-translation-detection_policy');
			select.value = 'reliable_only'; select.dispatchEvent(new Event('change', { bubbles: true }));
		})()`);
		await waitFor(
			`JSON.parse(localStorage.getItem('settings-check')).translation.queue_capacity === 32 && JSON.parse(localStorage.getItem('settings-check')).translation.detection_policy === 'reliable_only'`
		);
		assert.equal(await evaluate(`!!document.querySelector('#setting-translation-layout')`), false);
		assert.equal(
			await evaluate(`document.activeElement.id`),
			'translation-models',
			'model search focuses its heading'
		);
		assert.equal(
			await evaluate(`document.documentElement.scrollWidth > innerWidth`),
			false,
			scenario.name + ' model list overflow'
		);
		assert.equal(
			await evaluate(
				`Array.from(document.querySelectorAll('[aria-label="Settings categories"] button')).every(button => { const r = button.getBoundingClientRect(); return r.left >= 0 && r.right <= innerWidth; })`
			),
			true,
			scenario.name + ' every category remains visible'
		);
		assert.equal(await evaluate(`!!document.querySelector('#setting-translation-enabled')`), false);

		await evaluate(`document.querySelector('[data-settings-content]').scrollTop = 0`);
		await click('[data-model-row="eng:rus"] [data-model-action="install"]');
		await waitFor(`!!document.querySelector('[data-reviewed-model]')`);
		assert.equal(
			await evaluate(
				`document.querySelector('[data-model-installation]')?.textContent.includes('English → Russian') ?? false`
			),
			false,
			'download requires consent'
		);
		assert.equal(
			await evaluate(
				`document.querySelector('[role="alertdialog"]').contains(document.activeElement)`
			),
			true,
			'confirmation receives focus'
		);
		await evaluate(
			`Array.from(document.querySelectorAll('[role="alertdialog"] button')).find(button => button.textContent.trim() === 'Download').focus()`
		);
		await pressKey('Enter');
		await waitFor(`!!document.querySelector('[data-model-installation]')`);
		assert.equal(
			await evaluate(`document.querySelector('[data-model-progress-details]').open`),
			false
		);
		assert.equal(await evaluate(`document.querySelector('progress').value`), 25);
		await click('[data-settings-category="chat"]');
		assert.equal(
			await evaluate(`!!document.querySelector('[data-model-installation]')`),
			false,
			'progress stays in Translation settings'
		);
		await search('models');
		await click('[data-open-translation-models]');
		await waitFor(`!!document.querySelector('[data-model-installation]')`);
		await evaluate(`window.translationNative.finish()`);
		await waitFor(`document.querySelector('[data-model-notice="installed"]') !== null`);
		assert.equal(
			await evaluate(`window.translationNative.calls.includes('verify_model')`),
			false,
			'opening settings does not verify models'
		);

		await click('[data-settings-category="chat"]');
		await click('[data-setting-info-trigger="chat.message_limit"]');
		await waitFor(
			`!!document.querySelector('[data-setting-info-popover="chat.message_limit"][data-state="open"]')`
		);
		await pressKey('Escape');
		await waitFor(
			`!document.querySelector('[data-setting-info-popover="chat.message_limit"][data-state="open"]')`
		);
		assert.equal(
			await evaluate(`!!document.querySelector('[data-content-overlay]')`),
			true,
			scenario.name + ' Escape closes info popover without closing Settings'
		);

		await click('[data-settings-category="emotes"]');
		await click('[aria-controls="settings-more-emotes"]');
		await waitFor(
			`document.querySelectorAll('#settings-more-emotes [data-setting-input-box]').length === 6`
		);
		const emoteAlignment = await evaluate<{
			overflow: boolean;
			inputLeftSpread: number;
			inputRightSpread: number;
			selectWidthSpread: number;
		}>(`(() => {
			const boxes = [...document.querySelectorAll('#settings-more-emotes [data-setting-input-box]')].map((el) => el.getBoundingClientRect());
			const selects = [...document.querySelectorAll('#settings-more-emotes select')].map((el) => el.getBoundingClientRect());
			const spread = (values) => Math.max(...values) - Math.min(...values);
			return {
				overflow: document.documentElement.scrollWidth > innerWidth,
				inputLeftSpread: spread(boxes.map((rect) => rect.left)),
				inputRightSpread: spread(boxes.map((rect) => rect.right)),
				selectWidthSpread: spread(selects.map((rect) => rect.width))
			};
		})()`);
		assert.equal(emoteAlignment.overflow, false, scenario.name + ' Emotes more options overflow');
		assert.equal(
			emoteAlignment.inputLeftSpread <= 1 && emoteAlignment.inputRightSpread <= 1,
			true,
			`${scenario.name} Emotes numeric inputs align vertically (leftSpread=${emoteAlignment.inputLeftSpread}, rightSpread=${emoteAlignment.inputRightSpread})`
		);
		assert.equal(
			emoteAlignment.selectWidthSpread <= 1,
			true,
			`${scenario.name} Emotes selects share identical width (spread=${emoteAlignment.selectWidthSpread})`
		);
		assert.equal(
			await evaluate(
				`Boolean(document.querySelector('#settings-more-emotes #setting-emotes-track_usage')) && Boolean(document.querySelector('#settings-more-emotes [data-reset-emote-usage]'))`
			),
			true,
			`${scenario.name} Emotes more options includes Track emote usage toggle and Reset usage history action`
		);
		await click('[aria-controls="settings-more-emotes"]');

		await click('[data-settings-category="chat"]');
		await click('[aria-controls="settings-more-chat"]');
		assert.equal(
			await evaluate(
				`document.querySelector('#setting-chat-moderation_notices_enabled').getAttribute('aria-checked')`
			),
			'true'
		);
		assert.equal(
			await evaluate(
				`document.querySelector('[data-background-collection-summary]')?.textContent?.trim()`
			),
			'All'
		);
		await click('#setting-chat-background_collection');
		await waitFor(`!!document.querySelector('[data-background-collection-menu]')`);
		assert.deepEqual(
			await evaluate(
				`Array.from(document.querySelectorAll('[data-background-collection-option]'), el => ({
					option: el.getAttribute('data-background-collection-option'),
					checked: el.getAttribute('aria-checked'),
					disabled: el.getAttribute('aria-disabled')
				}))`
			),
			[
				{ option: 'all', checked: 'true', disabled: 'false' },
				{ option: 'open', checked: 'true', disabled: 'true' },
				{ option: 'recent', checked: 'true', disabled: 'false' },
				{ option: 'live', checked: 'true', disabled: 'false' },
				{ option: 'offline', checked: 'true', disabled: 'false' }
			]
		);
		await click('[data-background-collection-option="all"]');
		await waitFor(
			`JSON.stringify(window.settingsNative.writes.at(-1)?.chat.background_collection) === '[]'`
		);
		assert.equal(
			await evaluate(
				`document.querySelector('[data-background-collection-summary]')?.textContent?.trim()`
			),
			'Open only'
		);
		await click('[data-background-collection-option="recent"]');
		await waitFor(
			`JSON.stringify(window.settingsNative.writes.at(-1)?.chat.background_collection) === '["recent"]'`
		);
		assert.equal(
			await evaluate(
				`document.querySelector('[data-background-collection-option="all"]')?.getAttribute('aria-checked')`
			),
			'mixed'
		);
		await click('[data-background-collection-option="all"]');
		await waitFor(
			`JSON.stringify(window.settingsNative.writes.at(-1)?.chat.background_collection) === '["recent","live","offline"]'`
		);
		await app.page.keyboard.press('Escape');
		await waitFor(`!document.querySelector('[data-background-collection-menu]')`);
		await evaluate(
			`document.querySelector('#settings-more-chat').scrollIntoView({ block: 'start' })`
		);
		await evaluate('new Promise(requestAnimationFrame)');
		assert.equal(
			await evaluate(`document.documentElement.scrollWidth > innerWidth`),
			false,
			scenario.name + ' moderation settings overflow'
		);
		await click('#setting-chat-moderation_notices_enabled');
		await waitFor(`window.settingsNative.writes.at(-1)?.chat.moderation_notices_enabled === false`);
		await click('#setting-chat-moderation_notices_enabled');
		await waitFor(`window.settingsNative.writes.at(-1)?.chat.moderation_notices_enabled === true`);
		await click('[aria-controls="settings-more-chat"]');

		if (scenario.name === 'collapsed-dark' || scenario.name === 'expanded-light') {
			await app.page.goto(`/app/chat/twitch/maya?${params}`, { waitUntil: 'domcontentloaded' });
			await waitFor(`!!document.querySelector('[data-chat-fixture]')`);
			await waitFor(
				`document.querySelector('[data-sidebar="panel"]').getBoundingClientRect().width === ${scenario.open ? 256 : 48}`
			);
			const chatUrl = await evaluate<string>('location.href');
			for (const action of ['click', 'Enter', 'Space', 'Escape', 'scrim'] as const) {
				await openSettings();
				assert.equal(await evaluate('location.href'), chatUrl, 'overlay keeps chat URL');
				assert.equal(
					await evaluate(`!!document.querySelector('[data-chat-fixture]')`),
					true,
					'chat stays mounted behind Settings overlay'
				);
				if (action === 'click') {
					const chatBounds = await evaluate<{
						belowHeader: boolean;
						floatingGap: boolean;
						headerUnobstructed: boolean;
					}>(`(() => {
						const header = document.querySelector('main > header');
						const headerRect = header.getBoundingClientRect();
						const backdropRect = document.querySelector('[data-content-overlay-backdrop]').getBoundingClientRect();
						const cardRect = document.querySelector('[data-content-overlay]').getBoundingClientRect();
						const hit = document.elementFromPoint(
							headerRect.left + headerRect.width / 2,
							headerRect.top + headerRect.height / 2
						);
						return {
							belowHeader: backdropRect.top >= headerRect.bottom - 1,
							floatingGap: cardRect.top - headerRect.bottom >= 8,
							headerUnobstructed: !!hit && header.contains(hit)
						};
					})()`);
					assert.deepEqual(
						chatBounds,
						{ belowHeader: true, floatingGap: true, headerUnobstructed: true },
						scenario.name + ' chat overlay stays below visible channel header'
					);
				}
				await click('[data-settings-category="notifications"]');
				await search('emote');
				if (action === 'Escape') {
					// Nested AlertDialog consumes the first Escape; Settings stays open until the second Escape.
					await click('[aria-label="Reset settings"] > button');
					await waitFor(`!!document.querySelector('[role="alertdialog"][data-state="open"]')`);
					await pressKey('Escape');
					await waitFor(`!document.querySelector('[role="alertdialog"]')`);
					assert.equal(
						await evaluate(`!!document.querySelector('[data-content-overlay]')`),
						true,
						'Escape closes nested dialog without closing Settings'
					);
					await pressKey('Escape');
				} else if (action === 'scrim') {
					await evaluate(`document.querySelector('[data-content-overlay-scrim]').click()`);
				} else if (action === 'click') {
					await evaluate(`(() => {
						const card = document.querySelector('[data-content-overlay]');
						const origAnimate = card.animate.bind(card);
						window.__lastCollapseFinalFrame = null;
						card.animate = function (keyframes, options) {
							if (Array.isArray(keyframes) && keyframes.length >= 2) {
								window.__lastCollapseFinalFrame = keyframes[keyframes.length - 1];
							}
							return origAnimate(keyframes, options);
						};
					})()`);
					const point = await evaluate<{ x: number; y: number }>(`(() => {
						const r = document.querySelector('[data-overlay-close]').getBoundingClientRect();
						return { x: r.x + r.width / 2, y: r.y + r.height / 2 };
					})()`);
					await send('Input.dispatchMouseEvent', { type: 'mouseMoved', ...point });
					for (const type of ['mousePressed', 'mouseReleased']) {
						await send('Input.dispatchMouseEvent', {
							type,
							...point,
							button: 'left',
							clickCount: 1
						});
					}
				} else {
					await evaluate(`document.querySelector('[data-overlay-close]').focus()`);
					await pressKey(action === 'Space' ? ' ' : action, action);
				}
				await waitFor(`!document.querySelector('[data-content-overlay]')`);
				if (action === 'click') {
					const collapseTarget = await evaluate<{
						left: number;
						width: string;
						height: string;
						sidebarRight: number;
					}>(`(() => {
						const frame = window.__lastCollapseFinalFrame;
						const sidebarRight = document.querySelector('[data-sidebar="panel"]').getBoundingClientRect().right;
						return {
							left: parseFloat(frame?.left ?? 'NaN'),
							width: frame?.width ?? '',
							height: frame?.height ?? '',
							sidebarRight
						};
					})()`);
					assert.equal(
						collapseTarget.left >= collapseTarget.sidebarRight + 4,
						true,
						`${scenario.name} overlay collapses to corner outside sidebar (left=${collapseTarget.left}, sidebarRight=${collapseTarget.sidebarRight})`
					);
					assert.equal(
						collapseTarget.width,
						'36px',
						scenario.name + ' overlay collapses to 36px anchor width'
					);
					assert.equal(
						collapseTarget.height,
						'36px',
						scenario.name + ' overlay collapses to 36px anchor height'
					);
				}
				assert.equal(
					await evaluate(
						`location.href === ${JSON.stringify(chatUrl)} && !!document.querySelector('[data-chat-fixture]')`
					),
					true,
					action + ' returns to live chat underneath'
				);
				assert.equal(
					await evaluate(`document.activeElement?.matches('[data-chat-input]')`),
					true,
					action + ' focuses chat input'
				);
				assert.equal(
					await evaluate(`document.activeElement?.hasAttribute('data-account-menu-trigger')`),
					false,
					action + ' does not refocus account trigger'
				);
			}

			// Reopening resets category to Chat and clears search.
			await openSettings();
			assert.equal(
				await evaluate(`document.querySelector('#settings-category-title').textContent.trim()`),
				'Chat',
				scenario.name + ' reopen resets category to Chat'
			);
			assert.equal(
				await evaluate(`document.querySelector('[aria-label="Search settings"]').value`),
				'',
				scenario.name + ' reopen clears search'
			);
		}

		if (scenario.width >= 768) {
			await app.page.goto(`/app/chat/twitch/maya?${params}`, { waitUntil: 'domcontentloaded' });
			await waitFor(`!!document.querySelector('[data-chat-fixture]')`);
			await app.waitForAnimations(
				'[data-sidebar="panel"], [data-sidebar="header"], [data-sidebar-search]'
			);
			const inputWidth = await evaluate<number>(
				`document.querySelector('[data-sidebar-search] input')?.getBoundingClientRect().width`
			);
			for (const source of ['settings', 'chat'] as const) {
				if (source === 'settings') {
					await openSettings();
				} else {
					await click('[data-sidebar="content"] a[href="/app/chat/twitch/maya"]');
					await waitFor(`!!document.querySelector('[data-chat-fixture]')`);
				}
				await waitFor(`!!document.querySelector('[data-sidebar-home]')`);
				await evaluate(
					`document.querySelector('[data-sidebar-search] [data-popover-trigger]')?.click()`
				);
				await waitFor(`!!document.querySelector('[data-sidebar-search] input, #search-floating')`);
				await evaluate(`(() => {
					window.homeSidebar = document.querySelector('[data-sidebar="sidebar"]');
					const input = document.querySelector('[data-sidebar-search] input, #search-floating');
					input.value = 'maya'; input.dispatchEvent(new Event('input', { bubbles: true })); input.focus();
				})()`);
				if (scenario.open) {
					await waitFor(`!document.querySelector('[data-sidebar-home]')`);
					await evaluate(
						`document.querySelector('[data-sidebar="header"] [data-sidebar="trigger"]').focus()`
					);
				}
				await waitFor(`!!document.querySelector('[data-sidebar-home]')`);
				await app.waitForAnimations(
					'[data-sidebar="panel"], [data-sidebar="header"], [data-sidebar-search]'
				);
				const keyboard = source === 'chat' ? scenario.open : !scenario.open;
				if (keyboard) {
					if (!scenario.open) {
						for (const type of ['keyDown', 'keyUp']) {
							await send('Input.dispatchKeyEvent', { type, key: 'Escape', code: 'Escape' });
						}
						await waitFor(`!document.querySelector('#search-floating')`);
					}
					await evaluate(`document.querySelector('[data-sidebar-home]').focus()`);
					await waitFor(`document.activeElement === document.querySelector('[data-sidebar-home]')`);
					await pressKey('Enter');
				} else {
					const center = await evaluate<{ x: number; y: number }>(`(() => {
						const r = document.querySelector('[data-sidebar-home]').getBoundingClientRect();
						return { x: r.x + r.width / 2, y: r.y + r.height / 2 };
					})()`);
					await send('Input.dispatchMouseEvent', { type: 'mouseMoved', ...center });
					await send('Input.dispatchMouseEvent', {
						type: 'mousePressed',
						...center,
						button: 'left',
						clickCount: 1
					});
					// Hold >10ms so bits-ui's DismissibleLayer debounce fires before click unmounts Home.
					await delay(30);
					await send('Input.dispatchMouseEvent', {
						type: 'mouseReleased',
						...center,
						button: 'left',
						clickCount: 1
					});
				}
				await waitFor(
					`location.pathname === '/app' && !!document.querySelector('img[alt="The project logo"]') && !document.querySelector('[data-content-overlay]')`
				);
				assert.equal(
					await evaluate(`!!document.querySelector('[data-sidebar-home]')`),
					false,
					scenario.name + ' Home hidden on home page'
				);
				assert.equal(
					await evaluate(
						`window.homeSidebar === document.querySelector('[data-sidebar="sidebar"]')`
					),
					true,
					scenario.name + ' navigation preserves sidebar instance'
				);
				await app.waitForAnimations(
					'[data-sidebar="panel"], [data-sidebar="header"], [data-sidebar-search]'
				);
				assert.equal(
					await evaluate(
						`document.querySelector('[data-sidebar="header"]').getBoundingClientRect().height`
					),
					scenario.open ? 48 : 96,
					scenario.name + ' no empty Home row'
				);
				if (scenario.open) {
					assert.equal(
						await evaluate(
							`document.querySelector('[data-sidebar-search] input').getBoundingClientRect().width`
						),
						inputWidth + 40,
						scenario.name + ' no empty Home column'
					);
				} else {
					await evaluate(
						`document.querySelector('[data-sidebar-search] [data-popover-trigger]').click()`
					);
					await waitFor(`!!document.querySelector('#search-floating')`);
				}
				assert.equal(
					await evaluate(
						`document.querySelector('[data-sidebar-search] input, #search-floating').value`
					),
					'',
					scenario.name + ' ' + source + ' to Home clears search'
				);
				if (!scenario.open) {
					for (const type of ['keyDown', 'keyUp']) {
						await send('Input.dispatchKeyEvent', { type, key: 'Escape', code: 'Escape' });
					}
					await waitFor(`!document.querySelector('#search-floating')`);
				}
				await waitFor(`document.querySelector('img[alt="The project logo"]').naturalWidth > 0`);
				await evaluate('history.back()');
				await waitFor(
					`location.pathname === '/app/chat/twitch/maya' && !!document.querySelector('[data-sidebar-home]')`
				);
			}
			// Clicking a channel in the sidebar while Settings is open over Home closes Settings and opens that channel.
			await app.page.goto(`/app?${params}`, { waitUntil: 'domcontentloaded' });
			await waitFor(
				`!!document.querySelector('img[alt="The project logo"]') && !!document.querySelector('[data-sidebar-search]')`
			);
			assert.equal(
				await evaluate(`!!document.querySelector('[data-sidebar-home]')`),
				false,
				scenario.name + ' Home hidden on direct entry'
			);
			await openSettings();
			await click('[data-sidebar="content"] a[href="/app/chat/twitch/maya"]');
			await waitFor(
				`location.pathname === '/app/chat/twitch/maya' && !document.querySelector('[data-content-overlay]') && !!document.querySelector('[data-chat-fixture]')`
			);
		}
	});
}

test('settings persistence, save status, provider order, and sidebar local state (expanded-dark)', async ({
	app
}) => {
	const { cdp, evaluate, waitFor } = app;
	const send = cdp as (method: string, params?: Record<string, unknown>) => Promise<unknown>;

	const click = async (selector: string) => {
		await evaluate(`document.querySelector(${JSON.stringify(selector)}).click()`);
		await evaluate('new Promise(requestAnimationFrame)');
	};
	const pressKey = async (key: string, code = key) => {
		const virtualKeyCode = { Enter: 13, Space: 32, Tab: 9 }[code];
		for (const type of ['keyDown', 'keyUp']) {
			await send('Input.dispatchKeyEvent', {
				type,
				key,
				code,
				text: type === 'keyDown' ? { Enter: '\r', Space: ' ' }[code] : undefined,
				windowsVirtualKeyCode: virtualKeyCode,
				nativeVirtualKeyCode: virtualKeyCode
			});
		}
	};
	const openSettings = async () => {
		await evaluate(
			`document.querySelector('[data-sidebar="footer"] [data-sidebar="menu-button"]').focus()`
		);
		await pressKey('Enter');
		await waitFor(
			`Array.from(document.querySelectorAll('[role="menuitem"]')).some(item => item.textContent.trim() === 'Settings')`
		);
		await evaluate(
			`Array.from(document.querySelectorAll('[role="menuitem"]')).find(item => item.textContent.trim() === 'Settings').focus()`
		);
		await pressKey('Enter');
		await waitFor(
			`!!document.querySelector('[data-content-overlay][data-overlay-panel="settings"][data-overlay-state="open"]') && !!document.querySelector('[data-settings-page]')`
		);
		await waitFor(`getComputedStyle(document.body).pointerEvents !== 'none'`);
	};
	const search = async (value: string) => {
		await evaluate(
			`(() => { const input = document.querySelector('[aria-label="Search settings"]'); input.value = ${JSON.stringify(value)}; input.dispatchEvent(new Event('input', { bubbles: true })); })()`
		);
		await evaluate('new Promise(requestAnimationFrame)');
	};

	await app.viewport(1200, 800);
	await app.page.goto('/app?harness=settings&open=true&theme=dark', {
		waitUntil: 'domcontentloaded'
	});
	await waitFor(`!!document.querySelector('[data-account-menu-trigger]')`);
	await openSettings();
	await waitFor(`document.querySelector('#setting-chat-show_badges')?.disabled === false`);

	await evaluate(`window.settingsNative.hold = true`);
	await click('#setting-chat-show_badges');
	await waitFor(`/Saving/.test(document.querySelector('[data-settings-status]').ariaLabel)`);
	await evaluate(`window.settingsNative.release()`);
	await waitFor(`document.querySelector('[data-settings-status]').ariaLabel === 'Settings saved'`);
	await evaluate(`window.settingsNative.fail = true`);
	await click('#setting-chat-show_badges');
	await waitFor(
		`document.querySelector('[data-settings-status]').ariaLabel.includes('Save failed')`
	);
	assert.equal(
		await evaluate(
			`document.querySelector('#setting-chat-show_badges').getAttribute('aria-checked')`
		),
		'false'
	);
	await evaluate(`document.querySelector('[data-settings-status]').focus()`);
	await waitFor(`!!document.querySelector('[data-settings-status-tooltip]')`);
	await evaluate(`window.settingsNative.fail = false; window.settingsNative.delay = 0`);
	await click('[aria-label="Reset settings"] > button');
	await waitFor(`!!document.querySelector('[role="alertdialog"]')`);
	await evaluate(
		`Array.from(document.querySelectorAll('[role="alertdialog"] button')).find(button => button.textContent.trim() === 'Cancel').click()`
	);
	await search('emote size');
	await evaluate(
		`(() => { const input = document.querySelector('#setting-emotes-inline_emote_px'); input.value = '36'; input.dispatchEvent(new Event('input', { bubbles: true })); input.focus(); })()`
	);
	await pressKey('Enter');
	await waitFor(`window.settingsNative.writes.at(-1)?.emotes.inline_emote_px === 36`);
	await waitFor(`document.querySelector('[data-settings-status]').ariaLabel === 'Settings saved'`);
	await app.page.reload({ waitUntil: 'domcontentloaded' });
	await waitFor(`!!document.querySelector('[data-account-menu-trigger]')`);
	await openSettings();
	await waitFor(`document.querySelector('#setting-chat-show_badges')?.disabled === false`);
	await search('emote size');
	assert.equal(
		await evaluate(`document.querySelector('#setting-emotes-inline_emote_px').value`),
		'36',
		'saved mock-native value survives reload'
	);
	await click('[data-settings-category="notifications"]');
	await click('#setting-notifications-desktop_enabled');
	await waitFor(`window.settingsNative.writes.at(-1)?.notifications.desktop_enabled === true`);
	await click('#setting-notifications-go_live_enabled');
	await waitFor(`window.settingsNative.writes.at(-1)?.notifications.go_live_enabled === false`);
	await click('#setting-notifications-go_live_enabled');
	await waitFor(`window.settingsNative.writes.at(-1)?.notifications.go_live_enabled === true`);
	await evaluate(`(() => {
		const input = document.querySelector('[data-go-live-input]');
		input.focus();
	})()`);
	await waitFor(`!!document.querySelector('[data-go-live-suggestion="maya"]')`);
	await click('[data-go-live-suggestion="maya"]');
	await waitFor(`!!document.querySelector('[data-go-live-channel="maya"]')`);
	await evaluate(`(() => {
		const input = document.querySelector('[data-go-live-input]');
		input.value = 'missing';
		input.dispatchEvent(new Event('input', { bubbles: true }));
	})()`);
	await click('[data-go-live-add]');
	await waitFor(
		`document.querySelector('[data-go-live-error]')?.textContent?.includes('not found')`
	);
	await evaluate(`(() => {
		const input = document.querySelector('[data-go-live-input]');
		input.value = 'watcher';
		input.dispatchEvent(new Event('input', { bubbles: true }));
	})()`);
	await click('[data-go-live-add]');
	await waitFor(`!!document.querySelector('[data-go-live-channel="watcher"]')`);
	assert.equal(
		await evaluate(`!!document.querySelector('[data-sidebar-following-list] a[href$="/watcher"]')`),
		false,
		'unfollowed watched channel stays out of sidebar Following'
	);
	await click('[data-go-live-remove="maya"]');
	await waitFor(`!document.querySelector('[data-go-live-channel="maya"]')`);
	await click('[data-settings-category="emotes"]');
	await click('[aria-controls="settings-more-emotes"]');
	await click('[aria-label="Move BTTV up"]');
	await waitFor(
		`document.querySelector('[data-provider-priority]')?.dataset.providerPriority === 'bttv'`
	);
	await search('');
	await click('[data-settings-category="chat"]');

	await evaluate(`(() => {
		const saved = JSON.parse(localStorage.getItem('settings-check'));
		saved.layout = { sidebar_open: false };
		localStorage.setItem('settings-check', JSON.stringify(saved));
		localStorage.removeItem('sidebar:state');
		document.cookie = 'sidebar:state=false; path=/';
	})()`);
	await app.page.goto('/app', { waitUntil: 'domcontentloaded' });
	await waitFor(`!!document.querySelector('[data-account-menu-trigger]')`);
	await openSettings();
	await waitFor(`document.querySelector('#setting-chat-show_badges')?.disabled === false`);
	await waitFor(`document.querySelector('[data-collapsible]')?.dataset.state === 'expanded'`);
	assert.equal(
		await evaluate(`localStorage.getItem('sidebar:state')`),
		null,
		'legacy settings and cookie do not seed local sidebar preference'
	);
	const snapshot = () =>
		evaluate(
			`({ writes: window.settingsNative.writes.length, status: document.querySelector('[data-settings-status]').ariaLabel })`
		);
	const before = await snapshot();
	await click('[data-sidebar="header"] [data-sidebar="trigger"]');
	await waitFor(`document.querySelector('[data-collapsible]')?.dataset.state === 'collapsed'`);
	assert.equal(await evaluate(`localStorage.getItem('sidebar:state')`), 'false');
	assert.deepEqual(
		await snapshot(),
		before,
		'collapse does not sync settings or change save status'
	);
	assert.equal(
		await evaluate(`document.cookie.includes('sidebar:state=false')`),
		true,
		'collapse does not replace the old cookie'
	);
	for (const route of ['/app', '/app/chat/twitch/maya', '/app']) {
		await app.page.goto(route, { waitUntil: 'domcontentloaded' });
		await waitFor(`document.querySelector('[data-collapsible]')?.dataset.state === 'collapsed'`);
	}
	await openSettings();
	await waitFor(`document.querySelector('#setting-chat-show_badges')?.disabled === false`);
	await click('[data-settings-category="app"]');
	assert.equal(await evaluate(`!!document.querySelector('#setting-layout-sidebar_open')`), false);
	await search('sidebar');
	assert.equal(await evaluate(`document.querySelectorAll('[data-setting-row]').length`), 0);
	await search('');
	for (const reset of ['app', 'all'] as const) {
		if (reset === 'app') await click('[aria-label="Reset settings"] > button');
		else {
			await click('[aria-label="More reset actions"]');
			await click('[role="menuitem"]');
		}
		await evaluate(
			`Array.from(document.querySelectorAll('[role="alertdialog"] button')).find(button => button.textContent === 'Reset to defaults').click()`
		);
		await waitFor(
			`document.querySelector('[data-settings-status]').ariaLabel === 'Defaults restored'`
		);
		await click('[data-alert-dialog-cancel]');
		assert.equal(
			await evaluate(`localStorage.getItem('sidebar:state')`),
			'false',
			reset + ' reset preserves sidebar preference'
		);
		assert.equal(
			await evaluate(`document.querySelector('[data-collapsible]').dataset.state`),
			'collapsed'
		);
	}
	await evaluate(`window.settingsNative.hold = true`);
	await evaluate(
		`Array.from(document.querySelectorAll('[data-setting-row="appearance.theme"] button')).find(button => button.textContent === 'Light').click()`
	);
	await waitFor(
		`document.querySelector('[data-settings-status]').ariaLabel === 'Saving settings…'`
	);
	const pending = await snapshot();
	await click('[data-sidebar="header"] [data-sidebar="trigger"]');
	assert.deepEqual(await snapshot(), pending, 'expand does not enqueue a settings save');
	assert.equal(await evaluate(`localStorage.getItem('sidebar:state')`), 'true');
	await evaluate(`window.settingsNative.release()`);
	await waitFor(`document.querySelector('[data-settings-status]').ariaLabel === 'Settings saved'`);
	await evaluate(`window.settingsNative.delay = 0; window.settingsNative.fail = true`);
	await evaluate(
		`Array.from(document.querySelectorAll('[data-setting-row="appearance.theme"] button')).find(button => button.textContent === 'Dark').click()`
	);
	await waitFor(
		`document.querySelector('[data-settings-status]').ariaLabel === 'Save failed. Previous value restored.'`
	);
	const failed = await snapshot();
	await click('[data-sidebar="header"] [data-sidebar="trigger"]');
	assert.deepEqual(await snapshot(), failed, 'collapse leaves an existing save failure alone');
	assert.equal(await evaluate(`localStorage.getItem('sidebar:state')`), 'false');
	assert.equal(
		await evaluate(`window.settingsNative.writes.every(value => !('layout' in value))`),
		true,
		'settings writes omit the retired layout section'
	);
	await app.page.reload({ waitUntil: 'domcontentloaded' });
	await waitFor(`document.querySelector('[data-collapsible]')?.dataset.state === 'collapsed'`);
	await click('[data-sidebar="footer"] [data-sidebar="menu-button"]');
	await waitFor(`!!document.querySelector('[role="menuitem"]')`);
	await evaluate(
		`Array.from(document.querySelectorAll('[role="menuitem"]')).find(item => item.textContent.trim() === 'Log out').click()`
	);
	await waitFor(`location.pathname === '/'`);
	assert.equal(
		await evaluate(`localStorage.getItem('sidebar:state')`),
		'false',
		'logout preserves the local sidebar preference'
	);
	await app.page.goto('/app', { waitUntil: 'domcontentloaded' });
	await waitFor(`document.querySelector('[data-collapsible]')?.dataset.state === 'collapsed'`);
});

for (const theme of ['dark', 'light'] as const) {
	test(`settings status pill choreography, repeat saves, error abort, and contrast (${theme})`, async ({
		app
	}) => {
		const { evaluate, page, waitFor, waitForAnimations } = app;
		await app.viewport(1200, 800);
		await app.page.goto(`/app?harness=settings&open=true&theme=${theme}`, {
			waitUntil: 'domcontentloaded'
		});
		await waitFor(`!!document.querySelector('[data-account-menu-trigger]')`);
		await page.locator('[data-account-menu-trigger]').click();
		await page.getByRole('menuitem', { name: 'Settings' }).click();
		await waitFor(
			`!!document.querySelector('[data-content-overlay][data-overlay-state="open"]') && document.querySelector('#setting-chat-show_badges')?.disabled === false`
		);
		await evaluate(`window.settingsNative.delay = 0`);

		// Quiet idle header at mount: collapsed to 0px and unfocusable.
		const idle = await evaluate<{
			open: string | null;
			phase: string | null;
			slotWidth: number;
			tabIndex: number;
			disabled: boolean;
		}>(`(() => {
			const slot = document.querySelector('[data-settings-status-slot]');
			const trigger = document.querySelector('[data-settings-status]');
			return {
				open: slot.getAttribute('data-open'),
				phase: slot.getAttribute('data-phase'),
				slotWidth: Math.round(slot.getBoundingClientRect().width),
				tabIndex: trigger.tabIndex,
				disabled: trigger.disabled
			};
		})()`);
		assert.deepEqual(idle, {
			open: 'false',
			phase: 'idle',
			slotWidth: 0,
			tabIndex: -1,
			disabled: true
		});

		await evaluate(`window.__initialStatusNode = document.querySelector('[data-settings-status]')`);

		const contrastOfPill = () =>
			evaluate<number>(`(() => {
				const pill = document.querySelector('[data-settings-status]');
				const label = document.querySelector('[data-settings-status-label]');
				const canvas = document.createElement('canvas');
				canvas.width = 1;
				canvas.height = 1;
				const ctx = canvas.getContext('2d');
				const sample = (...layers) => {
					ctx.clearRect(0, 0, 1, 1);
					for (const layer of layers) {
						if (!layer) continue;
						ctx.fillStyle = layer;
						ctx.fillRect(0, 0, 1, 1);
					}
					const [r, g, b] = ctx.getImageData(0, 0, 1, 1).data;
					const lin = (c) => {
						const s = c / 255;
						return s <= 0.03928 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
					};
					return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
				};
				const rootBg = getComputedStyle(document.body).backgroundColor;
				const pillBg = getComputedStyle(pill).backgroundColor;
				const fg = getComputedStyle(label).color;
				const lBg = sample(rootBg, pillBg);
				const lFg = sample(rootBg, pillBg, fg);
				const [hi, lo] = lBg > lFg ? [lBg, lFg] : [lFg, lBg];
				return (hi + 0.05) / (lo + 0.05);
			})()`);

		// Fast save skips spinner, expands pill in place, and draws checkmark.
		await page.locator('#setting-chat-show_badges').click();
		await waitFor(
			`document.querySelector('[data-settings-status-slot]')?.getAttribute('data-phase') === 'saved'`
		);
		await waitForAnimations('[data-settings-status-slot], [data-settings-status-slot] *');

		const saved = await evaluate<{
			sameNode: boolean;
			open: string | null;
			label: string;
			cycle: string | null;
			hasCheckPath: boolean;
			pillWidth: number;
		}>(`(() => {
			const slot = document.querySelector('[data-settings-status-slot]');
			const trigger = document.querySelector('[data-settings-status]');
			return {
				sameNode: trigger === window.__initialStatusNode,
				open: slot.getAttribute('data-open'),
				label: document.querySelector('[data-settings-status-label]').textContent.trim(),
				cycle: trigger.getAttribute('data-confirm-cycle'),
				hasCheckPath: !!trigger.querySelector('[data-check-trace]'),
				pillWidth: Math.round(trigger.getBoundingClientRect().width)
			};
		})()`);
		assert.equal(saved.sameNode, true);
		assert.equal(saved.open, 'true');
		assert.equal(saved.label, 'Saved');
		assert.equal(saved.cycle, '1');
		assert.equal(saved.hasCheckPath, true);
		assert.ok(saved.pillWidth > 40, `Expected visible Saved pill, got ${saved.pillWidth}px`);
		assert.ok(
			(await contrastOfPill()) >= 4.5,
			`Expected >= 4.5:1 contrast for Saved pill (${theme})`
		);

		// Repeat fast save while pill is open re-triggers confirmCycle in place.
		await page.locator('#setting-chat-show_badges').click();
		await waitFor(
			`document.querySelector('[data-settings-status]')?.getAttribute('data-confirm-cycle') === '2'`
		);
		assert.equal(
			await evaluate(
				`document.querySelector('[data-settings-status]') === window.__initialStatusNode`
			),
			true
		);

		// Auto-collapses cleanly back to quiet idle after dwell.
		await waitFor(
			`document.querySelector('[data-settings-status-slot]')?.getAttribute('data-open') === 'false'`,
			5000
		);
		await waitForAnimations('[data-settings-status-slot]');
		assert.equal(
			await evaluate(
				`Math.round(document.querySelector('[data-settings-status-slot]').getBoundingClientRect().width)`
			),
			0
		);

		// Slow held save opens Saving after 300ms delay, then morphs in place to Saved.
		await evaluate(`window.settingsNative.hold = true`);
		await page.locator('#setting-chat-show_badges').click();
		await waitFor(
			`document.querySelector('[data-settings-status-slot]')?.getAttribute('data-phase') === 'saving'`
		);
		assert.equal(
			await evaluate(`document.querySelector('[data-settings-status-label]').textContent.trim()`),
			'Saving…'
		);
		await evaluate(`window.settingsNative.release()`);
		await waitFor(
			`document.querySelector('[data-settings-status-slot]')?.getAttribute('data-phase') === 'saved'`
		);

		// Failed save aborts immediately to Save failed with tooltip detail and >= 4.5:1 contrast.
		await evaluate(`window.settingsNative.fail = true`);
		await page.locator('#setting-chat-show_badges').click();
		await waitFor(
			`document.querySelector('[data-settings-status-slot]')?.getAttribute('data-phase') === 'error'`
		);
		await waitForAnimations('[data-settings-status-slot], [data-settings-status-slot] *');
		assert.equal(
			await evaluate(`document.querySelector('[data-settings-status-label]').textContent.trim()`),
			'Save failed'
		);
		assert.ok(
			(await contrastOfPill()) >= 4.5,
			`Expected >= 4.5:1 contrast for Error pill (${theme})`
		);

		// Narrow header check: pill fits without horizontal overflow.
		await app.viewport(480, 800);
		const narrowHeader = await evaluate<{ overflow: boolean }>(`(() => {
			const header = document.querySelector('[data-content-overlay] header');
			const pill = document.querySelector('[data-settings-status]');
			return {
				overflow: pill.getBoundingClientRect().right > header.getBoundingClientRect().right
			};
		})()`);
		assert.equal(
			narrowHeader.overflow,
			false,
			`Status pill must not overflow narrow header (${theme})`
		);

		await evaluate(`window.settingsNative.fail = false`);
	});
}

test('settings status pill respects prefers-reduced-motion while keeping dwell beats', async ({
	app
}) => {
	const { evaluate, page, waitFor } = app;
	await page.emulateMedia({ reducedMotion: 'reduce' });
	await app.viewport(960, 720);
	await page.goto('/app?harness=settings&open=true&theme=dark', {
		waitUntil: 'domcontentloaded'
	});
	await waitFor(`!!document.querySelector('[data-account-menu-trigger]')`);
	await page.locator('[data-account-menu-trigger]').click();
	await page.getByRole('menuitem', { name: 'Settings' }).click();
	await waitFor(
		`!!document.querySelector('[data-content-overlay][data-overlay-state="open"]') && document.querySelector('#setting-chat-show_badges')?.disabled === false`
	);
	await evaluate(`window.settingsNative.delay = 0`);

	await page.locator('#setting-chat-show_badges').click();
	await waitFor(
		`document.querySelector('[data-settings-status-slot]')?.getAttribute('data-phase') === 'saved'`
	);

	const motion = await evaluate<{
		slotTransition: string;
		checkAnimation: string;
		checkOffset: string;
	}>(`(() => {
		const slot = document.querySelector('[data-settings-status-slot]');
		const check = document.querySelector('[data-check-trace]');
		return {
			slotTransition: getComputedStyle(slot).transitionDuration,
			checkAnimation: getComputedStyle(check).animationName,
			checkOffset: getComputedStyle(check).strokeDashoffset
		};
	})()`);
	assert.equal(motion.slotTransition, '0s');
	assert.equal(motion.checkAnimation, 'none');
	assert.equal(motion.checkOffset, '0px');

	// Dwell beat still runs under reduced motion and collapses back to idle.
	await waitFor(
		`document.querySelector('[data-settings-status-slot]')?.getAttribute('data-open') === 'false'`,
		5000
	);

	// Escape closes cleanly under reduced motion as well.
	await page.keyboard.press('Escape');
	await waitFor(`!document.querySelector('[data-content-overlay]')`);
});

test('in-app Reduce motion setting toggles UI animations independently of OS preference', async ({
	app
}) => {
	const { evaluate, page, waitFor } = app;
	await page.emulateMedia({ reducedMotion: 'no-preference' });
	await app.viewport(960, 720);
	await page.goto('/app?harness=settings&open=true&theme=dark', {
		waitUntil: 'domcontentloaded'
	});
	await waitFor(`!!document.querySelector('[data-account-menu-trigger]')`);
	assert.equal(await evaluate(`document.documentElement.dataset.reduceMotion`), 'false');

	const openAppSettings = async () => {
		await page.locator('[data-account-menu-trigger]').click();
		await page.getByRole('menuitem', { name: 'Settings' }).click();
		await waitFor(
			`!!document.querySelector('[data-content-overlay][data-overlay-state="open"]') && document.querySelector('#setting-chat-show_badges')?.disabled === false`
		);
		await page.locator('[data-settings-category="app"]').click();
		await waitFor(`!!document.querySelector('[data-setting-row="appearance.reduce_motion"]')`);
	};

	await openAppSettings();
	await evaluate(`window.settingsNative.delay = 0`);

	// Switch Reduce motion to On while OS prefers-reduced-motion is no-preference.
	await page
		.locator('[data-setting-row="appearance.reduce_motion"] button', { hasText: /^On$/ })
		.click();
	await waitFor(`document.documentElement.dataset.reduceMotion === 'true'`);
	assert.equal(
		await evaluate(`window.settingsNative.writes.at(-1)?.appearance.reduce_motion`),
		'on'
	);
	assert.equal(
		await evaluate(
			`getComputedStyle(document.querySelector('[data-sidebar="panel"]')).transitionDuration`
		),
		'0s'
	);

	// Account menu mini-morph is also disabled under Reduce motion On.
	await page.keyboard.press('Escape');
	await waitFor(`!document.querySelector('[data-content-overlay]')`);
	await page.locator('[data-account-menu-trigger]').click();
	await waitFor(`!!document.querySelector('[data-account-menu-content]')`);
	assert.equal(
		await evaluate(
			`getComputedStyle(document.querySelector('[data-account-menu-content]')).animationName`
		),
		'none'
	);
	await page.keyboard.press('Escape');
	await waitFor(`!document.querySelector('[data-account-menu-content]')`);

	// Reload and confirm persistence keeps reduced motion active.
	await page.reload({ waitUntil: 'domcontentloaded' });
	await waitFor(`document.documentElement.dataset.reduceMotion === 'true'`);

	// Emulate OS reduced motion ON, then force in-app Reduce motion to Off.
	await page.emulateMedia({ reducedMotion: 'reduce' });
	await openAppSettings();
	await evaluate(`window.settingsNative.delay = 0`);
	await page
		.locator('[data-setting-row="appearance.reduce_motion"] button', { hasText: /^Off$/ })
		.click();
	await waitFor(`document.documentElement.dataset.reduceMotion === 'false'`);
	assert.equal(
		await evaluate(`window.settingsNative.writes.at(-1)?.appearance.reduce_motion`),
		'off'
	);
	assert.notEqual(
		await evaluate(
			`getComputedStyle(document.querySelector('[data-sidebar="panel"]')).transitionDuration`
		),
		'0s'
	);

	// Returning to System follows the emulated OS reduced-motion preference again.
	await page
		.locator('[data-setting-row="appearance.reduce_motion"] button', { hasText: /^System$/ })
		.click();
	await waitFor(`document.documentElement.dataset.reduceMotion === 'true'`);
});

test('account menu morph handoff dissolves in place without shrinking while normal close still exits', async ({
	app
}) => {
	const { evaluate, page, waitFor } = app;
	await page.emulateMedia({ reducedMotion: 'no-preference' });
	await app.viewport(1200, 800);
	await page.goto('/app?harness=settings&open=true&theme=dark', {
		waitUntil: 'domcontentloaded'
	});
	await waitFor(`!!document.querySelector('[data-account-menu-trigger]')`);

	const observeMenuClose = async () => {
		await evaluate(`(() => {
			const menu = document.querySelector('[data-account-menu-content]');
			window.__menuCloseSnapshot = null;
			const observer = new MutationObserver(() => {
				if (menu.getAttribute('data-state') === 'closed' && !window.__menuCloseSnapshot) {
					const style = getComputedStyle(menu);
					window.__menuCloseSnapshot = {
						morphingAttr: menu.getAttribute('data-morphing-to-overlay'),
						animationName: style.animationName,
						transform: style.transform,
						pointerEvents: style.pointerEvents,
						backgroundColor: style.backgroundColor,
						borderTopColor: style.borderTopColor,
						boxShadow: style.boxShadow
					};
					observer.disconnect();
				}
			});
			observer.observe(menu, {
				attributes: true,
				attributeFilter: ['data-state', 'data-morphing-to-overlay']
			});
		})()`);
	};

	await page.locator('[data-account-menu-trigger]').click();
	await waitFor(`!!document.querySelector('[data-account-menu-content]')`);
	await app.waitForAnimations('[data-account-menu-content]');
	await observeMenuClose();

	await page.getByRole('menuitem', { name: 'Settings' }).click();
	await waitFor(`!!document.querySelector('[data-content-overlay][data-overlay-state="open"]')`);
	await waitFor(`!document.querySelector('[data-account-menu-content]')`);

	const handoff = await evaluate<{
		morphingAttr: string | null;
		animationName: string;
		transform: string;
		pointerEvents: string;
		backgroundColor: string;
		borderTopColor: string;
		boxShadow: string;
	} | null>(`window.__menuCloseSnapshot`);
	assert.deepEqual(
		handoff && {
			morphingAttr: handoff.morphingAttr,
			animationName: handoff.animationName,
			transform: handoff.transform,
			pointerEvents: handoff.pointerEvents,
			backgroundColor: handoff.backgroundColor,
			borderTopColor: handoff.borderTopColor
		},
		{
			morphingAttr: 'true',
			animationName: 'morph-popover-handoff',
			transform: 'none',
			pointerEvents: 'none',
			backgroundColor: 'rgba(0, 0, 0, 0)',
			borderTopColor: 'rgba(0, 0, 0, 0)'
		}
	);
	assert.equal(
		handoff?.boxShadow === 'none' ||
			/^rgba\(0, 0, 0, 0\) 0px 0px 0px 0px(, rgba\(0, 0, 0, 0\) 0px 0px 0px 0px)*$/.test(
				handoff?.boxShadow ?? ''
			),
		true,
		`handoff menu drops visible box-shadow (got ${handoff?.boxShadow})`
	);

	// Close Settings, then re-open and dismiss the account menu normally via Escape.
	await page.keyboard.press('Escape');
	await waitFor(`!document.querySelector('[data-content-overlay]')`);
	assert.equal(
		await evaluate(`document.activeElement?.matches('main[data-app-main]')`),
		true,
		'Settings Escape focuses main landmark on Home'
	);

	await page.locator('[data-account-menu-trigger]').click();
	await waitFor(`!!document.querySelector('[data-account-menu-content]')`);
	await app.waitForAnimations('[data-account-menu-content]');
	await observeMenuClose();

	await page.keyboard.press('Escape');
	await waitFor(`!document.querySelector('[data-account-menu-content]')`);
	assert.equal(
		await evaluate(`document.activeElement?.matches('main[data-app-main]')`),
		true,
		'Account menu Escape focuses main landmark on Home'
	);
	assert.equal(
		await evaluate(`document.activeElement?.hasAttribute('data-account-menu-trigger')`),
		false,
		'Account menu Escape does not refocus avatar trigger'
	);

	const normalExit = await evaluate<{
		morphingAttr: string | null;
		animationName: string;
	} | null>(`window.__menuCloseSnapshot`);
	assert.equal(normalExit?.morphingAttr, null);
	assert.equal(normalExit?.animationName, 'morph-popover-exit');

	// Report a bug sheet Escape focuses main on Home.
	await page.locator('[data-account-menu-trigger]').click();
	await page.getByRole('menuitem', { name: 'Report a bug' }).click();
	await waitFor(`!!document.querySelector('[role="dialog"][data-state="open"]')`);
	await page.keyboard.press('Escape');
	await waitFor(`!document.querySelector('[role="dialog"][data-state="open"]')`);
	assert.equal(
		await evaluate(`document.activeElement?.matches('main[data-app-main]')`),
		true,
		'Report sheet Escape focuses main landmark on Home'
	);

	// Account menu Escape and Report sheet Escape focus chat input when in a chat room.
	await page.goto('/app/chat/twitch/maya?harness=settings&open=true&theme=dark', {
		waitUntil: 'domcontentloaded'
	});
	await waitFor(`!!document.querySelector('[data-chat-input]')`);

	await page.locator('[data-account-menu-trigger]').click();
	await waitFor(`!!document.querySelector('[data-account-menu-content]')`);
	await page.keyboard.press('Escape');
	await waitFor(`!document.querySelector('[data-account-menu-content]')`);
	assert.equal(
		await evaluate(`document.activeElement?.matches('[data-chat-input]')`),
		true,
		'Account menu Escape focuses chat input in chat'
	);

	await page.locator('[data-account-menu-trigger]').click();
	await page.getByRole('menuitem', { name: 'Report a bug' }).click();
	await waitFor(`!!document.querySelector('[role="dialog"][data-state="open"]')`);
	await page.keyboard.press('Escape');
	await waitFor(`!document.querySelector('[role="dialog"][data-state="open"]')`);
	assert.equal(
		await evaluate(`document.activeElement?.matches('[data-chat-input]')`),
		true,
		'Report sheet Escape focuses chat input in chat'
	);
});

test('account menu surfaces permissions update status, deep-links to App settings, and restores Back focus', async ({
	app
}) => {
	const { evaluate, page, waitFor } = app;
	await page.emulateMedia({ reducedMotion: 'reduce' });
	await app.viewport(1200, 620);
	await page.goto('/app/chat/twitch/maya?harness=settings&open=true&theme=dark', {
		waitUntil: 'domcontentloaded'
	});
	await waitFor(`!!document.querySelector('[data-account-menu-trigger]')`);

	// Up to date: account menu shows static "Signed in" and no update action.
	await page.locator('[data-account-menu-trigger]').click();
	await waitFor(`!!document.querySelector('[data-account-menu-content][data-state="open"]')`);
	assert.equal(
		await evaluate(`!!document.querySelector('[data-account-menu-permissions-update]')`),
		false,
		'up-to-date permissions do not render the update menu item'
	);
	assert.equal(
		await evaluate(
			`document.querySelector('[data-account-menu-content]')?.textContent?.includes('Signed in')`
		),
		true,
		'up-to-date permissions show Signed in'
	);
	await page.keyboard.press('Escape');
	await waitFor(`!document.querySelector('[data-account-menu-content]')`);

	// Trigger scope update available and verify sidebar avatar trigger stays uncluttered.
	await evaluate(`window.settingsNative.setAuthPermissions({
		scope_status: 'update_available',
		desired_scopes: ['user:read:chat', 'user:read:moderated_channels'],
		granted_scopes: ['user:read:chat'],
		missing_scopes: ['user:read:moderated_channels']
	})`);
	assert.equal(
		await evaluate(
			`!!document.querySelector('[data-account-menu-trigger] [data-permissions-avatar-status]')`
		),
		false,
		'closed sidebar avatar does not add an extra permissions badge'
	);

	// Open account menu and click "Permissions update available".
	await page.locator('[data-account-menu-trigger]').click();
	await waitFor(`!!document.querySelector('[data-account-menu-permissions-update]')`);
	assert.equal(
		await evaluate(
			`document.querySelector('[data-account-menu-permissions-update]')?.textContent?.trim()`
		),
		'Permissions update available'
	);
	assert.equal(
		await evaluate<boolean>(`(() => {
			const label = document.querySelector('[data-account-menu-permissions-update] span');
			return Boolean(label) && label.scrollWidth <= label.clientWidth + 1;
		})()`),
		true,
		'Permissions update available label fits without horizontal clipping'
	);
	await page.locator('[data-account-menu-permissions-update]').click();

	// Settings opens on App, scrolls Account & permissions into view, and focuses Update permissions.
	await waitFor(
		`!!document.querySelector('[data-content-overlay][data-overlay-panel="settings"][data-overlay-state="open"]')`
	);
	assert.equal(
		await evaluate(
			`document.querySelector('[data-settings-category="app"]')?.getAttribute('aria-current')`
		),
		'page',
		'opens Settings directly on the App category'
	);
	assert.equal(
		await evaluate(`document.activeElement?.hasAttribute('data-update-permissions-button')`),
		true,
		'focuses the Update permissions button'
	);
	const sectionVisible = await evaluate<boolean>(`(() => {
		const scroller = document.querySelector('[data-settings-content]');
		const section = document.querySelector('[data-settings-section="Account & permissions"]');
		if (!scroller || !section) return false;
		const s = scroller.getBoundingClientRect();
		const r = section.getBoundingClientRect();
		return r.top >= s.top - 2 && r.bottom <= s.bottom + 2;
	})()`);
	assert.equal(sectionVisible, true, 'Account & permissions section is scrolled into view');

	// Back returns to the account menu with the permissions update item focused.
	await page.locator('[data-overlay-back]').click();
	await waitFor(
		`!document.querySelector('[data-content-overlay]') && !!document.querySelector('[data-account-menu-content][data-state="open"]')`
	);
	assert.equal(
		await evaluate(`document.activeElement?.hasAttribute('data-account-menu-permissions-update')`),
		true,
		'Back restores focus to the Permissions update available item'
	);

	// Re-open via permissions update, resolve scope update, and verify Back falls back to Settings.
	await page.locator('[data-account-menu-permissions-update]').click();
	await waitFor(
		`!!document.querySelector('[data-content-overlay][data-overlay-panel="settings"][data-overlay-state="open"]')`
	);
	await evaluate(`window.settingsNative.setAuthPermissions({
		scope_status: 'up_to_date',
		granted_scopes: ['user:read:chat', 'user:read:moderated_channels'],
		missing_scopes: []
	})`);
	await page.locator('[data-overlay-back]').click();
	await waitFor(
		`!document.querySelector('[data-content-overlay]') && !!document.querySelector('[data-account-menu-content][data-state="open"]')`
	);
	assert.equal(
		await evaluate(`!!document.querySelector('[data-account-menu-permissions-update]')`),
		false,
		'update item disappears once permissions are up to date'
	);
	assert.equal(
		await evaluate(`document.activeElement?.hasAttribute('data-account-menu-settings')`),
		true,
		'Back falls back to focusing Settings once permissions update item is gone'
	);
});

test('chat history settings toggle, storage stats, per-channel clear, and clear-all flow', async ({
	app
}) => {
	const { evaluate, page, waitFor } = app;
	await app.viewport(960, 800);
	await app.page.goto('/app?harness=settings&open=true&theme=dark', {
		waitUntil: 'domcontentloaded'
	});
	await waitFor(`!!document.querySelector('[data-account-menu-trigger]')`);

	await evaluate(`(() => {
		window.settingsNative.chatHistoryStats = {
			db_bytes: 2 * 1024 * 1024,
			wal_bytes: 512 * 1024,
			total_bytes: 2_621_440,
			total_entries: 1500,
			channels: [
				{ provider: 'twitch', broadcaster_id: '1', login: 'maya', display_name: 'Maya', entry_count: 900 },
				{ provider: 'twitch', broadcaster_id: '2', login: 'shaka', display_name: '釈迦', entry_count: 300 },
				{ provider: 'twitch', broadcaster_id: '3', login: 'alpha', display_name: 'Alpha', entry_count: 100 },
				{ provider: 'twitch', broadcaster_id: '4', login: 'beta', display_name: 'Beta', entry_count: 80 },
				{ provider: 'twitch', broadcaster_id: '5', login: 'gamma', display_name: 'Gamma', entry_count: 70 },
				{ provider: 'twitch', broadcaster_id: '6', login: 'delta', display_name: 'Delta', entry_count: 50 }
			]
		};
	})()`);

	// Open Settings directly via account menu.
	await page.locator('[data-account-menu-trigger]').click();
	await waitFor(`!!document.querySelector('[data-account-menu-settings]')`);
	await page.locator('[data-account-menu-settings]').click();
	await waitFor(`!!document.querySelector('[data-chat-history-summary]')`);

	assert.equal(
		await evaluate(`document.querySelector('[data-chat-history-summary]')?.textContent?.trim()`),
		'2.5 MB on disk · 1,500 messages across 6 channels'
	);

	// Toggle Save chat history off: shows Paused pill, preserves saved stats and clear controls.
	await page.locator('#setting-chat-history_persistence_enabled').click();
	await waitFor(`!!document.querySelector('[data-chat-history-paused]')`);
	assert.equal(
		await evaluate(
			`document.querySelector('[data-chat-history-clear-all]')?.hasAttribute('disabled')`
		),
		false,
		'Clear all remains enabled while persistence is paused'
	);

	// Expand channel breakdown, filter to shaka, and clear that channel with confirmation.
	await page.locator('[data-chat-history-channels-toggle]').click();
	await waitFor(`document.querySelectorAll('[data-chat-history-channel-row]').length === 6`);
	await page.locator('[data-chat-history-channel-filter]').fill('shaka');
	await waitFor(`document.querySelectorAll('[data-chat-history-channel-row]').length === 1`);

	await page.locator('[data-chat-history-clear-channel="2"]').click();
	await waitFor(`!!document.querySelector('[data-chat-history-confirm-dialog]')`);
	await page.locator('[data-chat-history-confirm-action]').click();
	await waitFor(
		`document.querySelector('[data-chat-history-status]')?.textContent?.includes('Cleared 300 messages from 釈迦.')`
	);
	assert.equal(
		await evaluate(
			`document.querySelector('[data-chat-history-summary]')?.textContent?.includes('1,200 messages across 5 channels')`
		),
		true
	);

	// Clear all with confirmation and verify empty state and zero overflow on narrow viewport.
	await page.locator('[data-chat-history-clear-all]').click();
	await waitFor(`!!document.querySelector('[data-chat-history-confirm-dialog]')`);
	await page.locator('[data-chat-history-confirm-action]').click();
	await waitFor(
		`document.querySelector('[data-chat-history-summary]')?.textContent?.trim() === '0 B on disk · No saved messages yet.'`
	);
	assert.equal(
		await evaluate(
			`document.querySelector('[data-chat-history-clear-all]')?.hasAttribute('disabled')`
		),
		true,
		'Clear all is disabled when no saved messages remain'
	);

	await app.viewport(375, 800);
	await evaluate('new Promise(requestAnimationFrame)');
	assert.equal(
		await evaluate(`document.documentElement.scrollWidth <= innerWidth`),
		true,
		'Chat history settings have no horizontal overflow at 375px'
	);
});
