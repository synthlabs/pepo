<script lang="ts">
	import { onMount } from 'svelte';
	import type { HTMLAttributes } from 'svelte/elements';
	import type {
		ChatHistoryPage,
		ChatSettings,
		ChatTranslationLayout,
		EmoteSettings,
		FeedFrame,
		HistoryCursor,
		UserCardState
	} from '#lib/bindings.ts';
	import {
		DEFAULT_HISTORY_PAGE_SIZE,
		formatHistoryCount,
		type TimelineHistoryMeta
	} from '#lib/chat/scrollback.ts';
	import { usernameColor, type UsernameActivation } from '#lib/chat/username.ts';
	import { usersStore, type UserRef, type UsersStore } from '#lib/stores/users.svelte.ts';
	import * as Avatar from '#lib/components/ui/avatar/index.ts';
	import * as Tooltip from '#lib/components/ui/tooltip/index.ts';
	import { Button } from '#lib/components/ui/button/index.ts';
	import { DEFAULT_APP_SETTINGS } from '#lib/settings.ts';
	import { cn } from '#lib/utils.ts';
	import Badge from './+badge.svelte';
	import ChatTimeline from './chat-timeline.svelte';
	import ChatTooltipHost from './chat-tooltip-host.svelte';
	import Pin from '@lucide/svelte/icons/pin';
	import PinOff from '@lucide/svelte/icons/pin-off';
	import X from '@lucide/svelte/icons/x';
	import ExternalLink from '@lucide/svelte/icons/external-link';
	import UserRound from '@lucide/svelte/icons/user-round';

	let {
		state: cardState,
		user,
		users = usersStore,
		closeOnUnfocus,
		chatSettings = DEFAULT_APP_SETTINGS.chat,
		emoteSettings = DEFAULT_APP_SETTINGS.emotes,
		translationLayout = DEFAULT_APP_SETTINGS.translation.layout,
		translateDeletedMessages = DEFAULT_APP_SETTINGS.translation.translate_deleted_messages,
		historyLoading = false,
		historyError = null,
		hideHistoryScrollbar = false,
		onpin,
		onclose,
		onretry,
		onprofile,
		onactivate,
		onhistoryretry,
		onhistorychange,
		onLoadOlder
	}: {
		state: UserCardState;
		user: UserRef;
		users?: UsersStore;
		closeOnUnfocus: boolean;
		chatSettings?: ChatSettings;
		emoteSettings?: EmoteSettings;
		translationLayout?: ChatTranslationLayout;
		translateDeletedMessages?: boolean;
		historyLoading?: boolean;
		historyError?: string | null;
		hideHistoryScrollbar?: boolean;
		onpin: (pinned: boolean) => void;
		onclose: () => void;
		onretry: () => void;
		onprofile: () => void;
		onactivate?: (target: UsernameActivation) => void;
		onhistoryretry?: () => void;
		onhistorychange?: (count: number) => void;
		onLoadOlder?: (beforeCursor: HistoryCursor, limit: number) => Promise<ChatHistoryPage>;
	} = $props();

	let loginColor = $derived(usernameColor(user.color));
	let badges = $derived(user.badges(cardState.channel_id));

	let header = $state<HTMLElement>();
	let details = $state<HTMLDivElement>();
	let historyHeader = $state<HTMLDivElement>();
	let historyBody = $state<HTMLDivElement>();
	let timeline = $state<ChatTimeline>();
	let historyMeta = $state<TimelineHistoryMeta>({
		loadedCount: 0,
		totalCount: null,
		hasMore: false,
		loadingOlder: false,
		persistenceActive: false
	});
	let historyCountLabel = $derived(
		formatHistoryCount(historyMeta.loadedCount, historyMeta.totalCount)
	);
	let initialHistoryLimit = $derived(
		Math.min(DEFAULT_HISTORY_PAGE_SIZE, Math.max(1, chatSettings.message_limit))
	);
	type Action = 'profile' | 'pin';
	let tooltipOpen = $state({ profile: false, pin: false });
	let keyboardFocus = false;
	const tooltipIntent = {
		profile: { keyboardFocus: false, hovered: false },
		pin: { keyboardFocus: false, hovered: false }
	};

	export function applyHistoryFrame(frame: FeedFrame): void {
		timeline?.applyFrame(frame);
	}

	export function clearHistory(): void {
		timeline?.clear();
	}

	export function measureContentHeight(): number {
		let historyPadding = 0;
		if (historyBody) {
			const style = getComputedStyle(historyBody);
			historyPadding =
				(Number.parseFloat(style.paddingTop) || 0) + (Number.parseFloat(style.paddingBottom) || 0);
		}
		return Math.ceil(
			(header?.getBoundingClientRect().height ?? 0) +
				(details?.getBoundingClientRect().height ?? 0) +
				(historyHeader?.getBoundingClientRect().height ?? 0) +
				historyPadding +
				(timeline?.measureContentHeight() ?? 0) +
				1
		);
	}

	function handleHistoryChange(count: number) {
		onhistorychange?.(count);
	}

	function handleHistoryMetaChange(meta: TimelineHistoryMeta) {
		historyMeta = meta;
	}

	function clearTooltips() {
		keyboardFocus = false;
		for (const action of ['profile', 'pin'] as const) {
			tooltipIntent[action].keyboardFocus = false;
			tooltipIntent[action].hovered = false;
			tooltipOpen[action] = false;
		}
	}

	function setTooltipOpen(action: Action, open: boolean) {
		const intent = tooltipIntent[action];
		tooltipOpen[action] = open && (intent.hovered || intent.keyboardFocus);
	}

	onMount(() => {
		const keydown = (event: KeyboardEvent) => {
			keyboardFocus = event.key === 'Tab' && !event.altKey && !event.ctrlKey && !event.metaKey;
		};
		const pointerdown = () => {
			keyboardFocus = false;
			tooltipIntent.profile.keyboardFocus = false;
			tooltipIntent.pin.keyboardFocus = false;
		};
		document.addEventListener('keydown', keydown, true);
		document.addEventListener('pointerdown', pointerdown, true);
		return () => {
			document.removeEventListener('keydown', keydown, true);
			document.removeEventListener('pointerdown', pointerdown, true);
		};
	});
