<script lang="ts">
	import { setContext, untrack } from 'svelte';
	import * as Sidebar from '#lib/components/ui/sidebar/index.ts';
	import NavUser from '#lib/components/nav-user.svelte';
	import type { AuthPhase } from '#lib/bindings.ts';
	import {
		CONTENT_OVERLAY_CONTEXT,
		type AppOverlayPanel,
		type ContentOverlayController
	} from '#lib/overlay/content-overlay.svelte.ts';

	let {
		inChat = false,
		authPhase = 'authorized',
		contentOverlay,
		onlogout = () => {}
	}: {
		inChat?: boolean;
		authPhase?: AuthPhase;
		contentOverlay?: ContentOverlayController<AppOverlayPanel>;
		onlogout?: () => void;
	} = $props();

	const initialOverlay = untrack(() => contentOverlay);
	if (initialOverlay) {
		setContext(CONTENT_OVERLAY_CONTEXT, initialOverlay);
	}
</script>

<Sidebar.Provider open={true}>
	<button type="button" data-external-control>External control</button>
	<NavUser
		accounts={[{ id: '1', login: 'jerod', avatar: '' }]}
		activeAccountId="1"
		{authPhase}
		{onlogout}
	/>
	<main data-app-main tabindex="-1">
		{#if inChat}
			<input type="text" data-chat-input aria-label="Chat message" />
		{:else}
			<div data-home-content>Home</div>
		{/if}
	</main>
</Sidebar.Provider>
