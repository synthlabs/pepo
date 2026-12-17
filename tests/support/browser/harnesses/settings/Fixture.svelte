<script lang="ts">
	import Layout from '../../../../../src/routes/app/+layout.svelte';
	import HomeRoute from '../../../../../src/routes/app/+page.svelte';
	import OverlayProbe from './OverlayProbe.svelte';
	import { page } from './native.svelte';
	import { applyReduceMotionPreference } from '#lib/motion.svelte.ts';
	import { applyThemePreference } from '#lib/settings.ts';
	import { getNormalizedAppSettings } from '#lib/stores/settings.svelte.ts';

	const settings = $derived(getNormalizedAppSettings());
	$effect(() => applyThemePreference(settings.appearance.theme));
	$effect(() => applyReduceMotionPreference(settings.appearance.reduce_motion));
</script>

<Layout>
	<OverlayProbe />
	{#if page.url.pathname === '/app'}
		<HomeRoute />
	{:else}
		<div class="p-4" data-chat-fixture>
			Chat navigation fixture
			<input type="text" data-chat-input aria-label="Chat message" />
		</div>
	{/if}
</Layout>
