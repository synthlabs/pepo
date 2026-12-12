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
	import { usersStore } from '$lib/stores/users.svelte';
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

	const user = $derived(
		cardState
			? usersStore.ref(cardState.provider, {
					userId: cardState.user_id,
					login: cardState.login,
					displayName: cardState.display_name,
					profileUrl: cardState.profile_url
				})
			: null
	);
	const windowTitle = $derived(
		cardState && user ? `${user.displayName || user.login} #${cardState.channel_login}` : null
	);
	const historyTargetKey = $derived(
		cardState && user
			? `${cardState.provider}:${cardState.channel_id}:${cardState.channel_login}:${user.userId ?? ''}:${user.login}`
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

	function startHistoryFeed(
		state: UserCardState,
		target: { user_id: string | null; login: string },
		key: string
	): Promise<void> {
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
			target,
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
		// Individual singletons already capture initialization errors; fall back to defaults.
		await Promise.allSettled([appSettings.initialized, usersStore.initialized]);
		await tick();
		if (cardState && user && historyTargetKey && activeHistoryKey !== historyTargetKey) {
			await startHistoryFeed(
				cardState,
				{ user_id: user.userId, login: user.login },
				historyTargetKey
			);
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
		const title = windowTitle;
		if (!title) return;
		void getCurrentWindow()
			.setTitle(title)
			.catch((failure) => {
				appErrors.capture(failure, {
					source: 'user-card.title',
					title: 'Could not update user card title'
				});
			});
	});

	$effect(() => {
		const key = historyTargetKey;
		if (!key) return;
		untrack(() => {
			if (!windowReady || !cardState || !user || key === activeHistoryKey) return;
			void startHistoryFeed(cardState, { user_id: user.userId, login: user.login }, key);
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
	<title
		>{cardState && user ? `${user.displayName || user.login} — Pepo` : 'User card — Pepo'}</title
	>
</svelte:head>

<div class="h-dvh min-h-0 overflow-hidden">
	{#if cardState && user}
		<UserCard
			bind:this={card}
			state={cardState}
			{user}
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
				const url = user?.profileUrl;
				if (url) void perform(() => openUrl(url));
			}}
			onactivate={(target) => {
				if (cardState) void openUserCard(cardState.provider, target);
			}}
			onhistoryretry={() => {
				if (cardState && user && historyTargetKey) {
					void startHistoryFeed(
						cardState,
						{ user_id: user.userId, login: user.login },
						historyTargetKey
					);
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
