<script lang="ts">
	import { onMount } from 'svelte';
	import { Toaster } from '$lib/components/ui/sonner/index.ts';
	import { commands } from '$lib/bindings';
	import { checkForAppUpdates } from '$utils/updater';
	import { updateNative } from './native.svelte';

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
					relaunch: () => commands.relaunchAfterUpdate(),
					...options
				}
			);
		};
		updateNative.ready = true;
	});
</script>

<div class="bg-background text-foreground flex h-dvh w-dvw items-center justify-center"></div>

<Toaster {theme} position="bottom-right" />
