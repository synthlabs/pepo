<script lang="ts">
	import { setContext } from 'svelte';
	import * as Sidebar from '#lib/components/ui/sidebar/index.ts';
	import AppSidebar from '#lib/components/app-sidebar.svelte';
	import ChannelHeader from '#lib/components/chat/channel-header.svelte';
	import { NETWORK_STATUS_CONTEXT, NetworkStatusController } from '#lib/network/status.svelte.ts';
	import { sidebarNative } from './native.svelte';

	const network = new NetworkStatusController();
	const originalShow = network.show.bind(network);
	network.show = (opener: HTMLElement) => {
		sidebarNative.networkOpens += 1;
		originalShow(opener);
	};
	setContext(NETWORK_STATUS_CONTEXT, network);
	sidebarNative.network = network;

	let {
		open = $bindable(true),
		language = 'English',
		tags = true,
		long = false
	}: {
		open?: boolean;
		language?: string | null;
		tags?: boolean;
		long?: boolean;
	} = $props();

	const header = $derived({
		channelName: 'Maya',
		isPartner: true,
		state: 'live' as const,
		title: long ? 'A very long stream title 🦊 '.repeat(20) : 'Original stream title 🦊',
		category: 'Terraria',
		language,
		tags: tags
			? ['Hair', 'DropsEnabled', 'AnExceptionallyLongTagThatShouldRemainFullyReadable']
			: [],
		viewerCount: 4646,
		startedAt: new Date(Date.now() - 10065000).toISOString()
	});
</script>

<Sidebar.Provider bind:open class="h-dvh min-h-0 overflow-hidden">
	<AppSidebar collapsible="icon" />
	<main class="flex h-full min-w-0 flex-1 flex-col overflow-hidden">
		<header
			class="flex h-12 min-w-0 shrink-0 items-center overflow-hidden border-b"
			data-preview-header
		>
			<Sidebar.Trigger class="mx-2 shrink-0 md:hidden" data-mobile-opener />
			<ChannelHeader {header} />
		</header>
	</main>
</Sidebar.Provider>
