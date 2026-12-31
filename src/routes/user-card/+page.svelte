<script lang="ts">
	import { onDestroy, onMount, tick, untrack } from 'svelte';
	import { getCurrentWindow } from '@tauri-apps/api/window';
	import { openUrl } from '@tauri-apps/plugin-opener';
	import {
		commands,
		type BadgeRef,
		type HistoryCursor,
		type UserCardState
	} from '#lib/bindings.ts';
	import { loadOlderUserHistory, openUserHistoryFeed } from '#lib/chat/feed.ts';
	import { openUserCard } from '#lib/chat/user-card.ts';
	import { UserCardSession } from '#lib/chat/user-card-session.ts';
	import UserCard from '#lib/components/chat/user-card.svelte';
	import { Button } from '#lib/components/ui/button/index.ts';
	import { getNormalizedAppSettings, appSettings } from '#lib/stores/settings.svelte.ts';
	import { createLocalUsersStore, type UserRef } from '#lib/stores/users.svelte.ts';
	import { appErrors } from '#lib/errors/controller.ts';

	type CommandResult<T, E> = { status: 'ok'; data: T } | { status: 'error'; error: E };

	let cardState = $state<UserCardState | null>(null);
	let error = $state<string | null>(null);
	let historyLoading = $state(true);
	let historyError = $state<string | null>(null);
	let normalizedAppSettings = $derived(getNormalizedAppSettings());
	let chatSettings = $derived(normalizedAppSettings.chat);
	let emoteSettings = $derived(normalizedAppSettings.emotes);
	let translationLayout = $derived(normalizedAppSettings.translation.layout);
	let translateDeletedMessages = $derived(
		normalizedAppSettings.translation.translate_deleted_messages
	);
	let closeOnUnfocus = $derived(chatSettings.user_card_close_on_unfocus);
	let session: UserCardSession;
	let card = $state<UserCard>();
	let errorContent = $state<HTMLDivElement>();

	let historyFeed: ReturnType<typeof openUserHistoryFeed> | undefined;
	let activeHistoryKey: string | null = null;
	let historyGeneration = 0;
	let windowReady = false;
	let canAutoGrow = true;
	let pendingAutoGrow = false;
	let autoGrowing = $state(false);
	let autoGrowQueued = false;
	let autoGrowToken = 0;
	let autoGrowFrame: number | undefined;
	let destroyed = false;

	const cardUsers = createLocalUsersStore();
	const user = $derived.by<UserRef | null>(() => {
		const state = cardState;
		if (!state) return null;
		return {
			userId: state.user_id,
			login: state.login,
			displayName: state.display_name || state.login,
			color: state.color,
			profileImageUrl: state.profile_image_url,
			profileUrl: state.profile_url,
			badges: (channelId: string) => (channelId === state.channel_id ? state.badges : null)
		};
	});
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

	const loadOlderHistory = (beforeCursor: HistoryCursor, limit: number) => {
		if (!cardState || !user) {
			return Promise.reject(new Error('User card is not ready.'));
		}
		return loadOlderUserHistory({
			scope: {
				type: 'channel',
				provider: cardState.provider,
				channel_id: cardState.channel_id,
				channel_login: cardState.channel_login
			},
			target: { user_id: user.userId, login: user.login },
			before_cursor: beforeCursor,
			limit
		});
	};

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
		pendingAutoGrow = false;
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
		if (destroyed || !canAutoGrow) return;
		if (!windowReady) {
			pendingAutoGrow = true;
			return;
		}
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
		if (!appSettings.ready) {
			// Individual singletons already capture initialization errors; fall back to defaults.
			await Promise.allSettled([appSettings.initialized]);
		}
		await tick();
		if (cardState && user && historyTargetKey && activeHistoryKey !== historyTargetKey) {
			void startHistoryFeed(
				cardState,
				{ user_id: user.userId, login: user.login },
				historyTargetKey
			);
		}
		const height =
			card?.measureContentHeight() ?? errorContent?.getBoundingClientRect().height ?? 120;
		canAutoGrow = unwrap(await commands.readyUserCard(height));
		windowReady = true;
		if (cardState && user && historyTargetKey && activeHistoryKey !== historyTargetKey) {
			void startHistoryFeed(
				cardState,
				{ user_id: user.userId, login: user.login },
				historyTargetKey
			);
		} else if (pendingAutoGrow && canAutoGrow) {
			pendingAutoGrow = false;
			requestAutoGrow();
		}
	}

	async function showErrorWindow() {
		await tick();
		const height = errorContent?.getBoundingClientRect().height ?? 120;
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
			if (!windowReady) await perform(showErrorWindow);
		}
	}

	$effect(() => {
		if (!cardState?.user_id) {
			cardUsers.state.obj = { providers: {} };
			return;
		}
		const badges: Record<string, BadgeRef[]> = {};
		if (cardState.badges) badges[cardState.channel_id] = cardState.badges;
		cardUsers.state.obj = {
			providers: {
				[cardState.provider]: {
					users: {
						[cardState.user_id]: {
							user_id: cardState.user_id,
							login: cardState.login,
							display_name: cardState.display_name || cardState.login,
							color: cardState.color,
							profile_image_url: cardState.profile_image_url,
							profile_url: cardState.profile_url,
							badges
						}
					},
					logins: { [cardState.login.toLowerCase()]: cardState.user_id }
				}
			}
		};
	});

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
				ready,
				onError: (failure) => {
					error = 'Could not load this user card.';
					appErrors.capture(failure, { source: 'user-card.load', title: error });
				}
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
			users={cardUsers.store}
			{closeOnUnfocus}
			{chatSettings}
			{emoteSettings}
			{translationLayout}
			{translateDeletedMessages}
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
			onLoadOlder={loadOlderHistory}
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
