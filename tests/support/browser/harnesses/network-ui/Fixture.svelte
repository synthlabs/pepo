<script lang="ts">
	/* eslint-disable @typescript-eslint/no-explicit-any */
	import { onMount, tick } from 'svelte';
	import Layout from '../../../../../src/routes/app/+layout.svelte';
	import NetworkStatus from '#lib/components/network-status.svelte';
	import { applyReduceMotionPreference } from '#lib/motion.svelte.ts';
	import { applyThemePreference } from '#lib/settings.ts';
	import { appErrors } from '#lib/errors/controller.ts';
	import { native, params } from './native.svelte';
	import { settingsState } from './settings.svelte';

	let verdict = $state('running');
	let details = $state('');
	let mounted = $state(true);
	let login = $state(false);
	$effect(() => applyThemePreference(settingsState.value.appearance.theme));
	$effect(() => applyReduceMotionPreference(settingsState.value.appearance.reduce_motion));

	const flush = async () => {
		await tick();
		await new Promise(requestAnimationFrame);
		await new Promise(requestAnimationFrame);
	};
	async function advance(ms: number) {
		check(window.advanceClock, 'Missing Playwright clock bridge');
		await window.advanceClock(ms);
		await flush();
	}
	async function waitUntil<T>(
		predicate: () => T,
		message: string,
		timeout = 5000
	): Promise<NonNullable<T>> {
		const deadline = performance.now() + timeout;
		while (performance.now() < deadline) {
			const value = predicate();
			if (value) return value;
			await new Promise(requestAnimationFrame);
		}
		throw new Error(message);
	}
	const animationsSettled = (node: Element | null) =>
		!node ||
		node
			.getAnimations()
			.every(
				(animation) =>
					animation.playState !== 'running' ||
					animation.effect?.getComputedTiming().iterations === Infinity
			);
	function check(condition: unknown, message: string): asserts condition {
		if (!condition) throw new Error(message);
	}
	function button(text: string): HTMLElement {
		const target = [...document.querySelectorAll<HTMLElement>('button,[role="menuitem"]')].find(
			(node) => node.textContent?.trim() === text
		);
		check(target, 'Missing action: ' + text);
		return target;
	}
	async function click(text: string) {
		button(text).click();
		await flush();
	}
	let revision = 0;
	function emit(issues: any[]) {
		native.snapshot = { revision: ++revision, issues };
		native.listeners.get('network_status')?.({ payload: native.snapshot });
	}
	const avatar = () => document.querySelector<HTMLElement>('[data-account-menu-trigger]')!;
	const drawer = () => document.querySelector<HTMLElement>('[data-network-drawer]');
	const tooltip = () =>
		[...document.querySelectorAll<HTMLElement>('[data-network-tooltip]')].find(
			(node) => node.closest('[data-tooltip-content]')?.getAttribute('data-state') !== 'closed'
		);
	function rgb(css: string) {
		const canvas = document.createElement('canvas');
		const context = canvas.getContext('2d')!;
		context.fillStyle = css;
		context.fillRect(0, 0, 1, 1);
		return [...context.getImageData(0, 0, 1, 1).data];
	}
	function backdrop(node: HTMLElement | null) {
		for (; node; node = node.parentElement) {
			const color = rgb(getComputedStyle(node).backgroundColor);
			if (color[3] === 255) return color;
		}
		return rgb('white');
	}
	function contrast(left: number[], right: number[]) {
		const luminance = (color: number[]) =>
			color
				.slice(0, 3)
				.map((value) => value / 255)
				.map((value) => (value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4))
				.reduce((total, value, i) => total + value * [0.2126, 0.7152, 0.0722][i], 0);
		const values = [luminance(left), luminance(right)].sort((a, b) => b - a);
		return (values[0] + 0.05) / (values[1] + 0.05);
	}
	async function closeDrawer() {
		await click('Close');
		await waitUntil(() => !drawer(), 'Drawer did not close');
		await flush();
	}
	async function openSettingsOverlay() {
		avatar().click();
		await waitUntil(
			() => document.querySelector('[role="menu"]'),
			'Account avatar stopped opening its menu'
		);
		await flush();
		await click('Settings');
		await waitUntil(
			() =>
				document.querySelector(
					'[data-content-overlay][data-overlay-panel="settings"][data-overlay-state="open"]'
				),
			'Settings overlay did not open'
		);
		await flush();
	}
	async function closeSettingsOverlay() {
		const closeButton = document.querySelector<HTMLElement>('[data-overlay-close]');
		check(closeButton, 'Missing settings overlay close button');
		closeButton.click();
		await waitUntil(
			() => !document.querySelector('[data-content-overlay]'),
			'Settings overlay did not close'
		);
		await flush();
	}

	onMount(() => {
		void (async () => {
			await waitUntil(() => native.initial, 'Native status did not connect');
			check(native.networkListeners === 1, 'More than one native subscription');
			check(
				!document.querySelector('[data-network-avatar-status]'),
				'Healthy avatar showed an indicator'
			);
			const issue = {
				id: 'FFZ emotes:timeout',
				feature: 'FFZ emotes',
				category: 'timeout',
				message: 'A slow request timed out.',
				failures: 17,
				affected: 17,
				cached: true,
				last_failure_at: Date.now(),
				retry_at: Date.now() + 15000,
				retryable: true,
				core: false,
				can_retry: true
			};
			const seven = { ...issue, id: '7tv:timeout', feature: '7TV emotes' };
			const bttv = { ...issue, id: 'bttv:timeout', feature: 'BTTV emotes' };
			for (let i = 1; i <= 17; i++) emit([{ ...issue, failures: i, affected: i }]);
			native.initial({ revision: 0, issues: [] });
			await flush();
			check(
				!document.querySelector('[data-network-avatar-status]'),
				'Transient startup burst surfaced before 60 seconds'
			);
			check(
				!avatar().getAttribute('aria-label')?.includes('refreshing'),
				'Suppressed transient issue leaked into avatar aria-label'
			);
			await advance(59_000);
			check(
				!document.querySelector('[data-network-avatar-status]'),
				'Transient startup burst surfaced at 59 seconds'
			);
			emit([]);
			await flush();
			await advance(5_000);
			check(
				!document.querySelector('[data-network-avatar-status]'),
				'Recovered transient issue surfaced after 60 seconds'
			);
			emit([{ ...issue, failures: 1, affected: 1 }]);
			await flush();
			await advance(30_000);
			emit([{ ...issue, failures: 17, affected: 17 }]);
			await flush();
			await advance(29_000);
			check(
				!document.querySelector('[data-network-avatar-status]'),
				'Repeated transient failure surfaced before 60 seconds'
			);
			await advance(1_000);
			await waitUntil(
				() => document.querySelectorAll('[data-network-avatar-status]').length === 1,
				'Startup burst did not produce one avatar indicator at 60 seconds'
			);
			const dot = document.querySelector<HTMLElement>('[data-network-avatar-status]')!;
			const dotRect = dot.getBoundingClientRect();
			const avatarRect = dot.parentElement!.getBoundingClientRect();
			check(
				dotRect.left + dotRect.width / 2 <= avatarRect.left + avatarRect.width / 2,
				'Network status dot should sit on the top-left side of the avatar'
			);
			check(
				contrast(rgb(getComputedStyle(dot).backgroundColor), backdrop(dot.parentElement)) >= 3,
				'Avatar indicator has insufficient contrast'
			);
			check(!document.querySelector('header [data-network-status]'), 'Old header button remained');
			check(
				!document.querySelector('[data-network-header-status]'),
				'Chat route showed a Settings icon'
			);
			check(
				appErrors.snapshot().notifications.length === 0,
				'A transient failure produced a popup'
			);
			emit([seven, bttv, { ...seven, id: '7tv:connection' }]);
			await flush();
			check(
				!document.querySelector('[data-network-avatar-status]'),
				'Fresh transient features surfaced before 60 seconds'
			);
			await advance(60_000);
			await waitUntil(
				() => document.querySelector('[data-network-avatar-status]'),
				'Transient features did not surface at 60 seconds'
			);
			avatar().focus();
			await waitUntil(() => tooltip(), 'Avatar focus did not show the tooltip');
			check(
				tooltip()!.textContent?.includes('Some features are still refreshing in the background:'),
				'Tooltip heading changed'
			);
			check(
				[...tooltip()!.querySelectorAll('li')].map((node) => node.textContent).join('|') ===
					'7TV emotes|BTTV emotes',
				'Feature list was duplicated or out of order'
			);
			avatar().dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
			await waitUntil(() => !tooltip(), 'Escape did not dismiss the tooltip');
			avatar().blur();
			avatar().dispatchEvent(new PointerEvent('pointerenter', { pointerType: 'mouse' }));
			await waitUntil(() => tooltip(), 'Avatar hover did not show the tooltip');
			avatar().click();
			await waitUntil(
				() => document.querySelector('[role="menu"]'),
				'Account avatar stopped opening its menu'
			);
			await flush();
			check(
				avatar().getAttribute('data-state') === 'open',
				'Account menu lost its open-state styling'
			);
			check(!tooltip() && !drawer(), 'Account menu opened status UI');
			await click('Settings');
			await waitUntil(
				() =>
					document.querySelector(
						'[data-content-overlay][data-overlay-panel="settings"][data-overlay-state="open"]'
					) && document.querySelector('[data-network-header-status]'),
				'Settings overlay failed to open'
			);
			await flush();
			check(
				!document.querySelector('[data-network-avatar-status]'),
				'Settings retained the avatar indicator'
			);
			const icon = document.querySelector<HTMLElement>('[data-network-header-status]')!;
			check(
				icon &&
					document.querySelector('[data-content-overlay] header h1')?.parentElement?.contains(icon),
				'Settings status icon was outside the left title group'
			);
			check(
				contrast(rgb(getComputedStyle(icon.querySelector('svg')!).color), backdrop(icon)) >= 3,
				'Settings status icon has insufficient contrast'
			);
			icon.focus();
			await waitUntil(() => tooltip(), 'Settings focus did not show tooltip');
			icon.click();
			await flush();
			check(!drawer(), 'Settings status icon opened the drawer');
			await click('App');
			const activityButton = () =>
				document.querySelector<HTMLElement>('[data-open-background-activity]')!;
			check(activityButton(), 'Missing Background activity button in App settings');
			activityButton().focus();
			await waitUntil(() => !tooltip(), 'Moving focus did not close settings tooltip');

			// Verify Settings header indicator honors the 60s grace period while the drawer stays immediate.
			emit([]);
			await flush();
			await waitUntil(
				() => !document.querySelector('[data-network-header-status]'),
				'Recovered Settings icon remained visible'
			);
			emit([issue]);
			await flush();
			check(
				!document.querySelector('[data-network-header-status]'),
				'Transient issue surfaced in Settings header before 60 seconds'
			);
			activityButton().click();
			await flush();
			await waitUntil(
				() => drawer() && animationsSettled(drawer()),
				'App settings did not open the drawer during grace'
			);
			check(
				document.querySelectorAll('[data-network-issues] > li').length === 1,
				'Grace-period issue was hidden from the drawer'
			);
			check(
				drawer()!.textContent?.includes('Using saved data'),
				'Cache fallback was not explained'
			);
			await closeDrawer();
			await advance(60_000);
			await waitUntil(
				() => document.querySelector('[data-network-header-status]'),
				'Transient issue did not appear in Settings header at 60 seconds'
			);

			// Verify immediate urgent issues & escalation without leaking suppressed transient features.
			emit([]);
			await flush();
			emit([bttv, seven]);
			await flush();
			check(
				!document.querySelector('[data-network-header-status]'),
				'Fresh transient issues surfaced in Settings before escalation'
			);
			emit([
				bttv,
				seven,
				{ ...seven, id: '7tv:unavailable', retryable: false },
				{ ...issue, id: 'chat', feature: 'Chat', core: true }
			]);
			await flush();
			const urgentIcon = await waitUntil(
				() => document.querySelector<HTMLElement>('[data-network-header-status]'),
				'Urgent issues did not surface immediately in Settings'
			);
			urgentIcon.focus();
			await waitUntil(
				() =>
					tooltip()?.textContent?.includes('Reconnecting:') &&
					tooltip()?.textContent?.includes('Some features need attention:'),
				'Urgent states were labeled as refreshing'
			);
			check(
				!tooltip()?.textContent?.includes('BTTV emotes'),
				'Suppressed transient issue leaked into urgent Settings tooltip'
			);
			check(
				[...tooltip()!.querySelectorAll('li')].filter((node) => node.textContent === '7TV emotes')
					.length === 1,
				'Mixed severity duplicated a feature'
			);
			check(urgentIcon.querySelector('.text-destructive'), 'Urgent status had no distinct icon');
			await advance(60_000);
			await waitUntil(
				() => tooltip()?.textContent?.includes('BTTV emotes'),
				'Delayed transient issue did not join Settings tooltip at 60 seconds'
			);
			activityButton().focus();
			await waitUntil(() => !tooltip(), 'Moving focus did not close settings tooltip');

			emit([issue]);
			await flush();
			await advance(60_000);
			await waitUntil(
				() => document.querySelector('[data-network-header-status]'),
				'Issue did not surface in Settings header before drawer action checks'
			);
			activityButton().click();
			await flush();
			await waitUntil(
				() => drawer() && animationsSettled(drawer()),
				'App settings did not open the drawer'
			);
			check(
				document.querySelectorAll('[data-network-issues] > li').length === 1,
				'Failure group was duplicated'
			);
			check(
				drawer()!.textContent?.includes('Using saved data'),
				'Cache fallback was not explained'
			);
			await click('Retry now');
			check(native.retries[0] === issue.id, 'Retry targeted the wrong incident');
			await click('Report problem');
			const frozen = appErrors.snapshot().report;
			check(frozen?.error?.message.includes('17'), 'Report lost the selected failure counts');
			emit([]);
			await waitUntil(
				() => !document.querySelector('[data-network-header-status]'),
				'Recovered icon remained visible'
			);
			check(appErrors.snapshot().report?.id === frozen?.id, 'Recovery changed the selected report');
			appErrors.closeReport();
			await waitUntil(() => !drawer(), 'Drawer stayed open after report close');
			await flush();
			activityButton().click();
			await flush();
			await waitUntil(
				() => drawer()?.textContent?.includes('Everything has caught up.'),
				'Healthy drawer button did not work'
			);
			await closeDrawer();
			check(document.activeElement === activityButton(), 'Drawer did not restore focus');
			await click('Advanced');
			const input = document.querySelector<HTMLInputElement>(
				'[id="setting-providers-http_request_timeout_secs"]'
			);
			check(input?.value === '15', 'Saved provider timeout was overwritten');
			input.value = '45';
			input.dispatchEvent(new Event('input', { bubbles: true }));
			input.dispatchEvent(new FocusEvent('blur', { bubbles: true }));
			await waitUntil(
				() => settingsState.value.providers.http_request_timeout_secs === 45,
				'Advanced timeout did not save'
			);
			check(
				settingsState.value.network.request_timeout_secs === 30,
				'Provider override changed the API timeout'
			);
			await closeSettingsOverlay();
			emit([seven, bttv]);
			await flush();
			await advance(60_000);
			await waitUntil(
				() => document.querySelector('[data-network-avatar-status]'),
				'Transient issues did not appear on avatar after Settings closed'
			);
			emit([bttv]);
			await flush();
			await waitUntil(
				() => document.querySelector('[data-network-avatar-status]'),
				'Partial recovery hid remaining issues'
			);
			check(
				native.networkListeners === 1 && native.snapshots === 1,
				'Navigation duplicated native status work'
			);
			emit([]);
			await flush();
			mounted = false;
			await waitUntil(
				() => native.networkListeners === 0,
				'Unmount leaked the status subscription'
			);
			login = true;
			await waitUntil(
				() => native.networkListeners === 1 && native.snapshots === 2,
				'Login status did not subscribe'
			);
			emit([bttv]);
			await flush();
			check(
				!document.querySelector('[data-network-status]'),
				'Standalone login status button surfaced transient issue before 60 seconds'
			);
			await advance(59_000);
			check(
				!document.querySelector('[data-network-status]'),
				'Standalone login status button surfaced transient issue at 59 seconds'
			);
			await advance(1_000);
			const loginButton = await waitUntil(
				() => document.querySelector<HTMLElement>('[data-network-status]'),
				'Standalone login status button did not appear at 60 seconds'
			);
			loginButton.click();
			await waitUntil(
				() => drawer() && animationsSettled(drawer()),
				'Standalone login button did not open the drawer'
			);
			await closeDrawer();
			check(document.activeElement === loginButton, 'Standalone drawer lost its focus return');
			login = false;
			await waitUntil(() => native.networkListeners === 0, 'Login status leaked its subscription');
			mounted = true;
			await waitUntil(
				() => native.networkListeners === 1 && native.snapshots === 3,
				'Remount did not establish exactly one subscription'
			);
			emit([seven, bttv]);
			await flush();
			await advance(60_000);
			const view = params.get('view') ?? 'chat';
			if (view !== 'chat') {
				await openSettingsOverlay();
			}
			if (view === 'drawer') {
				await click('App');
				document.querySelector<HTMLElement>('[data-open-background-activity]')!.click();
				await flush();
				await waitUntil(() => drawer() && animationsSettled(drawer()), 'Final drawer did not open');
			} else {
				const target = await waitUntil(
					() =>
						view === 'chat'
							? avatar()
							: document.querySelector<HTMLElement>('[data-network-header-status]'),
					'Final tooltip trigger was unavailable'
				);
				target.focus();
				await waitUntil(() => tooltip(), 'Final tooltip was unavailable');
			}
			check(
				document.documentElement.scrollWidth <= window.innerWidth,
				'Status UI overflowed the desktop width'
			);
			verdict = 'passed';
			details =
				'Avatar/menu, settings tooltip, shared drawer, recovery, frozen report, subscription cleanup and network settings passed.';
		})().catch((error: unknown) => {
			verdict = 'failed';
			details = error instanceof Error ? (error.stack ?? error.message) : String(error);
		});
	});
</script>

{#if mounted}
	<Layout>
		<p class="p-4 text-sm">Chat remains available while emotes refresh.</p>
	</Layout>
{/if}
{#if login}
	<NetworkStatus />
{/if}
<output data-network-check={verdict} class="sr-only">{details}</output>
