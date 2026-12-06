<script lang="ts">
	import { onDestroy, onMount, tick, untrack } from 'svelte';
	import { getCurrentWindow } from '@tauri-apps/api/window';
	import { openUrl } from '@tauri-apps/plugin-opener';
	import { commands, type UserCardState } from '$lib/bindings';
	import { openUserHistoryFeed } from '$lib/chat/feed';
	import { openUserCard } from '$lib/chat/user-card';
	import { UserCardSession } from '$lib/chat/user-card-session';
	import UserCard from '$lib/components/chat/user-card.svelte';
	import { Button } from '$lib/components/ui/button';
	import { getNormalizedAppSettings, appSettings } from '$lib/stores/settings.svelte';
	import { appErrors } from '$lib/errors/controller';

	type CommandResult<T, E> = { status: 'ok'; data: T } | { status: 'error'; error: E };

	let cardState = $state<UserCardState | null>(null);
	let error = $state<string | null>(null);
	let historyLoading = $state(true);
	let historyError = $state<string | null>(null);
	let normalizedAppSettings = $derived(getNormalizedAppSettings());
	let chatSettings = $derived(normalizedAppSettings.chat);
	let emoteSettings = $derived(normalizedAppSettings.emotes);
	let translationLayout = $derived(normalizedAppSettings.translation.layout);
	let closeOnUnfocus = $derived(chatSettings.user_card_close_on_unfocus);
	let session: UserCardSession;
	let card = $state<UserCard>();
	let errorContent = $state<HTMLDivElement>();

	let historyFeed: ReturnType<typeof openUserHistoryFeed> | undefined;
	let activeHistoryKey: string | null = null;
	let historyGeneration = 0;
	let windowReady = false;
	let canAutoGrow = true;
	let autoGrowing = $state(false);
	let autoGrowQueued = false;
	let autoGrowToken = 0;
	let autoGrowFrame: number | undefined;
	let destroyed = false;

	const historyTargetKey = $derived(
		cardState
			? `${cardState.provider}:${cardState.channel_id}:${cardState.channel_login}:${cardState.user.user_id}:${cardState.user.login}`
			: null
	);

	function unwrap<T>(result: CommandResult<T, string>): T {
		if (result.status === 'error') throw result.error;
		return result.data;
	}

	async function perform(action: () => Promise<unknown>) {
		try {
			await action();
		} catch (error) {
			appErrors.capture(error, {
				source: 'user-card.action',
				title: 'Could not complete user-card action'
			});
		}
	}

	function close() {
		void perform(() => getCurrentWindow().close());
	}

	function stopHistoryFeed() {
		historyGeneration += 1;
		historyFeed?.dispose();
		historyFeed = undefined;
		activeHistoryKey = null;
	}

	function startHistoryFeed(state: UserCardState, key: string): Promise<void> {
		stopHistoryFeed();
		activeHistoryKey = key;
		const generation = historyGeneration;
		historyLoading = true;
		historyError = null;
		card?.clearHistory();

		let resolveInitial: () => void = () => {};
		const initialSnapshot = new Promise<void>((resolve) => {
			resolveInitial = resolve;
		});
		let settled = false;
		const settle = () => {
			if (settled) return;
			settled = true;
			resolveInitial();
		};

		const feed = openUserHistoryFeed(
			{
				type: 'channel',
				provider: state.provider,
				channel_id: state.channel_id,
				channel_login: state.channel_login
			},
			{
				user_id: state.user.user_id || null,
				login: state.user.login
			},
			(frame) => {
				if (destroyed || generation !== historyGeneration) return;
				card?.applyHistoryFrame(frame);
				if (frame.event.type === 'snapshot' || frame.event.type === 'reset') {
					historyLoading = false;
					historyError = null;
					settle();
				}
			}
		);
		historyFeed = feed;
		void feed.ready.catch((failure) => {
			if (destroyed || generation !== historyGeneration) {
				settle();
				return;
			}
			historyLoading = false;
			historyError = 'Could not load channel messages.';
			appErrors.capture(failure, {
				source: 'user-card.history',
				title: 'Could not load channel messages'
			});
			settle();
		});
		return initialSnapshot;
	}

	function releaseAutoGrow(token: number) {
		if (autoGrowFrame !== undefined) cancelAnimationFrame(autoGrowFrame);
		if (typeof requestAnimationFrame === 'undefined') {
			if (!destroyed && token === autoGrowToken) autoGrowing = false;
			return;
		}
		autoGrowFrame = requestAnimationFrame(() => {
			autoGrowFrame = undefined;
			if (!destroyed && token === autoGrowToken) autoGrowing = false;
		});
	}

	function requestAutoGrow() {
		if (destroyed || !windowReady || !canAutoGrow) return;
		autoGrowToken += 1;
		autoGrowing = true;
		if (autoGrowFrame !== undefined) {
			cancelAnimationFrame(autoGrowFrame);
			autoGrowFrame = undefined;
		}
		if (autoGrowQueued) return;
		autoGrowQueued = true;
		void tick().then(async () => {
			autoGrowQueued = false;
			const activeToken = autoGrowToken;
			if (destroyed || !windowReady || !canAutoGrow || !card) {
				if (!destroyed && activeToken === autoGrowToken) autoGrowing = false;
				return;
			}
			try {
				const height = card.measureContentHeight();
				canAutoGrow = unwrap(await commands.resizeUserCard(height));
			} catch (failure) {
				appErrors.capture(failure, {
					source: 'user-card.resize',
					title: 'Could not resize user card'
				});
			} finally {
				releaseAutoGrow(activeToken);
			}
		});
	}

	async function ready() {
		try {
			await appSettings.initialized;
		} catch {
			// Already captured by appSettings singleton; fall back to defaults.
		}
		await tick();
		if (cardState && historyTargetKey && activeHistoryKey !== historyTargetKey) {
			await startHistoryFeed(cardState, historyTargetKey);
			await tick();
		}
		const height =
			card?.measureContentHeight() ?? errorContent?.getBoundingClientRect().height ?? 120;
		canAutoGrow = unwrap(await commands.readyUserCard(height));
		windowReady = true;
	}

	async function start() {
		error = null;
		try {
			await session.start();
		} catch (failure) {
			error = 'Could not load this user card.';
			appErrors.capture(failure, { source: 'user-card.load', title: error });
			await perform(ready);
		}
	}

	$effect(() => {
		const key = historyTargetKey;
		if (!key) return;
		untrack(() => {
			if (!windowReady || !cardState || key === activeHistoryKey) return;
			void startHistoryFeed(cardState, key);
		});
	});

	onMount(() => {
		const window = getCurrentWindow();
		session = new UserCardSession(
			{
				listen: (receive) =>
					window.listen<UserCardState>('user-card-state', ({ payload }) => receive(payload)),
				snapshot: async () => unwrap(await commands.getUserCardState()),
				ready
			},
			(value) => {
				cardState = value;
			}
		);
		void start();
		return () => session.stop();
	});

	onDestroy(() => {
		destroyed = true;
		if (autoGrowFrame !== undefined) cancelAnimationFrame(autoGrowFrame);
		stopHistoryFeed();
	});
