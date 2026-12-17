<script lang="ts">
	import { getContext, onDestroy } from 'svelte';
	import {
		CONTENT_OVERLAY_CONTEXT,
		type AppOverlayPanel,
		type ContentOverlayController,
		type ContentOverlayOpenOptions
	} from '#lib/overlay/content-overlay.svelte.ts';
	import { resolveAppDismissFocusTarget } from '#lib/overlay/dismiss-focus.ts';
	import { native } from './native.svelte';

	const controller = getContext<ContentOverlayController<AppOverlayPanel> | undefined>(
		CONTENT_OVERLAY_CONTEXT
	);

	const openOverlay = (panel: AppOverlayPanel, options: ContentOverlayOpenOptions = {}) => {
		controller?.open(panel, {
			resolveReturnFocusEl: () => resolveAppDismissFocusTarget(),
			...options
		});
	};

	native.openOverlay = openOverlay;

	onDestroy(() => {
		if (native.openOverlay === openOverlay) {
			delete native.openOverlay;
		}
	});
</script>
