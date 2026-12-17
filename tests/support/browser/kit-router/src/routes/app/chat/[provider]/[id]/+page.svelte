<script lang="ts">
	import { resolve } from '$app/paths';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { onMount, untrack } from 'svelte';
	import { bindOverlayHistory } from '#lib/overlay/bind-history.svelte.ts';
	import { ContentOverlayController } from '#lib/overlay/content-overlay.svelte.ts';

	const overlay = new ContentOverlayController();
	bindOverlayHistory(overlay);

	// The router fixture has no animated card to signal the end of each transition.
	$effect(() => {
		if (overlay.phase === 'opening') untrack(() => overlay.markOpen());
		else if (overlay.phase === 'closing') untrack(() => overlay.finishClose());
	});

	let ready = $state(false);
	onMount(() => {
		ready = true;
	});

	function switchChannel(id: string) {
		const target = resolve('/app/chat/[provider]/[id]', { provider: 'twitch', id });
		overlay.navigateAfterDismiss(() => void goto(target), {
			sameRoute: page.url.pathname === target,
			immediate: true
		});
	}
</script>

{#if ready}
	<p data-testid="room">{page.params.id}</p>
	<p data-testid="panel">{overlay.trail.length ? overlay.panel : 'closed'}</p>
	<p data-testid="marker">{page.state.pepoOverlayHistory?.token ?? 'none'}</p>
	<button onclick={() => overlay.open('settings')}>Settings</button>
	<button onclick={() => overlay.open('notifications', { preserveTrail: true })}>
		Notifications
	</button>
	<button
		onclick={() => {
			overlay.goBack();
			overlay.goBack();
		}}
	>
		Rapid Back
	</button>
	<button onclick={() => overlay.close({ immediate: true })}>Dismiss</button>
	<button onclick={() => switchChannel('maya')}>Maya</button>
	<button onclick={() => switchChannel('luna')}>Luna</button>
{/if}
