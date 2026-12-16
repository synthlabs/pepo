<script lang="ts">
	import { onDestroy, untrack } from 'svelte';
	import Bell from '@lucide/svelte/icons/bell';
	import type { SessionNotificationsState } from '$lib/bindings';
	import { openUserCard } from '$lib/chat/user-card';
	import type { UsernameActivation } from '$lib/chat/username';
	import ChatTooltipHost from '$lib/components/chat/chat-tooltip-host.svelte';
	import { Button } from '$lib/components/ui/button';
	import * as Tooltip from '$lib/components/ui/tooltip';
	import {
		clearSessionNotifications,
		countNotificationsByKind,
		filterSessionNotifications,
		isNotificationUnread,
		markSessionNotificationsRead,
		sessionNotifications,
		type NotificationFilter
	} from '$lib/stores/notifications.svelte';
	import { getNormalizedAppSettings } from '$lib/stores/settings.svelte';
	import { usersStore, type UsersStore } from '$lib/stores/users.svelte';
	import MentionNotificationRow from './mention-notification-row.svelte';
	import WentLiveNotificationRow from './went-live-notification-row.svelte';

	interface Props {
		closing?: boolean;
		initialFilter?: NotificationFilter;
		notificationsState?: SessionNotificationsState;
		users?: UsersStore;
		onfilterchange?: (filter: NotificationFilter) => void;
		onopenchannel: (provider: string, channelLogin: string) => void;
		onopensettings: (returnFocusSelector?: string) => void;
		onactivateuser?: (provider: string, target: UsernameActivation) => void;
		onmarkread?: (upToSequence: number) => void;
		onclear?: () => void;
	}

	let {
		closing = false,
		initialFilter = 'all',
		notificationsState,
		users = usersStore,
		onfilterchange,
		onopenchannel,
		onopensettings,
		onactivateuser = (provider, target) => void openUserCard(provider, target),
		onmarkread = (upToSequence) => void markSessionNotificationsRead(upToSequence),
		onclear = () => void clearSessionNotifications()
	}: Props = $props();

	let activeState = $derived(notificationsState ?? sessionNotifications.obj);
	let settings = $derived(getNormalizedAppSettings());

	// Snapshot read state on open so newly unread rows stay highlighted until close
	// while individually seen mentions stay rendered as read.
	const openedReadWatermark = untrack(() => activeState.last_read_sequence);
	const openedSeenSequences = untrack(() => [...(activeState.seen_sequences ?? [])]);
	let seenUpTo = $state(untrack(() => activeState.latest_sequence));
	let filter = $state<NotificationFilter>(untrack(() => initialFilter));
	let flushedRead = false;
	let seenSequences = $derived(
		new Set([...openedSeenSequences, ...(activeState.seen_sequences ?? [])])
	);

	$effect(() => {
		const latest = activeState.latest_sequence;
		if (latest > seenUpTo) {
			seenUpTo = latest;
		}
	});

	function flushRead() {
		if (flushedRead) return;
		flushedRead = true;
		if (seenUpTo > activeState.last_read_sequence) {
			onmarkread(seenUpTo);
		}
	}

	$effect(() => {
		if (closing) {
			untrack(flushRead);
		}
	});

	onDestroy(flushRead);

	let counts = $derived(countNotificationsByKind(activeState.items));
	let visibleItems = $derived(filterSessionNotifications(activeState.items, filter));
	let wentLiveUnconfigured = $derived(
		!settings.notifications.went_live_enabled ||
			settings.notifications.went_live_channels.length === 0
	);

	const FILTERS: ReadonlyArray<{ id: NotificationFilter; label: string }> = [
		{ id: 'all', label: 'All' },
		{ id: 'mentions', label: 'Mentions' },
		{ id: 'went_live', label: 'Went live' }
	];

	function countForFilter(id: NotificationFilter): number {
		if (id === 'all') return counts.all;
		if (id === 'mentions') return counts.mentions;
		return counts.wentLive;
	}
</script>

