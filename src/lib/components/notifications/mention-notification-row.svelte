<script lang="ts">
	import { resolve } from '$app/paths';
	import type { ChatSettings, EmoteSettings, SessionMentionNotification } from '#lib/bindings.ts';
	import type { UsernameActivation } from '#lib/chat/username.ts';
	import Badges from '#lib/components/chat/+badges.svelte';
	import MessageFragments from '#lib/components/chat/message-fragments.svelte';
	import Username from '#lib/components/chat/username.svelte';
	import { chatRoomPathname } from '#lib/sidebar/channels.ts';
	import { usersStore, type UsersStore } from '#lib/stores/users.svelte.ts';
	import { cn } from '#lib/utils.ts';

	interface Props {
		item: SessionMentionNotification;
		unread: boolean;
		chatSettings: ChatSettings;
		emoteSettings: EmoteSettings;
		users?: UsersStore;
		onopenchannel: (provider: string, channelLogin: string) => void;
		onactivateuser: (provider: string, target: UsernameActivation) => void;
	}

	let {
		item,
		unread,
		chatSettings,
		emoteSettings,
		users = usersStore,
		onopenchannel,
		onactivateuser
	}: Props = $props();

	let channelName = $derived(item.channel_display_name.trim() || item.channel_login);
	let author = $derived(
		users.ref(item.provider, {
			userId: item.sender_id,
			login: item.sender_login,
			displayName: item.sender_name,
			color: item.sender_color
		})
	);
	let compactEmoteSettings = $derived<EmoteSettings>({
		...emoteSettings,
		inline_emote_px: Math.min(emoteSettings.inline_emote_px, 24)
	});

	function handleRowClick(event: MouseEvent) {
		const target = event.target;
		if (target instanceof Element && target.closest('a, button, [data-chat-username]')) {
			return;
		}
		if (typeof window !== 'undefined' && window.getSelection()?.toString()) {
			return;
		}
		onopenchannel(item.provider, item.channel_login);
	}

	function handleChannelLinkClick(event: MouseEvent) {
		if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey || event.button !== 0) {
			return;
		}
		event.preventDefault();
		onopenchannel(item.provider, item.channel_login);
	}

	function handleUserActivate(target: UsernameActivation) {
		onactivateuser(item.provider, target);
	}
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
<article
	data-notification-row="mention"
	data-notification-sequence={item.sequence}
	data-notification-unread={unread ? 'true' : undefined}
	class={cn(
		'cursor-pointer px-3 py-2.5 transition-colors duration-150',
		unread ? 'bg-content-mention hover:bg-content-mention/85' : 'hover:bg-accent/50'
	)}
	onclick={handleRowClick}
>
	<div class="mb-1 flex min-w-0 items-center justify-between gap-2">
		<a
			href={resolve(chatRoomPathname({ provider: item.provider, login: item.channel_login }))}
			data-notification-channel-link
			class={cn(
				'hover:text-foreground focus-visible:ring-ring min-w-0 truncate rounded-sm text-xs font-medium transition-colors outline-none focus-visible:ring-2 focus-visible:ring-offset-1',
				unread ? 'text-foreground/75' : 'text-muted-foreground'
			)}
			onclick={handleChannelLinkClick}
		>
			#{channelName}
		</a>
		<div class="flex shrink-0 items-center gap-1.5">
			{#if item.formatted_time}
				<time
					datetime={item.timestamp}
					title={item.timestamp}
					class={cn(
						'text-xs leading-4 tabular-nums',
						unread ? 'text-foreground/75' : 'text-muted-foreground'
					)}
				>
					{item.formatted_time}
				</time>
			{/if}
			{#if unread}
				<span
					class="bg-primary size-1.5 shrink-0 rounded-full"
					aria-label="Unread"
					data-notification-unread-dot
				></span>
			{/if}
		</div>
	</div>
	<div class="min-w-0 text-sm leading-5 text-wrap wrap-anywhere">
		{#if chatSettings.show_badges && item.badges.length > 0}
			<Badges badges={item.badges} sizePx={18} />
			<span aria-hidden="true"> </span>
		{/if}
		<span class="whitespace-nowrap">
			<Username
				user={author}
				kind="author"
				onactivate={handleUserActivate}
				channelId={item.channel_id}
				channelLogin={item.channel_login}
				settings={chatSettings}
			/>:&#32;
		</span>
		<MessageFragments
			fragments={item.fragments}
			provider={item.provider}
			{users}
			channelId={item.channel_id}
			channelLogin={item.channel_login}
			{chatSettings}
			emoteSettings={compactEmoteSettings}
			onactivate={handleUserActivate}
		/>
	</div>
</article>
