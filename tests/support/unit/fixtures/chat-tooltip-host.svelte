<script lang="ts">
	import { untrack } from 'svelte';
	import type { BadgeRef, Emote } from '#lib/bindings.ts';
	import * as Tooltip from '#lib/components/ui/tooltip/index.ts';
	import ChatTooltipHost from '#lib/components/chat/chat-tooltip-host.svelte';
	import Badge from '#lib/components/chat/+badge.svelte';
	import EmoteView from '#lib/components/chat/+emote.svelte';
	import EmotePicker from '#lib/components/chat/+emote-picker.svelte';

	interface Props {
		badges?: BadgeRef[];
		emotes?: Emote[];
		pickerEmotes?: Emote[];
		pickerVisible?: boolean;
		delayDuration?: number;
		skipDelayDuration?: number;
		onPickerSelect?: (emote: Emote) => void;
	}

	let {
		badges = [],
		emotes = [],
		pickerEmotes = [],
		pickerVisible = false,
		delayDuration = 200,
		skipDelayDuration = 300,
		onPickerSelect = () => {}
	}: Props = $props();

	let currentBadges = $state(untrack(() => badges));
	let currentEmotes = $state(untrack(() => emotes));
	let currentPickerVisible = $state(untrack(() => pickerVisible));

	export function setBadges(next: BadgeRef[]) {
		currentBadges = next;
	}

	export function setEmotes(next: Emote[]) {
		currentEmotes = next;
	}

	export function setPickerVisible(next: boolean) {
		currentPickerVisible = next;
	}
</script>

<Tooltip.Provider {delayDuration} {skipDelayDuration}>
	<ChatTooltipHost {delayDuration} {skipDelayDuration}>
		<div data-chat-timeline>
			{#each currentBadges as badge, i (`${badge.set_id}:${badge.id}:${i}`)}
				<Badge badge_ref={badge} />
			{/each}
			{#each currentEmotes as emote, i (`${emote.provider}:${emote.id}:${i}`)}
				<EmoteView {emote} />
			{/each}
		</div>
		<EmotePicker
			emotes={pickerEmotes}
			selectedIndex={0}
			onselect={onPickerSelect}
			visible={currentPickerVisible}
		/>
	</ChatTooltipHost>
</Tooltip.Provider>
