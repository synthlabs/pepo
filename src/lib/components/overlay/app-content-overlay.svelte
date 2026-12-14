<script lang="ts">
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import Settings from '@lucide/svelte/icons/settings';
	import NetworkStatusIcon from '$lib/components/network-status-icon.svelte';
	import NotificationsPanel from '$lib/components/notifications/notifications-panel.svelte';
	import NotificationsSkeleton from '$lib/components/notifications/notifications-skeleton.svelte';
	import ContentOverlay from '$lib/components/overlay/content-overlay.svelte';
	import SettingsPage from '$lib/components/settings/settings-page.svelte';
	import SettingsSkeleton from '$lib/components/settings/settings-skeleton.svelte';
	import SettingsStatus from '$lib/components/settings/settings-status.svelte';
	import { Button } from '$lib/components/ui/button';
	import * as Tooltip from '$lib/components/ui/tooltip';
	import type {
		AppOverlayPanel,
		ContentOverlayController
	} from '$lib/overlay/content-overlay.svelte';
	import { chatRoomPath } from '$lib/sidebar/channels';

	let { controller }: { controller: ContentOverlayController<AppOverlayPanel> } = $props();

	let overlayRef = $state<ReturnType<typeof ContentOverlay<AppOverlayPanel>> | null>(null);

	let isSettings = $derived(controller.panel === 'settings');
	let isNotifications = $derived(controller.panel === 'notifications');
	let title = $derived(isSettings ? 'Settings' : isNotifications ? 'Notifications' : '');
	let closeLabel = $derived(
		isSettings ? 'Close settings' : isNotifications ? 'Close notifications' : undefined
	);
	let size = $derived<'full' | 'compact'>(isNotifications ? 'compact' : 'full');
	let scrim = $derived<'dimmed' | 'transparent'>(isNotifications ? 'transparent' : 'dimmed');

	function openNotificationSettings() {
		const sourceRect = overlayRef?.captureCardRect() ?? null;
		controller.open('settings', {
			sourceRect,
			settingsCategory: 'notifications'
		});
	}

	function openChannel(provider: string, channelLogin: string) {
		controller.close({ restoreFocus: false });
		void goto(resolve(chatRoomPath({ provider, login: channelLogin })));
	}
</script>

<ContentOverlay bind:this={overlayRef} {controller} {title} {closeLabel} {size} {scrim}>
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
					<Tooltip.Trigger onclick={openNotificationSettings}>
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

	{#snippet skeleton(wide)}
		{#if isSettings}
			<SettingsSkeleton {wide} />
		{:else if isNotifications}
			<NotificationsSkeleton />
		{/if}
	{/snippet}

	{#if isSettings}
		<SettingsPage initialCategory={controller.settingsCategory ?? undefined} />
	{:else if isNotifications}
		<NotificationsPanel
			closing={controller.phase === 'closing'}
			onopenchannel={openChannel}
			onopensettings={openNotificationSettings}
		/>
	{/if}
</ContentOverlay>
