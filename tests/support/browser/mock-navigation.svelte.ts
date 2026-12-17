import { untrack } from 'svelte';

export function mockNavigation(
	page: { url: URL; state: App.PageState },
	navigate: (value: string) => void
) {
	// Kit replaces nonpersistent state on entry, including a reload over an open panel.
	history.replaceState({}, '');
	window.addEventListener('popstate', (event) => {
		page.state = event.state ?? {};
	});
	return {
		afterNavigate(callback: (navigation: { to: { url: URL } }) => void) {
			$effect(() => {
				const url = page.url;
				untrack(() => callback({ to: { url } }));
			});
		},
		async goto(value: string, options: { shallow?: boolean; state?: App.PageState } = {}) {
			if (!options.shallow) return navigate(value);
			const state = options.state ?? {};
			history.pushState(state, '', value || location.href);
			page.state = state;
		}
	};
}