<div class="flex h-full min-h-0 w-full flex-col" data-notifications-panel>
	<div data-overlay-reveal-chrome="nav" class="border-b px-3 py-2">
		<div data-overlay-reveal-motion="nav" class="flex min-w-0 items-center justify-between gap-2">
			<div role="tablist" aria-label="Filter notifications" class="flex min-w-0 items-center gap-1">
				{#each FILTERS as tab (tab.id)}
					{@const selected = filter === tab.id}
					{@const tabCount = countForFilter(tab.id)}
					<Button
						type="button"
						role="tab"
						aria-selected={selected}
						variant={selected ? 'secondary' : 'ghost'}
						size="sm"
						class={[
							'h-7 gap-1.5 px-2.5 text-xs',
							!selected && 'text-muted-foreground hover:text-foreground'
						]}
						data-notifications-filter={tab.id}
						onclick={() => {
							filter = tab.id;
							onfilterchange?.(tab.id);
						}}
					>
						<span>{tab.label}</span>
						{#if tabCount > 0}
							<span class="text-muted-foreground text-xs tabular-nums">{tabCount}</span>
						{/if}
					</Button>
				{/each}
			</div>
			<Button
				type="button"
				variant="ghost"
				size="sm"
				class="text-muted-foreground hover:text-foreground h-7 shrink-0 px-2 text-xs"
				disabled={activeState.items.length === 0}
				data-notifications-clear
				onclick={() => onclear()}
			>
				Clear all
			</Button>
		</div>
	</div>

	<div
		data-overlay-reveal-chrome="body"
		class="min-h-0 flex-1 overflow-y-auto overscroll-contain"
		data-notifications-list-container
	>
		<div data-overlay-reveal-motion="body" class="flex min-h-full flex-col">
			{#if visibleItems.length > 0}
				<Tooltip.Provider delayDuration={200}>
					<ChatTooltipHost>
						<div role="list" aria-label="Session notifications" data-notifications-list>
							{#each visibleItems as item (item.sequence)}
								{@const unread = isNotificationUnread(
									item.sequence,
									openedReadWatermark,
									seenSequences
								)}
								<div
									role="listitem"
									class={[
										'border-b last:border-b-0',
										unread ? 'border-violet-400/50 dark:border-violet-300/20' : 'border-border'
									]}
								>
									{#if item.kind === 'mention'}
										<MentionNotificationRow
											{item}
											{unread}
											chatSettings={settings.chat}
											emoteSettings={settings.emotes}
											{users}
											{onopenchannel}
											{onactivateuser}
										/>
									{:else}
										<WentLiveNotificationRow {item} {unread} {onopenchannel} />
									{/if}
								</div>
							{/each}
						</div>
					</ChatTooltipHost>
				</Tooltip.Provider>
			{:else}
				<div
					class="flex flex-1 flex-col items-center justify-center px-6 py-10 text-center"
					data-notifications-empty={filter}
				>
					<Bell class="text-muted-foreground/70 mb-3 size-5" aria-hidden="true" />
					{#if filter === 'all'}
						<p class="text-sm font-medium">No notifications yet</p>
						<p class="text-muted-foreground mt-1 max-w-[26ch] text-xs leading-5">
							Mentions and go-live alerts from this session.
						</p>
					{:else if filter === 'mentions'}
						<p class="text-sm font-medium">No mentions yet</p>
						<p class="text-muted-foreground mt-1 max-w-[26ch] text-xs leading-5">
							Messages with your username in them.
						</p>
					{:else if wentLiveUnconfigured}
						<p class="text-sm font-medium">Go-live alerts aren't set up</p>
						<p class="text-muted-foreground mt-1 max-w-[26ch] text-xs leading-5">
							Turn them on and pick which channels to alert on.
						</p>
						<Button
							type="button"
							variant="outline"
							size="sm"
							class="mt-4 h-8 text-xs"
							data-notifications-empty-settings
							onclick={() => onopensettings('[data-notifications-empty-settings]')}
						>
							Settings
						</Button>
					{:else}
						<p class="text-sm font-medium">No go-live alerts yet</p>
						<p class="text-muted-foreground mt-1 max-w-[26ch] text-xs leading-5">
							Updates when a configured channel goes live.
						</p>
					{/if}
				</div>
			{/if}
		</div>
	</div>
</div>
