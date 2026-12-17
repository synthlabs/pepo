<script lang="ts">
	import type { ChatSettings, EmoteSettings, Fragment } from '#lib/bindings.ts';
	import type { UsernameActivation } from '#lib/chat/username.ts';
	import { usersStore, type UsersStore } from '#lib/stores/users.svelte.ts';
	import Emote from './+emote.svelte';
	import Username from './username.svelte';

	let {
		fragments,
		provider,
		users = usersStore,
		channelId,
		channelLogin,
		chatSettings,
		emoteSettings,
		onactivate
	}: {
		fragments: Fragment[];
		provider: string;
		users?: UsersStore;
		channelId: string;
		channelLogin: string;
		chatSettings: ChatSettings;
		emoteSettings: EmoteSettings;
		onactivate?: (target: UsernameActivation) => void;
	} = $props();
</script>

{#each fragments as fragment, i (i)}
	{#if 'Text' in fragment && fragment.Text}
		{fragment.Text.text}
	{:else if 'Mention' in fragment && fragment.Mention}
		<Username
			user={users.ref(provider, {
				userId: fragment.Mention.user_id,
				login: fragment.Mention.login,
				displayName: fragment.Mention.display_name
			})}
			originalText={fragment.Mention.text}
			kind="mention"
			{onactivate}
			{channelId}
			{channelLogin}
			settings={chatSettings}
		/>
	{:else if 'Emote' in fragment && fragment.Emote !== undefined && fragment.Emote.emote !== undefined}
		{#if chatSettings.show_emotes}
			<Emote emote={fragment.Emote.emote} sizePx={emoteSettings.inline_emote_px} />
		{:else}
			{fragment.Emote.emote.name}
		{/if}
	{/if}
{/each}
