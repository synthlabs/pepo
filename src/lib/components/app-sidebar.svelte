<script lang="ts">
	import { getContext, onDestroy, type ComponentProps } from 'svelte';
	import { mergeProps } from 'bits-ui';
	import { page } from '$app/state';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import * as Sidebar from '#lib/components/ui/sidebar/index.ts';
	import * as Avatar from '#lib/components/ui/avatar/index.ts';
	import { Button } from '#lib/components/ui/button/index.ts';
	import NavUser from '#lib/components/nav-user.svelte';
	import SidebarControls from '#lib/components/sidebar-controls.svelte';
	import { Separator } from '#lib/components/ui/separator/index.ts';
	import { commands, type AuthPhase } from '#lib/bindings.ts';
	import {
		NETWORK_STATUS_CONTEXT,
		type NetworkStatusController
	} from '#lib/network/status.svelte.ts';
	import {
		CONTENT_OVERLAY_CONTEXT,
		type AppOverlayPanel,
		type ContentOverlayController
	} from '#lib/overlay/content-overlay.svelte.ts';
	import { ActiveChannelIndicator } from '$utils/motion';
	import {
		chatRoomPath,
		chatRoomPathname,
		directoryLoadState,
		DEFAULT_CHAT_PROVIDER,
		getActiveExtraChannel,
		getFollowedChannels,
		getFollowingSectionState,
		normalizeChannelLogin,
		routeChannel,
		type QualifiedChannel
	} from '#lib/sidebar/channels.ts';
	import { authState } from '#lib/stores/auth.svelte.ts';
	import { channelCache } from '#lib/stores/channel-cache.svelte.ts';
	import { cn } from '#lib/utils.ts';
	import Logger from '$utils/log';
	import Users from '@lucide/svelte/icons/users';

	const LOADING_SKELETON_ROWS = [0, 1, 2, 3];
	const network = getContext<NetworkStatusController | undefined>(NETWORK_STATUS_CONTEXT);
	const contentOverlay = getContext<ContentOverlayController<AppOverlayPanel> | undefined>(
		CONTENT_OVERLAY_CONTEXT
	);
	const sidebar = Sidebar.useSidebar();
	const activeIndicator = new ActiveChannelIndicator();

	let listContainerEl = $state<HTMLDivElement | null>(null);
	let search = $state('');
	let followed_channels = $derived(getFollowedChannels(channelCache.obj));
	let filtered_channels = $derived(getFollowedChannels(channelCache.obj, search));
	let current_room = $derived(routeChannel(page.url.pathname));
	let current_channel = $derived(current_room ? chatRoomPath(current_room) : null);
	let extra_channel = $derived(getActiveExtraChannel(channelCache.obj, current_room));
	let following_state = $derived(
		getFollowingSectionState({
			ready: channelCache.ready,
			loadState: directoryLoadState(channelCache.obj),
			followedCount: followed_channels.length,
			filteredCount: filtered_channels.length
		})
	);

	function isUnmodifiedPrimaryClick(event: MouseEvent): boolean {
		return (
			!event.defaultPrevented &&
			event.button === 0 &&
			!event.metaKey &&
			!event.ctrlKey &&
			!event.shiftKey &&
			!event.altKey
		);
	}

	function joinChannel(login: string) {
		const normalized = normalizeChannelLogin(login);
		if (!normalized) return;
		const targetPath = resolve(
			chatRoomPathname({ provider: DEFAULT_CHAT_PROVIDER, login: normalized })
		);
		const sameRoute = page.url.pathname === targetPath;
		if (contentOverlay?.hasActiveHistory) {
			contentOverlay.navigateAfterDismiss(
				() => {
					void goto(targetPath);
				},
				{ sameRoute }
			);
			return;
		}
		contentOverlay?.close({ restoreFocus: false });
		void goto(targetPath);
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
		contentOverlay?.close({ immediate: true, restoreFocus: false });
		let result = await commands.logout();
		if (result.status == 'ok') {
			if (contentOverlay) {
				contentOverlay.navigateAfterDismiss(
					() => {
						void goto(resolve('/'));
					},
					{ immediate: true }
				);
			} else {
				goto(resolve('/'));
			}
		} else {
			Logger.error('logout failed', result.error);
		}
	}

	let {
		ref = $bindable(null),
		collapsible = 'icon',
		...restProps
	}: ComponentProps<typeof Sidebar.Root> = $props();

	onDestroy(() => {
		activeIndicator.dispose();
	});

	function activeMenuItem(container: HTMLElement | null): HTMLElement | null {
		if (!container || !current_channel) return null;
		return container.querySelector<HTMLElement>('[data-sidebar="menu-item"][data-active="true"]');
	}

	$effect(() => {
		const container = listContainerEl;
		const activeLogin = current_channel;
		void extra_channel?.login;
		void filtered_channels;
		void following_state;
		void sidebar.visualState;
		void sidebar.openMobile;

		activeIndicator.sync(container, activeLogin, activeMenuItem(container));
	});

	$effect(() => {
		const container = listContainerEl;
		if (!container) return;

		const snapCurrent = () => {
			activeIndicator.snap(container, current_channel, activeMenuItem(container));
		};

		const resizeObserver = new ResizeObserver(snapCurrent);
		resizeObserver.observe(container);

		const handleTransitionEnd = (event: TransitionEvent) => {
			const target = event.target;
			if (target instanceof Element && target.closest('[data-sidebar-active-indicator]')) return;
			snapCurrent();
		};
		container.addEventListener('transitionend', handleTransitionEnd);

		return () => {
			resizeObserver.disconnect();
			container.removeEventListener('transitionend', handleTransitionEnd);
		};
	});

	$effect(() => {
		const container = listContainerEl;
		const transitioning =
			sidebar.visualState === 'collapsing' || sidebar.visualState === 'expanding';
		if (!container || !transitioning) return;

		let frameId = 0;
		const trackFrame = () => {
			activeIndicator.snap(container, current_channel, activeMenuItem(container));
			frameId = requestAnimationFrame(trackFrame);
		};
		frameId = requestAnimationFrame(trackFrame);
		return () => cancelAnimationFrame(frameId);
	});
