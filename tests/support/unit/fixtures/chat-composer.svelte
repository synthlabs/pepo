<script lang="ts">
	import ChatComposer from '#lib/components/chat/chat-composer.svelte';

	interface Props {
		value?: string;
		sendPending?: boolean;
		emotePickerOpen?: boolean;
		hasStatuses?: boolean;
		showHeader?: boolean;
		showLeading?: boolean;
		simpleMode?: boolean;
		onsubmit?: (event: SubmitEvent) => void;
		oninput?: (event: Event) => void;
		onkeydown?: (event: KeyboardEvent) => void;
		ontoggleEmotePicker?: () => void;
	}

	let {
		value = $bindable(''),
		sendPending = false,
		emotePickerOpen = false,
		hasStatuses = false,
		showHeader = false,
		showLeading = false,
		simpleMode = false,
		onsubmit = (e: SubmitEvent) => e.preventDefault(),
		oninput = () => {},
		onkeydown = () => {},
		ontoggleEmotePicker = () => {}
	}: Props = $props();
</script>

<ChatComposer
	bind:value
	placeholder="Send message as yepkawk"
	maxLength={500}
	counterThreshold={400}
	{sendPending}
	{emotePickerOpen}
	mentionAutocompleteEnabled={true}
	mentionPickerVisible={false}
	{hasStatuses}
	{simpleMode}
	{onsubmit}
	{oninput}
	{onkeydown}
	onclick={() => {}}
	onkeyup={() => {}}
	onblur={() => {}}
	{ontoggleEmotePicker}
	header={showHeader ? replyHeader : undefined}
	leading={showLeading ? identityLeading : undefined}
	statuses={hasStatuses ? roomStatuses : undefined}
>
	{#snippet popovers()}
		<div data-test-popover-slot></div>
	{/snippet}
</ChatComposer>

{#snippet replyHeader()}
	<div data-test-reply-header>
		<span>Replying to @toma</span>
		<button type="button" data-test-reply-dismiss>Dismiss</button>
	</div>
{/snippet}

{#snippet identityLeading({ compact }: { compact: boolean })}
	<span data-test-leading data-compact={compact ? 'true' : 'false'}>M</span>
{/snippet}

{#snippet roomStatuses({ density, placement }: { density: string; placement: string })}
	<span data-test-status data-density={density} data-placement={placement}>Slow 30s</span>
{/snippet}
