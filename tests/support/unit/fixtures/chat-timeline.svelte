<script lang="ts">
	import type { ComponentProps } from 'svelte';
	import type { ChatSettings, FeedFrame } from '#lib/bindings.ts';
	import { DEFAULT_APP_SETTINGS } from '#lib/settings.ts';
	import ChatTimeline from '#lib/components/chat/chat-timeline.svelte';

	let props: Omit<ComponentProps<typeof ChatTimeline>, 'chatSettings'> & {
		chatSettings?: ChatSettings;
	} = $props();
	let chatSettings = $state(structuredClone(DEFAULT_APP_SETTINGS.chat));
	let timeline = $state<ChatTimeline>();

	export function applyFrame(frame: FeedFrame) {
		timeline?.applyFrame(frame);
	}

	export function clear() {
		timeline?.clear();
	}

	export function updateSettings(patch: Partial<ChatSettings>) {
		chatSettings = { ...chatSettings, ...patch };
	}
</script>

<ChatTimeline bind:this={timeline} {...props} {chatSettings} />