</script>

<svelte:window onblur={clearTooltips} />

{#snippet actionButton(
	action: Action,
	label: string,
	tooltip: string,
	onclick: () => void,
	pressed?: boolean
)}
	<Tooltip.Root bind:open={() => tooltipOpen[action], (open) => setTooltipOpen(action, open)}>
		<Tooltip.Trigger>
			{#snippet child({ props })}
				{@const triggerProps = props as HTMLAttributes<HTMLElement>}
				<Button
					{...props}
					variant="ghost"
					size="icon"
					class="text-muted-foreground hover:text-foreground aria-pressed:bg-accent aria-pressed:text-foreground size-7 focus-visible:ring-offset-0 focus-visible:ring-inset [&_svg]:size-3.5"
					data-tauri-drag-region="false"
					aria-label={label}
					aria-pressed={pressed}
					onfocus={(event) => {
						const intent = tooltipIntent[action];
						intent.keyboardFocus = keyboardFocus;
						keyboardFocus = false;
						if (intent.keyboardFocus) triggerProps.onfocus?.call(event.currentTarget, event);
					}}
					onblur={(event) => {
						tooltipIntent[action].keyboardFocus = false;
						triggerProps.onblur?.call(event.currentTarget, event);
					}}
					onpointerenter={(event) => {
						tooltipIntent[action].hovered = event.pointerType !== 'touch';
						triggerProps.onpointerenter?.call(event.currentTarget, event);
					}}
					onpointermove={(event) => {
						tooltipIntent[action].hovered = event.pointerType !== 'touch';
						triggerProps.onpointermove?.call(event.currentTarget, event);
					}}
					onpointerleave={(event) => {
						tooltipIntent[action].hovered = false;
						triggerProps.onpointerleave?.call(event.currentTarget, event);
					}}
					onclick={(event) => {
						triggerProps.onclick?.call(event.currentTarget, event);
						onclick();
					}}
				>
					{#if action === 'profile'}
						<ExternalLink class="size-3.5" aria-hidden="true" />
					{:else if cardState.pinned}
						<PinOff class="size-3.5" aria-hidden="true" />
					{:else}
						<Pin class="size-3.5" aria-hidden="true" />
					{/if}
				</Button>
			{/snippet}
		</Tooltip.Trigger>
		<Tooltip.Content role="tooltip">{tooltip}</Tooltip.Content>
	</Tooltip.Root>
{/snippet}

<Tooltip.Provider delayDuration={150}>
	<ChatTooltipHost delayDuration={150}>
		<section
			class={cn(
				'bg-background text-foreground relative flex h-full min-h-0 flex-col',
				cardState.chrome === 'compact' &&
					!cardState.native_frame &&
					'after:border-border after:pointer-events-none after:absolute after:inset-0 after:border'
			)}
			aria-label="User profile"
			data-user-card
		>
			<header
				bind:this={header}
				class="bg-sidebar border-border flex h-8 shrink-0 cursor-move items-center gap-2 border-b pr-0.5 pl-4 select-none"
				data-tauri-drag-region="deep"
				aria-label="Window controls"
			>
				<p
					class="text-muted-foreground min-w-0 flex-1 truncate text-xs"
					title={`#${cardState.channel_login}`}
					data-user-card-channel
				>
					#{cardState.channel_login}
				</p>
				<div class="flex shrink-0 items-center gap-0.5">
					{#if user.profileUrl}
						{@render actionButton('profile', 'Open profile', 'Open profile', onprofile)}
					{/if}
					{#if closeOnUnfocus}
						{@render actionButton(
							'pin',
							cardState.pinned ? 'Unpin user card' : 'Pin user card',
							cardState.pinned ? 'Unpin to close on unfocus' : 'Keep this card open',
							() => onpin(!cardState.pinned),
							cardState.pinned
						)}
					{/if}
					{#if cardState.chrome === 'compact'}
						<Button
							variant="ghost"
							size="icon"
							class="text-muted-foreground hover:text-foreground size-7 focus-visible:ring-offset-0 focus-visible:ring-inset [&_svg]:size-3.5"
							data-tauri-drag-region="false"
							aria-label="Close user card"
							onclick={onclose}
						>
							<X aria-hidden="true" />
						</Button>
					{/if}
				</div>
			</header>
			<div class="max-h-[60%] shrink-0 overflow-y-auto" data-user-card-scroll>
				<div bind:this={details} class="flex flex-col gap-3 p-4" data-user-card-details>
					<div class="flex items-start gap-3" data-user-card-summary>
						<Avatar.Root class="size-12 shrink-0">
							<Avatar.Image src={user.profileImageUrl ?? undefined} alt="" />
							<Avatar.Fallback>
								<UserRound class="text-muted-foreground size-6" aria-hidden="true" />
							</Avatar.Fallback>
						</Avatar.Root>
						<div class="min-w-0">
							<h1 class="text-base font-semibold wrap-anywhere">
								{user.displayName || user.login}
							</h1>
							<p
								class="text-muted-foreground text-xs wrap-anywhere"
								style:color={loginColor}
								data-user-card-login
							>
								@{user.login}
							</p>
							{#if badges?.length}
								<div class="mt-2 flex flex-wrap items-center gap-1.5" aria-label="Channel badges">
									{#each badges as badge (`${badge.set_id}:${badge.id}`)}<Badge
											badge_ref={badge}
											sizePx={20}
										/>{/each}
								</div>
							{/if}
						</div>
					</div>
					{#if cardState.profile_status === 'loading'}
						<p class="text-muted-foreground text-xs" role="status">Loading profile…</p>
					{:else if cardState.profile_status === 'error' || cardState.profile_status === 'unavailable'}
						<div class="space-y-1">
							<p class="text-muted-foreground text-xs" role="status">
								{cardState.profile_status === 'unavailable'
									? 'This Twitch profile is unavailable.'
									: (cardState.error ?? 'Could not load this profile.')}
							</p>
							<Button variant="link" size="sm" class="h-6 px-0 text-xs" onclick={onretry}>
								Retry
							</Button>
						</div>
					{/if}
				</div>
			</div>
			<div class="border-border flex min-h-0 flex-1 flex-col border-t" data-user-card-history>
				<div
					bind:this={historyHeader}
					class="border-border/60 flex shrink-0 items-center justify-between border-b px-4 py-1.5 text-xs"
				>
					<span class="text-muted-foreground font-medium">Messages</span>
					<span class="text-muted-foreground tabular-nums" data-user-card-history-count>
						{historyCountLabel}
					</span>
				</div>
				<div
					bind:this={historyBody}
					class="flex min-h-0 flex-1 flex-col p-2"
					data-user-card-history-body
				>
					<div class="relative min-h-0 flex-1 overflow-hidden rounded-md">
						<ChatTimeline
							bind:this={timeline}
							provider={cardState.provider}
							{users}
							{chatSettings}
							{emoteSettings}
							{translationLayout}
							{translateDeletedMessages}
							{onactivate}
							showAuthor={false}
							showBadges={false}
							showHistoryDivider={false}
							alternateByPosition={true}
							centerSystemMessages={false}
							ignoreUnknownTranslations={true}
							compactJumpButton={true}
							hideScrollbar={hideHistoryScrollbar}
							ariaLabel="Channel messages"
							{onLoadOlder}
							{initialHistoryLimit}
							onContentChange={handleHistoryChange}
							onHistoryMetaChange={handleHistoryMetaChange}
						>
							{#snippet empty()}
								{#if historyError}
									<div class="space-y-1 px-2 py-1.5" data-user-card-history-error>
										<p class="text-muted-foreground text-xs" role="alert">{historyError}</p>
										{#if onhistoryretry}
											<Button
												variant="link"
												size="sm"
												class="h-6 px-0 text-xs"
												onclick={onhistoryretry}
											>
												Retry
											</Button>
										{/if}
									</div>
								{:else if historyLoading || historyMeta.loadingOlder}
									<p
										class="text-muted-foreground px-2 py-1.5 text-xs"
										role="status"
										data-user-card-history-empty
									>
										Loading messages…
									</p>
								{:else}
									<p class="text-muted-foreground px-2 py-1.5 text-xs" data-user-card-history-empty>
										{historyMeta.persistenceActive
											? `No messages in #${cardState.channel_login} yet.`
											: `No messages in #${cardState.channel_login} yet this session.`}
									</p>
								{/if}
							{/snippet}
						</ChatTimeline>
					</div>
				</div>
			</div>
		</section>
	</ChatTooltipHost>
</Tooltip.Provider>
