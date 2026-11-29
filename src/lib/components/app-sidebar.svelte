<script lang="ts">
	import { getContext, type ComponentProps } from 'svelte';
	import { page } from '$app/state';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import * as Sidebar from '$lib/components/ui/sidebar/index.ts';
	import * as Avatar from '$lib/components/ui/avatar/index.ts';
	import { Button } from '$lib/components/ui/button/index.ts';
	import NavUser from '$lib/components/nav-user.svelte';
	import SidebarControls from '$lib/components/sidebar-controls.svelte';
	import { Separator } from '$lib/components/ui/separator/index.ts';
	import { commands, type AuthPhase, type ChannelStatus } from '$lib/bindings.ts';
	import { NETWORK_STATUS_CONTEXT, type NetworkStatusController } from '$lib/network/status.svelte';
	import {
		getActiveExtraChannel,
		getFollowedChannels,
		getFollowingSectionState,
		normalizeChannelLogin,
		routeChannelLogin
	} from '$lib/sidebar/channels';
	import { authState } from '$lib/stores/auth.svelte';
	import { channelCache } from '$lib/stores/channel-cache.svelte';
	import Logger from '$utils/log';
	import Users from '@lucide/svelte/icons/users';

	const LOADING_SKELETON_ROWS = [0, 1, 2, 3];
	const network = getContext<NetworkStatusController | undefined>(NETWORK_STATUS_CONTEXT);

	let search = $state('');
	let followed_channels = $derived(getFollowedChannels(channelCache.obj));
	let filtered_channels = $derived(getFollowedChannels(channelCache.obj, search));
	let current_channel = $derived(routeChannelLogin(page.url.pathname));
	let extra_channel = $derived(getActiveExtraChannel(channelCache.obj, current_channel));
	let following_state = $derived(
		getFollowingSectionState({
			ready: channelCache.ready,
			loadState: channelCache.obj.load_state,
			followedCount: followed_channels.length,
			filteredCount: filtered_channels.length
		})
	);

	function joinChannel(login: string) {
		const normalized = normalizeChannelLogin(login);
		if (!normalized) return;
		void goto(resolve(`/app/chat/${normalized}`));
	}

	let accounts = $derived(
		authState.obj.token
			? [
					{
						id: authState.obj.token.user_id || authState.obj.token.login,
						login: authState.obj.token.login,
						avatar: authState.obj.token.profile_image_url ?? ''
					}
				]
			: []
	);
	let activeAccountId = $derived(accounts[0]?.id ?? null);
	let authPhase: AuthPhase = $derived(authState.obj.phase);

	async function logout() {
		let result = await commands.logout();
		if (result.status == 'ok') {
			goto(resolve('/'));
		} else {
			Logger.error('logout failed', result.error);
		}
	}

	let {
		ref = $bindable(null),
		collapsible = 'icon',
		...restProps
	}: ComponentProps<typeof Sidebar.Root> = $props();
</script>