</script>

<svelte:window
	onkeydown={(event) => {
		if (event.key === 'Escape') {
			event.preventDefault();
			close();
		}
	}}
/>

<svelte:head>
	<title>{cardState ? `${cardState.user.display_name} — Pepo` : 'User card — Pepo'}</title>
</svelte:head>

<div class="h-dvh min-h-0 overflow-hidden">
	{#if cardState}
		<UserCard
			bind:this={card}
			state={cardState}
			{closeOnUnfocus}
			{chatSettings}
			{emoteSettings}
			{translationLayout}
			{historyLoading}
			{historyError}
			hideHistoryScrollbar={autoGrowing}
			onclose={close}
			onpin={(pinned) => {
				void perform(async () => unwrap(await commands.setUserCardPinned(pinned)));
			}}
			onretry={() => {
				void perform(async () => unwrap(await commands.refreshUserCard()));
			}}
			onprofile={() => {
				const url = cardState?.profile_url;
				if (url) void perform(() => openUrl(url));
			}}
			onactivate={(target) => {
				if (cardState) void openUserCard(cardState.provider, target);
			}}
			onhistoryretry={() => {
				if (cardState && historyTargetKey) {
					void startHistoryFeed(cardState, historyTargetKey);
				}
			}}
			onhistorychange={(count) => {
				if (count > 0) requestAutoGrow();
			}}
		/>
	{:else if error}
		<div
			bind:this={errorContent}
			class="flex max-h-full flex-col items-start gap-3 overflow-y-auto p-5"
		>
			<p role="alert" class="text-sm">{error}</p>
			<div class="flex gap-2">
				<Button
					size="sm"
					onclick={() => {
						void start();
					}}
				>
					Retry
				</Button><Button size="sm" variant="outline" onclick={close}>Close</Button>
			</div>
		</div>
	{/if}
</div>
