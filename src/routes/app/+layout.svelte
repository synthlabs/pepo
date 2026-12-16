<script lang="ts">
	import { onDestroy, onMount, setContext, untrack } from 'svelte';
	import { listen } from '@tauri-apps/api/event';
	import isTauri from '$lib/tauri';
	import {
		bindDesktopNotificationNavigation,
		takePendingNotificationChannel
	} from '$lib/stores/notifications.svelte';
	import { bindNotificationSoundFallback } from '$lib/notifications/sound';
	import { TranslationSession, TRANSLATION_CONTEXT } from '$lib/translation/session.svelte';
	import TranslationConfirmation from '$lib/components/settings/translation-confirmation.svelte';
	import * as Sidebar from '$lib/components/ui/sidebar/index.ts';
	import AppSidebar from '$lib/components/app-sidebar.svelte';
	import { page } from '$app/state';
	import ChannelHeader from '$lib/components/chat/channel-header.svelte';
	import { goto, pushState } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { hasUsableAuth } from '$lib/auth';
	import { prefersReducedMotion } from '$lib/motion.svelte';
	import {
		CANVAS_FADE_DURATION_MS,
		consumeLoginHandoff,
		SIDEBAR_ENTER_DURATION_MS,
		SIDEBAR_ENTER_EASING
	} from '$lib/auth-transition';
	import { authState } from '$lib/stores/auth.svelte';
	import { channelCache } from '$lib/stores/channel-cache.svelte';
	import { getNormalizedAppSettings, settingsState } from '$lib/stores/settings.svelte';
	import AppContentOverlay from '$lib/components/overlay/app-content-overlay.svelte';
	import {
		CONTENT_OVERLAY_CONTEXT,
		ContentOverlayController,
		type AppOverlayPanel
	} from '$lib/overlay/content-overlay.svelte';
	import { createOverlayHistoryBridge } from '$lib/overlay/history';
	import NetworkStatus from '$lib/components/network-status.svelte';
	import { NETWORK_STATUS_CONTEXT, NetworkStatusController } from '$lib/network/status.svelte';
	import { InternalRoot } from '$internal';
	import { channelHeader } from '$lib/chat/channel-header';
	import { channelStatus, chatRoomPath, routeChannel } from '$lib/sidebar/channels';

	let { children } = $props();
	let normalizedAppSettings = $derived(getNormalizedAppSettings());
	const translation = setContext(TRANSLATION_CONTEXT, new TranslationSession());
	const network = setContext(NETWORK_STATUS_CONTEXT, new NetworkStatusController());
	const contentOverlay = setContext(
		CONTENT_OVERLAY_CONTEXT,
		new ContentOverlayController<AppOverlayPanel>()
	);
	$effect(() => {
		const ready = settingsState.ready;
		const enabled = normalizedAppSettings.translation.enabled;
		untrack(() => translation.start(ready, enabled));
	});
	onDestroy(() => {
		void translation.dispose();
	});

	$effect(() => {
		if (authState.ready && !hasUsableAuth(authState.obj)) {
			goto(resolve('/'));
		}
	});

	let activeRoom = $derived(routeChannel(page.url.pathname));
	let header = $derived(
		channelHeader(activeRoom?.login, channelStatus(channelCache.obj, activeRoom))
	);
	let showHeader = $derived(header !== null);
	let shellEl = $state<HTMLDivElement | null>(null);
	let headerEl = $state<HTMLElement | null>(null);
	let previousPathname = untrack(() => page.url.pathname);

	$effect(() => {
		const pathname = page.url.pathname;
		if (pathname !== previousPathname) {
			previousPathname = pathname;
			untrack(() => contentOverlay.handleRouteChange());
		}
	});

	onMount(() => {
		const overlayHistory = createOverlayHistoryBridge({
			pushState,
			onBack: () => contentOverlay.stepBack()
		});
		contentOverlay.attachHistory(overlayHistory);
		return () => {
			contentOverlay.detachHistory(overlayHistory);
			overlayHistory.dispose();
		};
	});

	onMount(() => {
		if (!isTauri) return;
		const stopNavigation = bindDesktopNotificationNavigation({
			listen: (event, handler) => listen(event, () => handler()),
			takePending: takePendingNotificationChannel,
			openChannel: (target) => {
				const targetPath = resolve(
					chatRoomPath({ provider: target.provider, login: target.channel_login })
				);
				const sameRoute = page.url.pathname === targetPath;
				contentOverlay.navigateAfterDismiss(
					() => {
						void goto(targetPath);
					},
					{ sameRoute }
				);
			}
		});
		const stopSound = bindNotificationSoundFallback({
			listen: (event, handler) => listen(event, () => handler())
		});
		return () => {
			stopNavigation();
			stopSound();
		};
	});

	onMount(() => {
		const handoff = consumeLoginHandoff('shell');
		if (!handoff) return;
		if (prefersReducedMotion()) return;

		const animations: Animation[] = [];
		const sidebarPanel = document.querySelector<HTMLElement>('[data-sidebar="panel"]');
		if (sidebarPanel) {
			animations.push(
				sidebarPanel.animate([{ transform: 'translateX(-100%)' }, { transform: 'translateX(0)' }], {
					duration: SIDEBAR_ENTER_DURATION_MS,
					easing: SIDEBAR_ENTER_EASING
				})
			);
		}
		if (headerEl) {
			animations.push(
				headerEl.animate(
					[
						{ transform: 'translateY(-100%)', opacity: 0 },
						{ transform: 'translateY(0)', opacity: 1 }
					],
					{
						duration: 380,
						delay: 80,
						fill: 'backwards',
						easing: SIDEBAR_ENTER_EASING
					}
				)
			);
		}
		if (shellEl) {
			const rootStyle = getComputedStyle(document.documentElement);
			const toHsl = (raw: string) => {
				const parts = raw.trim().split(/\s+/);
				return parts.length === 3 ? `hsl(${parts[0]}, ${parts[1]}, ${parts[2]})` : '';
			};
			const fromBg = toHsl(rootStyle.getPropertyValue('--sidebar-background'));
			const toBg = toHsl(rootStyle.getPropertyValue('--background'));
			if (fromBg && toBg) {
				animations.push(
					shellEl.animate([{ backgroundColor: fromBg }, { backgroundColor: toBg }], {
						duration: CANVAS_FADE_DURATION_MS,
						easing: SIDEBAR_ENTER_EASING
					})
				);
			}
		}

		return () => {
			for (const animation of animations) {
				animation.cancel();
			}
		};
	});
</script>

<Sidebar.Provider bind:ref={shellEl} class="h-dvh min-h-0 overflow-hidden">
	<AppSidebar collapsible="icon"></AppSidebar>
	<main
		data-app-main
		tabindex="-1"
		class="flex h-full min-h-0 w-full max-w-full min-w-0 flex-col flex-nowrap overflow-hidden outline-hidden"
	>
		{#if showHeader}
			<header
				bind:this={headerEl}
				class="flex h-12 min-w-0 shrink-0 items-center overflow-hidden border-b"
			>
				<Sidebar.Trigger class="mx-2 shrink-0 md:hidden" />
				<ChannelHeader {header} />
			</header>
		{:else}
			<Sidebar.Trigger class="fixed top-2 left-2 z-20 md:hidden" />
		{/if}
		<div class="relative flex min-h-0 w-full grow overflow-hidden" data-app-content-area>
			{#key activeRoom && chatRoomPath(activeRoom)}
				{@render children?.()}
			{/key}
			<AppContentOverlay controller={contentOverlay} />
		</div>
	</main>
	<NetworkStatus controller={network} showButton={false} />
	<InternalRoot />
	<TranslationConfirmation session={translation} />
</Sidebar.Provider>
