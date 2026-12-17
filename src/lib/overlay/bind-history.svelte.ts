import { afterNavigate, goto } from '$app/navigation';
import { page } from '$app/state';
import { onDestroy, untrack } from 'svelte';
import type { ContentOverlayController } from './content-overlay.svelte.ts';
import { OverlayHistoryBridge, readOverlayHistoryToken } from './history.ts';

export function bindOverlayHistory(controller: ContentOverlayController): void {
	const history = new OverlayHistoryBridge({
		adapter: {
			async push(state) {
				// eslint-disable-next-line svelte/no-navigation-without-resolve -- Keep the browser’s already resolved URL, including query and hash.
				await goto(window.location.href, { shallow: true, state: { ...page.state, ...state } });
				return readOverlayHistoryToken(page.state) === readOverlayHistoryToken(state);
			},
			back: () => window.history.back()
		},
		onBack: () => controller.stepBack()
	});
	controller.attachHistory(history);
	let pathname = untrack(() => page.url.pathname);
	afterNavigate(({ to }) => {
		if (to && to.url.pathname !== pathname) {
			pathname = to.url.pathname;
			controller.handleRouteChange();
			history.observe(page.state);
		}
	});

	// Kit updates page.state directly on shallow Back and Forward.
	$effect(() => {
		const state = page.state;
		if (page.url.pathname === pathname) untrack(() => history.observe(state));
	});

	onDestroy(() => {
		controller.detachHistory(history);
		history.dispose();
	});
}
