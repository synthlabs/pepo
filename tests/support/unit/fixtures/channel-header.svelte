<script lang="ts">
	import ChannelHeader from '#lib/components/chat/channel-header.svelte';
	import type { ChannelHeader as Header } from '#lib/chat/channel-header.ts';

	let { header, nextHeader = null }: { header: Header | null; nextHeader?: Header | null } =
		$props();
</script>

<ChannelHeader {header} />
<button type="button" data-switch-channel onclick={() => (header = nextHeader)}>
	Switch channel
</button>
