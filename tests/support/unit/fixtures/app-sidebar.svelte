<script lang="ts">
	import { setContext, untrack } from 'svelte';
	import * as Sidebar from '#lib/components/ui/sidebar/index.ts';
	import AppSidebar from '#lib/components/app-sidebar.svelte';
	import {
		NETWORK_STATUS_CONTEXT,
		type NetworkStatusController
	} from '#lib/network/status.svelte.ts';

	let {
		open = $bindable(true),
		network
	}: {
		open?: boolean;
		network?: NetworkStatusController;
	} = $props();

	const initialNetwork = untrack(() => network);
	if (initialNetwork) {
		setContext(NETWORK_STATUS_CONTEXT, initialNetwork);
	}
</script>

<Sidebar.Provider bind:open>
	<AppSidebar collapsible="icon" />
</Sidebar.Provider>
