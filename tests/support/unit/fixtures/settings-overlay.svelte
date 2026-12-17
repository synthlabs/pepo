<script lang="ts">
	import ContentOverlay from '#lib/components/overlay/content-overlay.svelte';
	import SettingsPage from '#lib/components/settings/settings-page.svelte';
	import type {
		AppOverlayPanel,
		ContentOverlayController
	} from '#lib/overlay/content-overlay.svelte.ts';
	import type { TranslationSession } from '#lib/translation/session.svelte.ts';

	let {
		controller,
		translationSession
	}: {
		controller: ContentOverlayController<AppOverlayPanel>;
		translationSession?: TranslationSession;
	} = $props();
</script>

<ContentOverlay {controller} title="Settings">
	<SettingsPage overlayController={controller} {translationSession} />
</ContentOverlay>
