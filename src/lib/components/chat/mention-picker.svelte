<script lang="ts">
	import type { MentionSuggestion } from '#lib/bindings.ts';
	import { formatUsername, usernameColor } from '#lib/chat/username.ts';
	import { cn } from '#lib/utils.ts';

	interface Props {
		suggestions: MentionSuggestion[];
		selectedIndex: number;
		visible: boolean;
		showLoginForDifferentDisplayName: boolean;
		onselect: (suggestion: MentionSuggestion) => void;
	}

	let { suggestions, selectedIndex, visible, showLoginForDifferentDisplayName, onselect }: Props =
		$props();

	let itemRefs: HTMLButtonElement[] = $state([]);

	$effect(() => {
		if (visible && itemRefs[selectedIndex]) {
			itemRefs[selectedIndex].scrollIntoView({ block: 'nearest' });
		}
	});
</script>

{#if visible && suggestions.length > 0}
	<div
		id="mention-suggestions"
		data-mention-picker
		role="listbox"
		aria-label="Mention suggestions"
		class="bg-popover absolute right-0 bottom-full left-0 z-50 max-h-48 overflow-y-auto rounded-lg border p-1 shadow-md"
	>
		{#each suggestions as suggestion, i (`${suggestion.user.user_id}:${suggestion.user.login}`)}
			{@const label = formatUsername(
				suggestion.user.display_name,
				suggestion.user.login,
				showLoginForDifferentDisplayName
			)}
			{@const color = usernameColor(suggestion.user.color)}
			<button
				bind:this={itemRefs[i]}
				type="button"
				role="option"
				aria-selected={i === selectedIndex}
				data-mention-option
				data-user-login={suggestion.user.login}
				data-in-channel={suggestion.in_channel}
				class={cn(
					'hover:bg-accent flex w-full cursor-pointer items-center justify-between gap-2 rounded px-2 py-1.5 text-left text-sm',
					i === selectedIndex && 'bg-accent'
				)}
				onmousedown={(event) => event.preventDefault()}
				onclick={() => onselect(suggestion)}
			>
				<span class="min-w-0 truncate font-medium" style:color>{label}</span>
				{#if !suggestion.in_channel}
					<span class="text-muted-foreground shrink-0 text-xs" data-mention-other-chat>
						Other chat
					</span>
				{/if}
			</button>
		{/each}
	</div>
{/if}