</script>

{#snippet channelItem(channel: QualifiedChannel)}
	{@const displayName = channel.display_name || channel.login}
	{@const isActive = current_channel === chatRoomPath(channel)}
	<Sidebar.MenuItem {isActive}>
		<Sidebar.MenuButton size="lg" class="p-2">
			{#snippet child({ props })}
				<a
					href={resolve(chatRoomPathname(channel))}
					aria-current={isActive ? 'page' : undefined}
					{...mergeProps(props, {
						onclick: (event: MouseEvent) => {
							if (!isUnmodifiedPrimaryClick(event)) return;
							if (contentOverlay?.hasActiveHistory) {
								event.preventDefault();
								const targetPath = resolve(chatRoomPathname(channel));
								contentOverlay.navigateAfterDismiss(
									() => {
										void goto(targetPath);
									},
									{ sameRoute: isActive }
								);
								return;
							}
							contentOverlay?.close({ restoreFocus: false });
						}
					})}
				>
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
		<div bind:this={listContainerEl} class="relative flex flex-col gap-2">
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
							{#each filtered_channels as item (chatRoomPath(item))}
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
			<div class="pointer-events-none absolute inset-0 z-10 overflow-hidden" aria-hidden="true">
				<div
					data-sidebar-active-indicator
					data-state={activeIndicator.visible ? 'visible' : 'hidden'}
					data-sliding={activeIndicator.sliding ? 'true' : 'false'}
					class={cn(
						'absolute top-0 left-0 w-1 will-change-transform',
						activeIndicator.sliding
							? 'transition-[transform,height] duration-200 ease-[cubic-bezier(0.2,0,0,1)]'
							: 'transition-none',
						'motion-reduce:transition-none'
					)}
					style:transform={`translateY(${activeIndicator.top}px)`}
					style:height={`${activeIndicator.height}px`}
				>
					<div
						data-sidebar-active-indicator-bar
						class={cn(
							'bg-ring h-full w-full origin-center rounded-r',
							activeIndicator.animatePresence
								? 'transition-[opacity,transform] duration-150 ease-out'
								: 'transition-none',
							'motion-reduce:transition-none',
							activeIndicator.visible ? 'scale-y-100 opacity-100' : 'scale-y-[0.35] opacity-0'
						)}
					></div>
				</div>
			</div>
		</div>
	</Sidebar.Content>
	<Sidebar.Footer class="group-data-[collapsible=icon]:px-0">
		<Separator class="group-data-[collapsible=icon]:mx-2 group-data-[collapsible=icon]:w-auto" />
		<NavUser {accounts} {activeAccountId} {authPhase} onlogout={logout} />
	</Sidebar.Footer>
	<Sidebar.Rail />
</Sidebar.Root>
