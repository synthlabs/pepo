<script lang="ts">
	import { onMount, tick } from 'svelte';
	import { PUBLIC_UPDATE_INSTALL_MODE } from '$app/env/public';
	import '../app.css';
	import { commands } from '#lib/bindings.ts';
	import { checkForAppUpdates, type UpdateAction } from '$utils/updater';
	import { Toaster } from '#lib/components/ui/sonner/index.ts';
	import { applyReduceMotionPreference } from '#lib/motion.svelte.ts';
	import { applyThemePreference } from '#lib/settings.ts';
	import ErrorHost from '#lib/components/error-host.svelte';
	import { networkHealth } from '#lib/network/health.ts';
	import { withBackgroundRequest } from '#lib/network/request.ts';
	import { errorDetails } from '$utils/inbound';
	import { appSettings, getNormalizedAppSettings } from '#lib/stores/settings.svelte.ts';
	import { getCurrentWindow } from '@tauri-apps/api/window';
	import isTauri from '#lib/tauri.ts';
	import { appErrors } from '#lib/errors/controller.ts';

	let { children } = $props();
	let normalizedAppSettings = $derived(getNormalizedAppSettings());
	const isMainWindow = !isTauri || getCurrentWindow().label === 'main';

	const updateAction: UpdateAction =
		PUBLIC_UPDATE_INSTALL_MODE === 'package-manager'
			? {
					kind: 'external',
					label: 'Update via package manager',
					url: 'https://aur.archlinux.org/packages/pepo-bin'
				}
			: { kind: 'install' };

	$effect(() => {
		if (!appSettings.ready || typeof document === 'undefined') return;
		if (isTauri) {
			const current = getCurrentWindow();
			if (current.label.startsWith('user-card-')) {
				const theme = normalizedAppSettings.appearance.theme;
				void current.setTheme(theme === 'system' ? null : theme).catch((error) =>
					appErrors.capture(error, {
						source: 'user-card.theme',
						title: 'Could not update window theme'
					})
				);
			}
		}

		const stopTheme = applyThemePreference(normalizedAppSettings.appearance.theme);
		const stopMotion = applyReduceMotionPreference(normalizedAppSettings.appearance.reduce_motion);
		return () => {
			stopTheme();
			stopMotion();
		};
	});

	onMount(() => {
		if (!isMainWindow) return;
		const abort = new AbortController();
		void (async () => {
			try {
				await appSettings.initialized;
			} catch {
				// Already captured by appSettings singleton; fall back to defaults.
			}
			await tick();
			if (abort.signal.aborted) return;
			await checkForAppUpdates('https://github.com/synthlabs/pepo/releases/latest', {
				updateAction,
				relaunch: () => commands.relaunchAfterUpdate(),
				beforeDeferredInstall: () => commands.prepareForUpdateExit(),
				registerDeferredCloseHook: isTauri
					? (onClose) =>
							getCurrentWindow().onCloseRequested(async () => {
								await onClose();
							})
					: undefined,
				withRequest: withBackgroundRequest,
				signal: abort.signal,
				requestTimeoutMs: getNormalizedAppSettings().network.request_timeout_secs * 1000,
				onStatus: ({ error, retryInMs }) =>
					networkHealth.setExternal(
						'external:updates',
						'Update checks',
						error === null ? null : errorDetails(error),
						false,
						{
							retryAt: retryInMs === undefined ? undefined : Date.now() + retryInMs,
							newAttempt: true
						}
					)
			});
		})();
		return () => abort.abort();
	});
</script>

<Toaster theme={normalizedAppSettings.appearance.theme} position="bottom-right" />
<ErrorHost captureNative={isMainWindow} />

<div class="h-full w-full">
	{@render children?.()}
</div>
