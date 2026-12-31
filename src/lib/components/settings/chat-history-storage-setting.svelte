<script lang="ts">
	import { onDestroy, onMount, untrack } from 'svelte';
	import { AlertDialog } from 'bits-ui';
	import ChevronDown from '@lucide/svelte/icons/chevron-down';
	import ChevronRight from '@lucide/svelte/icons/chevron-right';
	import RefreshCw from '@lucide/svelte/icons/refresh-cw';
	import Search from '@lucide/svelte/icons/search';
	import { commands, type ChannelHistoryStats, type ChatHistoryStats } from '#lib/bindings.ts';
	import { Button, buttonVariants } from '#lib/components/ui/button/index.ts';
	import { Input } from '#lib/components/ui/input/index.ts';
	import {
		channelHistoryDisplayName,
		filterChannelHistory,
		formatChannelCount,
		formatMessageCount,
		formatStorageBytes
	} from '#lib/settings/chat-history.ts';
	import { getNormalizedAppSettings, settingsState } from '#lib/stores/settings.svelte.ts';

	type ConfirmTarget = { kind: 'all' } | { kind: 'channel'; channel: ChannelHistoryStats };

	let { showCategory = false }: { showCategory?: boolean } = $props();

	let stats = $state<ChatHistoryStats | null>(null);
	let loading = $state(true);
	let refreshing = $state(false);
	let loadError = $state('');
	let clearingTarget = $state<string | null>(null);
	let confirmTarget = $state<ConfirmTarget | null>(null);
	let channelsOpen = $state(false);
	let channelFilter = $state('');
	let statusFeedback = $state<{ tone: 'success' | 'error'; message: string } | null>(null);

	let requestToken = 0;
	let destroyed = false;

	let normalizedSettings = $derived(getNormalizedAppSettings());
	let persistenceEnabled = $derived(normalizedSettings.chat.history_persistence_enabled);
	let busy = $derived(clearingTarget !== null);
	let channels = $derived(stats?.channels ?? []);
	let filteredChannels = $derived(filterChannelHistory(channels, channelFilter));
	let showFilterInput = $derived(channels.length > 5 || channelFilter.length > 0);
	let hasMultipleProviders = $derived(
		new Set(channels.map((channel) => channel.provider.toLowerCase())).size > 1
	);
	let canClearAll = $derived(!loading && !busy && stats !== null && stats.total_entries > 0);
	let storageTooltip = $derived(
		stats && stats.wal_bytes > 0
			? `Database: ${formatStorageBytes(stats.db_bytes)} · Write-ahead log: ${formatStorageBytes(stats.wal_bytes)}`
			: undefined
	);

	function channelKey(channel: Pick<ChannelHistoryStats, 'provider' | 'broadcaster_id'>): string {
		return `${channel.provider}:${channel.broadcaster_id}`;
	}

	async function loadStats(isRefresh = false) {
		const token = ++requestToken;
		if (isRefresh) {
			refreshing = true;
		} else if (stats === null) {
			loading = true;
		}
		loadError = '';
		try {
			const result = await commands.getChatHistoryStats();
			if (destroyed || token !== requestToken) return;
			if (result.status === 'ok') {
				stats = result.data;
				if (result.data.channels.length === 0) {
					channelsOpen = false;
					channelFilter = '';
				}
			} else {
				loadError = result.error;
			}
		} catch (error) {
			if (destroyed || token !== requestToken) return;
			loadError = error instanceof Error ? error.message : String(error);
		} finally {
			if (!destroyed && token === requestToken) {
				loading = false;
				refreshing = false;
			}
		}
	}

	onMount(() => {
		void loadStats(false);
	});

	onDestroy(() => {
		destroyed = true;
	});

	let previousPersistenceEnabled: boolean | undefined;
	$effect(() => {
		const enabled = persistenceEnabled;
		const ready = settingsState.ready;
		untrack(() => {
			if (!ready) return;
			const previous = previousPersistenceEnabled;
			previousPersistenceEnabled = enabled;
			if (previous === undefined || previous === enabled) return;
			if (!busy) {
				void loadStats(true);
			}
		});
	});

	async function confirmClear() {
		const target = confirmTarget;
		confirmTarget = null;
		if (!target || busy) return;

		statusFeedback = null;
		if (target.kind === 'all') {
			clearingTarget = 'all';
			try {
				const result = await commands.clearAllChatHistory();
				if (destroyed) return;
				if (result.status === 'ok') {
					stats = result.data.stats;
					loadError = '';
					channelsOpen = false;
					channelFilter = '';
					statusFeedback = {
						tone: 'success',
						message:
							result.data.deleted_entries > 0
								? `Cleared ${formatMessageCount(result.data.deleted_entries)} across all channels.`
								: 'Saved chat history cleared.'
					};
				} else {
					statusFeedback = { tone: 'error', message: result.error };
				}
			} catch (error) {
				if (destroyed) return;
				statusFeedback = {
					tone: 'error',
					message: error instanceof Error ? error.message : String(error)
				};
			} finally {
				if (!destroyed) clearingTarget = null;
			}
			return;
		}

		const channel = target.channel;
		const display = channelHistoryDisplayName(channel).primary;
		clearingTarget = channelKey(channel);
		try {
			const result = await commands.clearChannelChatHistory(
				channel.provider,
				channel.broadcaster_id
			);
			if (destroyed) return;
			if (result.status === 'ok') {
				stats = result.data.stats;
				loadError = '';
				if (result.data.stats.channels.length === 0) {
					channelsOpen = false;
					channelFilter = '';
				}
				statusFeedback = {
					tone: 'success',
					message:
						result.data.deleted_entries > 0
							? `Cleared ${formatMessageCount(result.data.deleted_entries)} from ${display}.`
							: `Cleared history for ${display}.`
				};
			} else {
				statusFeedback = { tone: 'error', message: result.error };
			}
		} catch (error) {
			if (destroyed) return;
			statusFeedback = {
				tone: 'error',
				message: error instanceof Error ? error.message : String(error)
			};
		} finally {
			if (!destroyed) clearingTarget = null;
		}
	}
