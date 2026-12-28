<script lang="ts">
	import type { ChatHistoryPage, ChatSettings, FeedFrame, HistoryCursor } from '#lib/bindings.ts';
	import ChatTimeline from '#lib/components/chat/chat-timeline.svelte';
	import ChatTooltipHost from '#lib/components/chat/chat-tooltip-host.svelte';
	import * as Tooltip from '#lib/components/ui/tooltip/index.ts';
	import { DEFAULT_APP_SETTINGS } from '#lib/settings.ts';
	import { createLocalUsersStore } from '#lib/stores/users.svelte.ts';

	let {
		virtualize,
		onLoadOlder,
		historyPageSize = 50,
		historyTriggerPx = 220
	}: {
		virtualize: boolean;
		onLoadOlder: (cursor: HistoryCursor, limit: number) => Promise<ChatHistoryPage>;
		historyPageSize?: number;
		historyTriggerPx?: number;
	} = $props();

	let chatSettings = $state<ChatSettings>({
		...structuredClone(DEFAULT_APP_SETTINGS.chat),
		batch_live_messages: false,
		message_limit: 120,
		message_gc_interval_ms: 10,
		show_timestamps: true,
		show_badges: false,
		alternate_backgrounds: true,
		show_history_divider: true,
		history_persistence_enabled: true
	});
	const emoteSettings = structuredClone(DEFAULT_APP_SETTINGS.emotes);
	const users = createLocalUsersStore().store;
	let timeline = $state<ChatTimeline>();

	export function applyFrame(frame: FeedFrame): void {
		timeline?.applyFrame(frame);
	}

	export function updateSettings(patch: Partial<ChatSettings>): void {
		chatSettings = { ...chatSettings, ...patch };
	}
</script>

<Tooltip.Provider delayDuration={200}>
	<ChatTooltipHost delayDuration={200}>
		<div class="bg-background text-foreground relative h-screen w-full overflow-hidden">
			<ChatTimeline
				bind:this={timeline}
				provider="twitch"
				{users}
				{chatSettings}
				{emoteSettings}
				translationLayout="language_tag"
				showBadges={false}
				{virtualize}
				{onLoadOlder}
				{historyPageSize}
				{historyTriggerPx}
			/>
		</div>
	</ChatTooltipHost>
</Tooltip.Provider>