{#snippet channelItem(channel: ChannelStatus)}
	{@const displayName = channel.display_name || channel.login}
	<Sidebar.MenuItem isActive={current_channel === channel.login}>
		<Sidebar.MenuButton size="lg" class="p-2">
			{#snippet child({ props })}
				<a href={resolve(`/app/chat/${channel.login}`)} {...props}>
					<div class="relative">
						<Avatar.Root class="size-8">
							<Avatar.Image src={channel.profile_image_url || undefined} alt={displayName} />
							<Avatar.Fallback>{displayName}</Avatar.Fallback>
						</Avatar.Root>
						{#if channel.is_live}
							<span
								class="bg-primary ring-sidebar absolute -top-0.5 -right-0.5 size-2 rounded-full ring-2"
							></span>
						{/if}
					</div>
					<div class="min-w-0 flex-1 group-data-[collapsible=icon]:hidden">
						<span>{displayName}</span>
						{#if channel.stream}
							<span class="text-muted-foreground block truncate text-xs">
								{channel.stream.title}
							</span>
						{/if}
					</div>
					{#if channel.stream}
						<div
							class="text-muted-foreground flex shrink-0 items-center gap-1 text-xs group-data-[collapsible=icon]:hidden"
						>
							<Users class="size-3" />
							{channel.stream.viewer_count.toLocaleString()}
						</div>
					{/if}
				</a>
			{/snippet}
		</Sidebar.MenuButton>
	</Sidebar.MenuItem>
{/snippet}

<Sidebar.Root bind:ref {collapsible} {...restProps}>
	<SidebarControls bind:value={search} onsubmit={joinChannel} />
	<Sidebar.Content class="overscroll-none">
		{#if extra_channel}
			<Sidebar.Group data-sidebar-extra-channel>
				<Sidebar.GroupContent>
					<Sidebar.Menu
						class="px-2 py-1 transition-[padding] duration-200 ease-linear group-data-[collapsible=icon]:px-0 group-data-[collapsible=icon]:py-0"
					>
						{@render channelItem(extra_channel)}
					</Sidebar.Menu>
				</Sidebar.GroupContent>
			</Sidebar.Group>
		{/if}
		<Sidebar.Group>
			<Sidebar.GroupLabel>Following</Sidebar.GroupLabel>
			<Sidebar.GroupContent>
				{#if following_state === 'channels'}
					<Sidebar.Menu
						class="px-2 py-1 transition-[padding] duration-200 ease-linear group-data-[collapsible=icon]:px-0 group-data-[collapsible=icon]:py-0"
						data-sidebar-following-list
					>
						{#each filtered_channels as item (item.login)}
							{@render channelItem(item)}
						{/each}
					</Sidebar.Menu>
				{:else if following_state === 'loading'}
					<Sidebar.Menu
						aria-busy="true"
						aria-label="Loading followed channels"
						class="px-2 py-1 transition-[padding] duration-200 ease-linear group-data-[collapsible=icon]:px-0 group-data-[collapsible=icon]:py-0"
						data-sidebar-following-state="loading"
					>
						{#each LOADING_SKELETON_ROWS as row (row)}
							<Sidebar.MenuItem>
								<Sidebar.MenuSkeleton
									showIcon
									class="h-12 group-data-[collapsible=icon]:justify-center group-data-[collapsible=icon]:px-0 [&_[data-sidebar=menu-skeleton-icon]]:size-8 [&_[data-sidebar=menu-skeleton-icon]]:shrink-0 [&_[data-sidebar=menu-skeleton-icon]]:rounded-full [&_[data-sidebar=menu-skeleton-text]]:group-data-[collapsible=icon]:hidden"
								/>
							</Sidebar.MenuItem>
						{/each}
					</Sidebar.Menu>
				{:else if following_state === 'error'}
					<div
						role="status"
						class="text-muted-foreground space-y-2 px-4 py-2 text-xs group-data-[collapsible=icon]:hidden"
						data-sidebar-following-state="error"
					>
						<p>Couldn't load followed channels.</p>
						{#if network}
							<Button
								variant="outline"
								size="sm"
								class="h-7 text-xs"
								onclick={(event) => network.show(event.currentTarget)}
								data-sidebar-open-background-activity
							>
								Background activity
							</Button>
						{/if}
					</div>
				{:else if following_state === 'no-matches'}
					<p
						class="text-muted-foreground px-4 py-2 text-xs group-data-[collapsible=icon]:hidden"
						data-sidebar-following-state="no-matches"
					>
						No matching channels
					</p>
				{:else}
					<p
						class="text-muted-foreground px-4 py-2 text-xs group-data-[collapsible=icon]:hidden"
						data-sidebar-following-state="empty"
					>
						No followed channels
					</p>
				{/if}
			</Sidebar.GroupContent>
		</Sidebar.Group>
	</Sidebar.Content>
	<Sidebar.Footer class="group-data-[collapsible=icon]:px-0">
		<Separator class="group-data-[collapsible=icon]:mx-2 group-data-[collapsible=icon]:w-auto" />
		<NavUser {accounts} {activeAccountId} {authPhase} onlogout={logout} />
	</Sidebar.Footer>
	<Sidebar.Rail />
</Sidebar.Root>
