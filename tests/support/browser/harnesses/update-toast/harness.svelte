<script lang="ts">
	import { onMount } from 'svelte';
	import { Toaster } from '#lib/components/ui/sonner/index.ts';
	import { commands } from '#lib/bindings.ts';
	import { getCurrentWindow } from '@tauri-apps/api/window';
	import { checkForAppUpdates } from '$utils/updater';
	import RootLayout from '../../../../../src/routes/+layout.svelte';
	import { startupMode, startupRoute, updateNative } from './native.svelte';

	let theme = $state<'dark' | 'light'>('dark');

	onMount(() => {
		updateNative.setTheme = (next: 'dark' | 'light') => {
			theme = next;
			document.documentElement.classList.toggle('dark', next === 'dark');
		};
		updateNative.triggerCheck = async (options: Record<string, unknown> = {}) => {
			updateNative.controller = await checkForAppUpdates(
				'https://github.com/synthlabs/pepo/releases/latest',
				{
					isWindows: false,
					relaunch: async () => {
						await commands.relaunchAfterUpdate();
					},
					beforeDeferredInstall: async () => {
						await commands.prepareForUpdateExit();
					},
					registerDeferredCloseHook: (onClose) =>
						getCurrentWindow().onCloseRequested(async () => {
							await onClose();
						}),
					...options
				}
			);
		};
		updateNative.ready = true;
	});
</script>

{#if startupMode}
	<RootLayout>
		<div
			class="bg-background text-foreground flex h-dvh w-dvw items-center justify-center"
			data-startup-route={startupRoute.pathname}
		>
			{#if startupRoute.pathname === '/'}
				<main data-startup-view="login">Login screen</main>
			{:else if startupRoute.pathname === '/app'}
				<main data-startup-view="app">App home</main>
			{:else}
				<main data-startup-view="chat">Chat room {startupRoute.pathname}</main>
			{/if}
		</div>
	</RootLayout>
{:else}
	<div class="bg-background text-foreground flex h-dvh w-dvw items-center justify-center"></div>

	<Toaster {theme} position="bottom-right" />
{/if}