</script>

<div
	class="bg-background flex min-w-0 flex-col gap-3 px-4 py-4"
	data-setting-action="chat-history-storage"
>
	<div
		class="flex min-w-0 flex-col gap-3 @min-[480px]/settings:flex-row @min-[480px]/settings:items-center @min-[480px]/settings:justify-between @min-[480px]/settings:gap-6"
	>
		<div class="min-w-0 flex-1">
			{#if showCategory}<p class="text-muted-foreground mb-1 text-xs">Chat</p>{/if}
			<div class="flex flex-wrap items-center gap-2">
				<span class="text-sm font-medium">Stored chat history</span>
				{#if !persistenceEnabled}
					<span
						class="bg-muted text-muted-foreground inline-flex items-center rounded-full px-2 py-0.5 text-[11px] font-medium"
						data-chat-history-paused
					>
						Paused
					</span>
				{/if}
			</div>

			{#if loading && stats === null}
				<p
					class="text-muted-foreground mt-1 text-[13px] leading-relaxed"
					role="status"
					data-chat-history-loading
				>
					Checking saved chat history…
				</p>
			{:else if loadError && stats === null}
				<div class="mt-1 flex flex-wrap items-center gap-2">
					<p
						class="text-destructive text-[13px] leading-relaxed"
						role="alert"
						data-chat-history-error
					>
						{loadError}
					</p>
					<Button
						variant="outline"
						size="sm"
						class="h-7 px-2.5 text-xs"
						disabled={refreshing || busy}
						onclick={() => void loadStats(true)}
						data-chat-history-retry
					>
						Retry
					</Button>
				</div>
			{:else if stats}
				<p
					class="text-muted-foreground mt-1 text-[13px] leading-relaxed tabular-nums"
					title={storageTooltip}
					data-chat-history-summary
				>
					{#if stats.total_entries === 0}
						{formatStorageBytes(stats.total_bytes)} on disk · No saved messages yet.
					{:else}
						{formatStorageBytes(stats.total_bytes)} on disk · {formatMessageCount(
							stats.total_entries
						)} across {formatChannelCount(stats.channels.length)}
					{/if}
				</p>
				{#if loadError}
					<p
						class="text-destructive mt-1.5 text-xs leading-relaxed"
						role="alert"
						data-chat-history-error
					>
						{loadError}
					</p>
				{/if}
			{/if}

			{#if statusFeedback}
				<p
					class={[
						'mt-2 text-[13px] leading-relaxed',
						statusFeedback.tone === 'error' ? 'text-destructive' : 'text-muted-foreground'
					]}
					role={statusFeedback.tone === 'error' ? 'alert' : 'status'}
					data-chat-history-status
				>
					{statusFeedback.message}
				</p>
			{/if}

			{#if channels.length > 0}
				<Button
					variant="ghost"
					size="sm"
					class="text-muted-foreground mt-2 h-auto px-0 py-0.5 text-xs hover:bg-transparent"
					aria-expanded={channelsOpen}
					aria-controls="chat-history-channels-panel"
					onclick={() => {
						channelsOpen = !channelsOpen;
					}}
					data-chat-history-channels-toggle
				>
					{#if channelsOpen}
						<ChevronDown class="size-3.5" aria-hidden="true" />
						Hide channels
					{:else}
						<ChevronRight class="size-3.5" aria-hidden="true" />
						View channels ({channels.length})
					{/if}
				</Button>
			{/if}
		</div>

		<div class="flex shrink-0 items-center gap-2 @min-[480px]/settings:justify-end">
			<Button
				variant="outline"
				size="icon"
				class="size-8 shrink-0"
				aria-label="Refresh chat history stats"
				disabled={loading || refreshing || busy}
				onclick={() => void loadStats(true)}
				data-chat-history-refresh
			>
				<RefreshCw
					class={['size-3.5', refreshing && 'motion-safe:animate-spin']}
					aria-hidden="true"
				/>
			</Button>
			<Button
				variant="outline"
				size="sm"
				class="h-8 shrink-0 px-3 text-xs"
				disabled={!canClearAll}
				onclick={() => {
					confirmTarget = { kind: 'all' };
				}}
				data-chat-history-clear-all
			>
				{clearingTarget === 'all' ? 'Clearing…' : 'Clear all'}
			</Button>
		</div>
	</div>

	{#if channelsOpen && channels.length > 0}
		<div
			id="chat-history-channels-panel"
			class="flex min-w-0 flex-col gap-2.5 pt-1"
			data-chat-history-channels-panel
		>
			{#if showFilterInput}
				<div class="relative">
					<Search
						class="text-muted-foreground pointer-events-none absolute top-2 left-2.5 size-3.5"
						aria-hidden="true"
					/>
					<Input
						type="search"
						bind:value={channelFilter}
						aria-label="Filter saved channels"
						placeholder="Filter channels…"
						class="h-8 pl-8 text-xs"
						data-chat-history-channel-filter
					/>
				</div>
			{/if}

			{#if filteredChannels.length > 0}
				<ul
					class="max-h-64 divide-y overflow-y-auto rounded-md border"
					aria-label="Saved chat history by channel"
				>
					{#each filteredChannels as channel (channelKey(channel))}
						{@const key = channelKey(channel)}
						{@const display = channelHistoryDisplayName(channel)}
						{@const isClearingThis = clearingTarget === key}
						<li
							class="flex min-w-0 items-center justify-between gap-3 px-3 py-2"
							data-chat-history-channel-row={channel.broadcaster_id}
						>
							<div class="flex min-w-0 flex-col">
								<div class="flex min-w-0 items-baseline gap-1.5">
									<span class="truncate text-sm font-medium">{display.primary}</span>
									{#if display.login}
										<span class="text-muted-foreground truncate text-xs">{display.login}</span>
									{/if}
									{#if hasMultipleProviders}
										<span
											class="bg-muted text-muted-foreground rounded-full px-1.5 py-0.5 text-[10px] font-medium uppercase"
										>
											{channel.provider}
										</span>
									{/if}
								</div>
								<span class="text-muted-foreground text-xs tabular-nums">
									{formatMessageCount(channel.entry_count)}
								</span>
							</div>
							<Button
								variant="outline"
								size="sm"
								class="h-7 shrink-0 px-2.5 text-xs"
								disabled={busy}
								onclick={() => {
									confirmTarget = { kind: 'channel', channel };
								}}
								data-chat-history-clear-channel={channel.broadcaster_id}
							>
								{isClearingThis ? 'Clearing…' : 'Clear'}
							</Button>
						</li>
					{/each}
				</ul>
			{:else}
				<p class="text-muted-foreground rounded-md border px-3 py-4 text-center text-xs">
					No channels match “{channelFilter.trim()}”.
				</p>
			{/if}
		</div>
	{/if}
</div>

<AlertDialog.Root
	open={confirmTarget !== null}
	onOpenChange={(open) => {
		if (!open) confirmTarget = null;
	}}
>
	<AlertDialog.Portal>
		<AlertDialog.Overlay class="fixed inset-0 z-50 bg-black/50" />
		<AlertDialog.Content
			class="bg-background fixed top-1/2 left-1/2 z-50 w-[calc(100%-2rem)] max-w-md -translate-x-1/2 -translate-y-1/2 rounded-lg border p-6 shadow-lg"
			data-chat-history-confirm-dialog
		>
			{#if confirmTarget?.kind === 'channel'}
				{@const display = channelHistoryDisplayName(confirmTarget.channel).primary}
				<AlertDialog.Title class="text-lg font-semibold">
					Clear history for {display}?
				</AlertDialog.Title>
				<AlertDialog.Description class="text-muted-foreground mt-2 text-sm leading-relaxed">
					Permanently delete {formatMessageCount(confirmTarget.channel.entry_count)} saved for
					{display} from this device and clear its open chat view. Your settings will be kept.
				</AlertDialog.Description>
				<div class="mt-6 flex justify-end gap-2">
					<AlertDialog.Cancel class={buttonVariants({ variant: 'outline', size: 'sm' })}>
						Cancel
					</AlertDialog.Cancel>
					<AlertDialog.Action
						class={buttonVariants({ variant: 'destructive', size: 'sm' })}
						onclick={() => void confirmClear()}
						data-chat-history-confirm-action
					>
						Clear channel
					</AlertDialog.Action>
				</div>
			{:else if confirmTarget?.kind === 'all' && stats}
				<AlertDialog.Title class="text-lg font-semibold">Clear all chat history?</AlertDialog.Title>
				<AlertDialog.Description class="text-muted-foreground mt-2 text-sm leading-relaxed">
					Permanently delete all {formatMessageCount(stats.total_entries)} ({formatStorageBytes(
						stats.total_bytes
					)}) saved across {formatChannelCount(stats.channels.length)} and clear open chat views. Your
					settings will be kept.
				</AlertDialog.Description>
				<div class="mt-6 flex justify-end gap-2">
					<AlertDialog.Cancel class={buttonVariants({ variant: 'outline', size: 'sm' })}>
						Cancel
					</AlertDialog.Cancel>
					<AlertDialog.Action
						class={buttonVariants({ variant: 'destructive', size: 'sm' })}
						onclick={() => void confirmClear()}
						data-chat-history-confirm-action
					>
						Clear all history
					</AlertDialog.Action>
				</div>
			{/if}
		</AlertDialog.Content>
	</AlertDialog.Portal>
</AlertDialog.Root>
