<script lang="ts">
	import Plus from '@lucide/svelte/icons/plus';
	import X from '@lucide/svelte/icons/x';
	import * as Avatar from '$lib/components/ui/avatar/index.ts';
	import { Button } from '$lib/components/ui/button';
	import { Input } from '$lib/components/ui/input';
	import { commands, type WentLiveChannel } from '$lib/bindings';
	import {
		channelStatus,
		DEFAULT_CHAT_PROVIDER,
		getFollowedChannels,
		normalizeChannelLogin
	} from '$lib/sidebar/channels';
	import { channelCache } from '$lib/stores/channel-cache.svelte';
	import {
		getNormalizedAppSettings,
		settingsState,
		updateAppSettings
	} from '$lib/stores/settings.svelte';

	let { id }: { id: string } = $props();

	let input = $state('');
	let adding = $state(false);
	let error = $state('');
	let focused = $state(false);

	let settings = $derived(getNormalizedAppSettings());
	let channels = $derived(settings.notifications.went_live_channels);
	let configuredKeys = $derived(new Set(channels.map((item) => `${item.provider}:${item.login}`)));
	let suggestions = $derived(
		getFollowedChannels(channelCache.obj, input)
			.filter((item) => !configuredKeys.has(`${item.provider}:${item.login}`))
			.slice(0, 6)
	);
	let showSuggestions = $derived(focused && suggestions.length > 0 && !adding);

	async function appendChannel(provider: string, login: string): Promise<boolean> {
		return updateAppSettings((current) => {
			const existing = current.notifications.went_live_channels;
			if (existing.some((item) => item.provider === provider && item.login === login)) {
				return {};
			}
			return {
				notifications: {
					went_live_channels: [...existing, { provider, login }]
				}
			};
		});
	}

	async function addChannel(raw: string, provider = DEFAULT_CHAT_PROVIDER) {
		if (!settingsState.ready || adding) return;
		const cleaned = normalizeChannelLogin(raw.trim().replace(/^[#@]+/, ''));
		if (!cleaned) {
			error = 'Enter a Twitch channel name.';
			return;
		}
		if (!/^[a-z0-9_]{1,25}$/.test(cleaned)) {
			error = 'Enter a valid Twitch username (letters, numbers, and underscores).';
			return;
		}
		if (configuredKeys.has(`${provider}:${cleaned}`)) {
			error = `${cleaned} is already in your went-live list.`;
			return;
		}

		error = '';
		const cached = channelStatus(channelCache.obj, { provider, login: cleaned });
		if (cached) {
			const saved = await appendChannel(provider, cached.login);
			if (saved) input = '';
			return;
		}

		adding = true;
		try {
			const result = await commands.resolveWentLiveChannel(provider, cleaned);
			if (result.status === 'error') {
				error = result.error;
				return;
			}
			const saved = await appendChannel(provider, result.data.login);
			if (saved) input = '';
		} catch {
			error = 'Could not look up that channel on Twitch. Try again.';
		} finally {
			adding = false;
		}
	}

	function removeChannel(target: WentLiveChannel) {
		if (!settingsState.ready) return;
		error = '';
		void updateAppSettings((current) => ({
			notifications: {
				went_live_channels: current.notifications.went_live_channels.filter(
					(item) => !(item.provider === target.provider && item.login === target.login)
				)
			}
		}));
	}
</script>

<div class="flex min-w-0 flex-col gap-3" data-went-live-channels>
	<div class="relative">
		<form
			class="flex min-w-0 items-center gap-2"
			onsubmit={(event) => {
				event.preventDefault();
				void addChannel(input);
			}}
		>
			<Input
				{id}
				type="text"
				value={input}
				placeholder="Add a Twitch channel…"
				class="h-8 min-w-0 flex-1 text-sm"
				disabled={!settingsState.ready || adding}
				aria-labelledby={`${id}-label`}
				aria-describedby={`${id}-description${error ? ` ${id}-error` : ''}`}
				aria-invalid={error ? true : undefined}
				autocomplete="off"
				autocapitalize="none"
				spellcheck="false"
				data-went-live-input
				onfocus={() => {
					focused = true;
				}}
				onblur={() => {
					focused = false;
				}}
				oninput={(event) => {
					input = event.currentTarget.value;
					error = '';
				}}
			/>
			<Button
				type="submit"
				variant="outline"
				size="sm"
				class="h-8 shrink-0 gap-1.5 px-3 text-xs"
				disabled={!settingsState.ready || adding}
				data-went-live-add
			>
				<Plus class="size-3.5" aria-hidden="true" />
				{adding ? 'Adding…' : 'Add'}
			</Button>
		</form>

		{#if showSuggestions}
			<ul
				role="listbox"
				aria-label="Followed channels"
				class="bg-popover mt-1.5 max-h-48 divide-y overflow-y-auto rounded-md border shadow-md"
				data-went-live-suggestions
			>
				{#each suggestions as item (`${item.provider}:${item.login}`)}
					{@const displayName = item.display_name || item.login}
					<li>
						<button
							type="button"
							role="option"
							aria-selected="false"
							class="hover:bg-accent focus-visible:bg-accent flex w-full items-center gap-2.5 px-3 py-2 text-left text-sm transition-colors outline-none"
							data-went-live-suggestion={item.login}
							onmousedown={(event) => event.preventDefault()}
							onclick={() => {
								focused = false;
								void addChannel(item.login, item.provider);
							}}
						>
							<div class="relative shrink-0">
								<Avatar.Root class="size-6">
									<Avatar.Image src={item.profile_image_url || undefined} alt={displayName} />
									<Avatar.Fallback class="text-[11px]">{displayName}</Avatar.Fallback>
								</Avatar.Root>
								{#if item.is_live}
									<span
										class="bg-primary ring-popover absolute -top-0.5 -right-0.5 size-2 rounded-full ring-2"
									></span>
								{/if}
							</div>
							<span class="min-w-0 flex-1 truncate font-medium">{displayName}</span>
							{#if displayName.toLowerCase() !== item.login.toLowerCase()}
								<span class="text-muted-foreground shrink-0 text-xs">{item.login}</span>
							{/if}
						</button>
					</li>
				{/each}
			</ul>
		{/if}
	</div>

	{#if error}
		<p id={`${id}-error`} class="text-destructive text-xs" role="alert" data-went-live-error>
			{error}
		</p>
	{/if}

	{#if channels.length > 0}
		<ul
			class="divide-y overflow-hidden rounded-md border"
			aria-label="Configured went-live channels"
			data-went-live-list
		>
			{#each channels as channel (`${channel.provider}:${channel.login}`)}
				{@const status = channelStatus(channelCache.obj, channel)}
				{@const displayName = status?.display_name?.trim() || channel.login}
				{@const showLogin = displayName.toLowerCase() !== channel.login.toLowerCase()}
				<li
					class="flex min-w-0 items-center justify-between gap-3 px-3 py-2"
					data-went-live-channel={channel.login}
				>
					<div class="flex min-w-0 items-center gap-2.5">
						<div class="relative shrink-0">
							<Avatar.Root class="size-6">
								<Avatar.Image src={status?.profile_image_url || undefined} alt={displayName} />
								<Avatar.Fallback class="text-[11px]">{displayName}</Avatar.Fallback>
							</Avatar.Root>
							{#if status?.is_live}
								<span
									class="bg-primary ring-background absolute -top-0.5 -right-0.5 size-2 rounded-full ring-2"
								></span>
							{/if}
						</div>
						<div class="flex min-w-0 items-baseline gap-1.5">
							<span class="truncate text-sm font-medium">{displayName}</span>
							{#if showLogin}
								<span class="text-muted-foreground truncate text-xs">{channel.login}</span>
							{/if}
						</div>
					</div>
					<div class="flex shrink-0 items-center gap-2">
						{#if status?.is_live}
							<span class="text-primary text-xs font-medium">Live</span>
						{/if}
						<Button
							type="button"
							variant="ghost"
							size="icon"
							class="size-7"
							aria-label={`Remove ${displayName}`}
							disabled={!settingsState.ready}
							data-went-live-remove={channel.login}
							onclick={() => removeChannel(channel)}
						>
							<X class="size-3.5" aria-hidden="true" />
						</Button>
					</div>
				</li>
			{/each}
		</ul>
	{:else}
		<p class="text-muted-foreground text-xs" data-went-live-empty>
			No channels added yet. Add a channel above to get notified when it goes live.
		</p>
	{/if}
</div>
