<script lang="ts">
	import ContentOverlay from '$lib/components/overlay/content-overlay.svelte';
	import NetworkStatusIcon from '$lib/components/network-status-icon.svelte';
	import SettingsPage from '$lib/components/settings/settings-page.svelte';
	import SettingsSkeleton from '$lib/components/settings/settings-skeleton.svelte';
	import SettingsStatus from '$lib/components/settings/settings-status.svelte';
	import type {
		AppOverlayPanel,
		ContentOverlayController
	} from '$lib/overlay/content-overlay.svelte';

	let { controller }: { controller: ContentOverlayController<AppOverlayPanel> } = $props();

	let title = $derived(controller.panel === 'settings' ? 'Settings' : '');
	let closeLabel = $derived(controller.panel === 'settings' ? 'Close settings' : undefined);
</script>

<ContentOverlay {controller} {title} {closeLabel}>
	{#snippet headerExtras()}
		{#if controller.panel === 'settings'}
			<SettingsStatus />
			<NetworkStatusIcon />
		{/if}
	{/snippet}

	{#snippet skeleton(wide)}
		{#if controller.panel === 'settings'}
			<SettingsSkeleton {wide} />
		{/if}
	{/snippet}

	{#if controller.panel === 'settings'}
		<SettingsPage />
	{/if}
</ContentOverlay>
