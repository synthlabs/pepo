<script lang="ts">
	import { resolve } from '$app/paths';
	import type { SessionGoLiveNotification } from '#lib/bindings.ts';
	import * as Avatar from '#lib/components/ui/avatar/index.ts';
	import { channelStatus, chatRoomPathname } from '#lib/sidebar/channels.ts';
	import { channelCache } from '#lib/stores/channel-cache.svelte.ts';
	import { cn } from '#lib/utils.ts';

	interface Props {
		item: SessionGoLiveNotification;
		unread: boolean;
		onopenchannel: (provider: string, channelLogin: string) => void;
	}

	let { item, unread, onopenchannel }: Props = $props();

	let liveStatus = $derived(
		channelStatus(channelCache.obj, { provider: item.provider, login: item.channel_login })
	);
	let displayName = $derived(
		item.channel_display_name.trim() || liveStatus?.display_name?.trim() || item.channel_login
	);
	let avatarUrl = $derived(liveStatus?.profile_image_url || item.profile_image_url || undefined);

	function handleRowClick(event: MouseEvent) {
		const target = event.target;
		if (target instanceof Element && target.closest('a, button')) {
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
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
<article
	data-notification-row="go_live"
	data-notification-sequence={item.sequence}
	data-notification-unread={unread ? 'true' : undefined}
	class={cn(
		'flex cursor-pointer items-start gap-2.5 px-3 py-2.5 transition-colors duration-150',
		unread ? 'bg-content-mention hover:bg-content-mention/85' : 'hover:bg-accent/50'
	)}
	onclick={handleRowClick}
>
	<div class="relative mt-0.5 shrink-0">
		<Avatar.Root class="size-8">
			<Avatar.Image src={avatarUrl} alt={displayName} />
			<Avatar.Fallback class="text-xs">{displayName}</Avatar.Fallback>
		</Avatar.Root>
		<span
			class={cn(
				'bg-primary absolute -top-0.5 -right-0.5 size-2 rounded-full ring-2',
				unread ? 'ring-content-mention' : 'ring-background'
			)}
			aria-hidden="true"
		></span>
	</div>
	<div class="min-w-0 flex-1">
		<div class="flex min-w-0 items-center justify-between gap-2">
			<div class="flex min-w-0 items-baseline gap-1.5">
				<a
					href={resolve(chatRoomPathname({ provider: item.provider, login: item.channel_login }))}
					data-notification-channel-link
					class="text-foreground hover:text-primary focus-visible:ring-ring truncate rounded-sm text-sm font-semibold transition-colors outline-none focus-visible:ring-2 focus-visible:ring-offset-1"
					onclick={handleChannelLinkClick}
				>
					{displayName}
				</a>
				<span
					class={cn('shrink-0 text-xs', unread ? 'text-foreground/75' : 'text-muted-foreground')}
				>
					went live
				</span>
			</div>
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
		{#if item.title.trim()}
			<p class="text-foreground/90 mt-0.5 line-clamp-2 text-xs leading-4.5">
				{item.title}
			</p>
		{/if}
		{#if item.game_name.trim()}
			<p class="mt-0.5 truncate text-xs leading-4 font-medium text-violet-700 dark:text-violet-300">
				{item.game_name}
			</p>
		{/if}
	</div>
</article>
