<script lang="ts">
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import Settings from '@lucide/svelte/icons/settings';
	import NetworkStatusIcon from '#lib/components/network-status-icon.svelte';
	import NotificationsPanel from '#lib/components/notifications/notifications-panel.svelte';
	import ContentOverlay from '#lib/components/overlay/content-overlay.svelte';
	import SettingsPage from '#lib/components/settings/settings-page.svelte';
	import SettingsStatus from '#lib/components/settings/settings-status.svelte';
	import { Button } from '#lib/components/ui/button/index.ts';
	import * as Tooltip from '#lib/components/ui/tooltip/index.ts';
	import type {
		AppOverlayPanel,
		ContentOverlayController
	} from '#lib/overlay/content-overlay.svelte.ts';
	import { chatRoomPathname } from '#lib/sidebar/channels.ts';

	let { controller }: { controller: ContentOverlayController<AppOverlayPanel> } = $props();

	let overlayRef = $state<ReturnType<typeof ContentOverlay<AppOverlayPanel>> | null>(null);

	function resolvePanelSize(panel: AppOverlayPanel): 'full' | 'compact' {
		return panel === 'notifications' ? 'compact' : 'full';
	}

	let isSettings = $derived(controller.panel === 'settings');
	let isNotifications = $derived(controller.panel === 'notifications');
	let title = $derived(isSettings ? 'Settings' : isNotifications ? 'Notifications' : '');
	let closeLabel = $derived(
		isSettings ? 'Close settings' : isNotifications ? 'Close notifications' : undefined
	);
	let size = $derived<'full' | 'compact'>(
		controller.panel ? resolvePanelSize(controller.panel) : 'full'
	);
	let scrim = $derived<'dimmed' | 'transparent'>(isNotifications ? 'transparent' : 'dimmed');

	function openNotificationSettings(returnFocusSelector = '[data-notifications-settings]') {
		const sourceRect = overlayRef?.captureCardRect() ?? null;
		controller.open('settings', {
			sourceRect,
			settingsCategory: 'notifications',
			preserveTrail: true,
			backLabel: 'Back to Settings',
			predecessorReturnFocusSelector: returnFocusSelector
		});
	}

	function openChannel(provider: string, channelLogin: string) {
		const targetPath = resolve(chatRoomPathname({ provider, login: channelLogin }));
		const sameRoute = page.url.pathname === targetPath;
		controller.navigateAfterDismiss(
			() => {
				void goto(targetPath);
			},
			{ sameRoute }
		);
	}
</script>

<ContentOverlay
	bind:this={overlayRef}
	{controller}
	{title}
	{closeLabel}
	{size}
	{resolvePanelSize}
	{scrim}
>
	{#snippet headerExtras()}
		{#if isSettings}
			<SettingsStatus />
			<NetworkStatusIcon />
		{/if}
	{/snippet}

	{#snippet headerActions()}
		{#if isNotifications}
			<Tooltip.Provider delayDuration={0}>
				<Tooltip.Root>
					<Tooltip.Trigger
						onclick={() => openNotificationSettings('[data-notifications-settings]')}
					>
						{#snippet child({ props })}
							<Button
								{...props}
								variant="ghost"
								size="icon"
								class="size-8 shrink-0 [&_svg]:size-4"
								aria-label="Notification settings"
								data-notifications-settings
							>
								<Settings aria-hidden="true" />
							</Button>
						{/snippet}
					</Tooltip.Trigger>
					<Tooltip.Content>Notification settings</Tooltip.Content>
				</Tooltip.Root>
			</Tooltip.Provider>
		{/if}
	{/snippet}

	{#if isSettings}
		<SettingsPage
			overlayController={controller}
			initialCategory={controller.settingsCategory ?? undefined}
		/>
	{:else if isNotifications}
		<NotificationsPanel
			closing={controller.phase === 'closing'}
			initialFilter={controller.notificationsFilter ?? 'all'}
			onfilterchange={(filter) => controller.updateNotificationsFilter(filter)}
			onopenchannel={openChannel}
			onopensettings={(selector) =>
				openNotificationSettings(selector ?? '[data-notifications-empty-settings]')}
		/>
	{/if}
</ContentOverlay>
