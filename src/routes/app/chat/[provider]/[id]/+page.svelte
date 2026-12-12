<script lang="ts">
	import { slide } from 'svelte/transition';
	import { quadInOut } from 'svelte/easing';
	import { onDestroy, onMount, tick } from 'svelte';
	import { MediaQuery } from 'svelte/reactivity';
	import { page } from '$app/state';
	import CircleAlert from '@lucide/svelte/icons/circle-alert';
	import Smile from '@lucide/svelte/icons/smile';
	import {
		commands,
		type ChatRoomInfo,
		type Emote as EmoteType,
		type MentionSuggestion
	} from '$lib/bindings.ts';
	import ChatTimeline from '$lib/components/chat/chat-timeline.svelte';
	import ChatTooltipHost from '$lib/components/chat/chat-tooltip-host.svelte';
	import EmotePicker from '$lib/components/chat/+emote-picker.svelte';
	import MentionPicker from '$lib/components/chat/mention-picker.svelte';
	import * as Tooltip from '$lib/components/ui/tooltip';
	import { parseColonMacro } from '$lib/chat/colon-macro';
	import {
		applyMentionCompletion,
		parseMentionQuery,
		type MentionQueryMatch
	} from '$lib/chat/mention-macro';
	import { openRoomFeed } from '$lib/chat/feed';
	import { ComposerDiagnostics } from '$lib/chat/send-diagnostics';
	import { captureChatSendError } from '$lib/chat/send-errors';
	import { openUserCard } from '$lib/chat/user-card';
	import { authState } from '$lib/stores/auth.svelte';
	import { getNormalizedAppSettings } from '$lib/stores/settings.svelte';
	import { cn } from '$lib/utils';
	import Logger from '$utils/log';

	const MAX_MESSAGE_LENGTH = 500;
	const COUNTER_THRESHOLD = 400;
	const MENTION_MIN_CHARS = 1;
	const MENTION_RESULT_LIMIT = 10;
	const reducedMotion = new MediaQuery('(prefers-reduced-motion: reduce)');

	let timeline = $state<ChatTimeline>();
	let chatInputEl = $state<HTMLInputElement>();
	let channel_name: string = $derived(page.params.id ?? '');
	let provider = $derived(page.params.provider ?? '');
	let chatInput = $state('');
	const composerDiagnostics = new ComposerDiagnostics();
	let hasInput = $derived(chatInput.length > 0);
	let showCounter = $derived(chatInput.length >= COUNTER_THRESHOLD);
	let errorState = $state({ active: false, msg: '' });
	let sendPending = $state(false);
	let messageErrorTimer: ReturnType<typeof setTimeout> | undefined;
	let channelInfo = $state({} as ChatRoomInfo);
	let username = $derived(
		authState.obj.phase === 'authorized' && authState.obj.token ? authState.obj.token.login : null
	);
	let authUserId = $derived(
		authState.obj.phase === 'authorized' && authState.obj.token ? authState.obj.token.user_id : null
	);
	let normalizedAppSettings = $derived(getNormalizedAppSettings());
	let chatSettings = $derived(normalizedAppSettings.chat);
	let emoteSettings = $derived(normalizedAppSettings.emotes);

	// Emote picker state
	let emotePickerVisible = $state(false);
	let emoteResults: EmoteType[] = $state([]);
	let selectedEmoteIndex = $state(0);
	let pickerOpenedByButton = $state(false);
	let dismissedQuery = $state('');
	let emoteSearchQuery = $state('');
	let searchDebounceTimer: ReturnType<typeof setTimeout> | undefined;

	// Mention autocomplete state
	let activeMention = $state<MentionQueryMatch | null>(null);
	let mentionResults: MentionSuggestion[] = $state([]);
	let selectedMentionIndex = $state(0);
	let mentionPickerVisible = $state(false);
	let dismissedMention = $state<{ start: number; query: string } | null>(null);
	let mentionRequestId = 0;

	let roomFeed: ReturnType<typeof openRoomFeed> | undefined;
	let destroyed = false;

	onMount(async () => {
		roomFeed = openRoomFeed({ provider, login: channel_name }, (frame) => {
			if (frame.event.type === 'unavailable') {
				showMessageError(frame.event.error);
				return;
			}
			timeline?.applyFrame(frame);
		});
		try {
			const info = await roomFeed.ready;
			if (!destroyed) channelInfo = info;
		} catch (error) {
			if (!destroyed) showMessageError(String(error));
		}
	});

	onDestroy(() => {
		destroyed = true;
		clearTimeout(messageErrorTimer);
		clearTimeout(searchDebounceTimer);
		roomFeed?.dispose();
	});

	const submitForm = async (event: SubmitEvent) => {
		event.preventDefault();
		if (sendPending) {
			showMessageError(
				'Your previous message is still sending. Please wait before submitting another.'
			);
			return;
		}
		if (!hasInput) {
			showMessageError('Message cannot be empty');
			return;
		}

		const message = chatInput;
		const channel = channel_name;
		const broadcasterId = channelInfo.broadcaster_id;
		const attempt = composerDiagnostics.begin(message, channel, broadcasterId, Logger);
		sendPending = true;
		chatInput = '';
		closeMentionPicker();
		dismissedMention = null;
		try {
			const result = await commands.sendChatMessage(
				provider,
				broadcasterId,
				message,
				attempt.diagnostics
			);
			if (result.status === 'error') {
				attempt.failed(result.error, 'returned');
				const feedback = captureChatSendError(
					channel,
					result.error,
					attempt.diagnostics.attempt_id
				);
				if (feedback && !destroyed) showMessageError(feedback);
			} else {
				attempt.sent();
				Logger.debug('message sent');
			}
		} catch (error) {
			attempt.failed(error, 'invoke');
			captureChatSendError(channel, error, attempt.diagnostics.attempt_id);
		} finally {
			if (!destroyed) sendPending = false;
		}
	};

	const showMessageError = (msg: string, timeout = 5000) => {
		if (destroyed) return;
		clearTimeout(messageErrorTimer);
		errorState.msg = msg;
		errorState.active = true;
		messageErrorTimer = setTimeout(() => {
			errorState.active = false;
			errorState.msg = '';
		}, timeout);
	};

	let colonMatch = $derived(
		emoteSettings.autocomplete_enabled
			? parseColonMacro(chatInput, emoteSettings.autocomplete_min_chars)
			: null
	);

	// React to colon match changes
	$effect(() => {
		if (pickerOpenedByButton) return;
		// only run the search if it's not an input that was dismissed by the user
		if (colonMatch && colonMatch !== dismissedQuery) {
			clearTimeout(searchDebounceTimer);
			const query = colonMatch;
			searchDebounceTimer = setTimeout(async () => {
				const result = await commands.searchEmotes(
					query,
					channelInfo.broadcaster_id,
					emoteSettings.autocomplete_result_limit
				);
				if (result.status === 'ok' && colonMatch === query) {
					emoteResults = result.data;
					selectedEmoteIndex = 0;
					emotePickerVisible = emoteResults.length > 0;
				}
			}, emoteSettings.search_debounce_ms);
		} else if (!colonMatch) {
			emotePickerVisible = false;
			emoteResults = [];
		}
	});

	// Reset dismissed query when user types past it
	$effect(() => {
		if (!colonMatch || (dismissedQuery && !colonMatch.startsWith(dismissedQuery))) {
			dismissedQuery = '';
		}
	});

	// Button-mode search: debounced query into searchEmotes
	$effect(() => {
		if (!pickerOpenedByButton) return;
		const query = emoteSearchQuery;
		clearTimeout(searchDebounceTimer);
		searchDebounceTimer = setTimeout(async () => {
			const result = await commands.searchEmotes(
				query,
				channelInfo.broadcaster_id,
				emoteSettings.picker_result_limit
			);
			if (result.status === 'ok' && emoteSearchQuery === query && pickerOpenedByButton) {
				emoteResults = result.data;
				selectedEmoteIndex = 0;
			}
		}, emoteSettings.search_debounce_ms);
	});

	const insertEmote = (emote: EmoteType, method: 'keyboard' | 'mouse' = 'mouse') => {
		const mode = !pickerOpenedByButton && colonMatch ? 'colon' : 'picker';
		const next =
			!pickerOpenedByButton && colonMatch
				? chatInput.substring(0, chatInput.lastIndexOf(':')) + emote.name + ' '
				: chatInput + (chatInput.endsWith(' ') || chatInput === '' ? '' : ' ') + emote.name + ' ';
		emotePickerVisible = false;
		pickerOpenedByButton = false;
		emoteSearchQuery = '';
		selectedEmoteIndex = 0;
		if (next.length > MAX_MESSAGE_LENGTH) {
			showMessageError(`Message cannot exceed ${MAX_MESSAGE_LENGTH} characters`);
			return;
		}
		chatInput = next;
		composerDiagnostics.inserted(emote, mode, method, next);
	};

	const closeMentionPicker = (clearActive = true) => {
		mentionRequestId += 1;
		mentionPickerVisible = false;
		mentionResults = [];
		selectedMentionIndex = 0;
		if (clearActive) activeMention = null;
	};

	$effect(() => {
		if (!chatSettings.mention_autocomplete_enabled) {
			closeMentionPicker();
			dismissedMention = null;
		}
	});

	const handleChatInput = (event: Event) => {
		const input = event.currentTarget as HTMLInputElement;
		composerDiagnostics.inputChanged(input.value);
		if (!chatSettings.mention_autocomplete_enabled) {
			closeMentionPicker();
			dismissedMention = null;
			return;
		}
		const start = input.selectionStart;
		const end = input.selectionEnd;
		const match =
			start !== null && start === end
				? parseMentionQuery(input.value, start, MENTION_MIN_CHARS)
				: null;
		if (!match) {
			closeMentionPicker();
			dismissedMention = null;
			return;
		}
		if (
			dismissedMention &&
			(dismissedMention.start !== match.start || !match.query.startsWith(dismissedMention.query))
		) {
			dismissedMention = null;
		}
		activeMention = match;
		if (
			dismissedMention &&
			dismissedMention.start === match.start &&
			dismissedMention.query === match.query
		) {
			closeMentionPicker(false);
			return;
		}
		if (pickerOpenedByButton) {
			emotePickerVisible = false;
			pickerOpenedByButton = false;
			emoteSearchQuery = '';
		}
		const requestId = ++mentionRequestId;
		const currentProvider = provider;
		const broadcasterId = channelInfo.broadcaster_id ?? '';
		const currentUserId = authUserId;
		const currentUsername = username;
		void commands
			.searchMentionUsers(
				currentProvider,
				broadcasterId,
				match.query,
				currentUserId,
				currentUsername,
				MENTION_RESULT_LIMIT
			)
			.then((result) => {
				if (
					destroyed ||
					requestId !== mentionRequestId ||
					!chatSettings.mention_autocomplete_enabled ||
					activeMention?.start !== match.start ||
					activeMention?.end !== match.end ||
					activeMention?.query !== match.query
				) {
					return;
				}
				if (result.status === 'ok') {
					mentionResults = result.data;
					selectedMentionIndex = 0;
					mentionPickerVisible = mentionResults.length > 0;
				} else {
					mentionResults = [];
					mentionPickerVisible = false;
				}
			})
			.catch(() => {
				if (requestId === mentionRequestId && !destroyed) {
					mentionResults = [];
					mentionPickerVisible = false;
				}
			});
	};

	const syncOpenMentionCaret = () => {
		if (!mentionPickerVisible || !activeMention || !chatInputEl) return;
		const start = chatInputEl.selectionStart;
		const end = chatInputEl.selectionEnd;
		if (start === null || start !== end || start !== activeMention.end) {
			closeMentionPicker();
		}
	};

	const insertMention = (suggestion: MentionSuggestion) => {
		if (!activeMention) return;
		const next = applyMentionCompletion(chatInput, activeMention, suggestion.user.login);
		closeMentionPicker();
		dismissedMention = null;
		if (next.value.length > MAX_MESSAGE_LENGTH) {
			showMessageError(`Message cannot exceed ${MAX_MESSAGE_LENGTH} characters`);
			return;
		}
		chatInput = next.value;
		composerDiagnostics.inputChanged(next.value);
		void tick().then(() => {
			if (destroyed || !chatInputEl) return;
			chatInputEl.focus();
			chatInputEl.setSelectionRange(next.caret, next.caret);
		});
	};

	const toggleEmotePicker = async () => {
		closeMentionPicker();
		if (emotePickerVisible && pickerOpenedByButton) {
			emotePickerVisible = false;
			pickerOpenedByButton = false;
			emoteSearchQuery = '';
			return;
		}

		pickerOpenedByButton = true;
		emoteSearchQuery = '';
		const result = await commands.searchEmotes(
			'',
			channelInfo.broadcaster_id,
			emoteSettings.picker_result_limit
		);
		if (result.status === 'ok') {
			emoteResults = result.data;
			selectedEmoteIndex = 0;
			emotePickerVisible = true;
		}
	};

	const handleKeydown = (event: KeyboardEvent) => {
		composerDiagnostics.key(event, {
			picker_visible: emotePickerVisible,
			result_count: emoteResults.length,
			selected_index: selectedEmoteIndex
		});
		if (mentionPickerVisible && mentionResults.length > 0) {
			if (event.isComposing) return;
			if (event.key === 'ArrowDown') {
				event.preventDefault();
				selectedMentionIndex = (selectedMentionIndex + 1) % mentionResults.length;
				return;
			}
			if (event.key === 'ArrowUp') {
				event.preventDefault();
				selectedMentionIndex =
					(selectedMentionIndex - 1 + mentionResults.length) % mentionResults.length;
				return;
			}
			if (event.key === 'Tab' || event.key === 'Enter') {
				event.preventDefault();
				insertMention(mentionResults[selectedMentionIndex]);
				return;
			}
			if (event.key === 'Escape') {
				event.preventDefault();
				if (activeMention) {
					dismissedMention = { start: activeMention.start, query: activeMention.query };
				}
				closeMentionPicker(false);
				return;
			}
		}
		if (!emotePickerVisible) return;

		if (event.key === 'Tab') {
			event.preventDefault();
			if (event.shiftKey) {
				selectedEmoteIndex = (selectedEmoteIndex - 1 + emoteResults.length) % emoteResults.length;
			} else {
				selectedEmoteIndex = (selectedEmoteIndex + 1) % emoteResults.length;
			}
		} else if (event.key === 'Enter') {
			event.preventDefault();
			insertEmote(emoteResults[selectedEmoteIndex], 'keyboard');
		} else if (event.key === 'Escape') {
			event.preventDefault();
			if (colonMatch) dismissedQuery = colonMatch;
			emotePickerVisible = false;
			pickerOpenedByButton = false;
			emoteSearchQuery = '';
		}
	};
</script>

<Tooltip.Provider delayDuration={200}>
	<ChatTooltipHost delayDuration={200}>
		<div class="flex h-full min-h-0 w-full flex-col flex-nowrap overflow-hidden">
			<div class="relative min-h-0 grow">
				<ChatTimeline
					bind:this={timeline}
					{provider}
					{chatSettings}
					{emoteSettings}
					stageInitialHistory
					translationLayout={normalizedAppSettings.translation.layout}
					onactivate={(target) => void openUserCard(provider, target)}
				/>
			</div>
			{#if errorState.active}
				<div
					transition:slide={{ easing: quadInOut, duration: reducedMotion.current ? 0 : 250 }}
					role="alert"
					data-chat-input-error
					class="bg-background flex shrink-0 items-start gap-2 px-3 py-2 text-left text-sm leading-5 text-red-700 dark:text-red-400"
				>
					<CircleAlert class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
					<span class="min-w-0 wrap-anywhere whitespace-pre-wrap">{errorState.msg}</span>
				</div>
			{/if}
			<div class="relative shrink-0 border-t">
				<MentionPicker
					suggestions={mentionResults}
					selectedIndex={selectedMentionIndex}
					visible={mentionPickerVisible}
					showLoginForDifferentDisplayName={chatSettings.show_login_for_different_display_name}
					onselect={insertMention}
				/>
				<EmotePicker
					emotes={emoteResults}
					selectedIndex={selectedEmoteIndex}
					onselect={insertEmote}
					visible={emotePickerVisible && !mentionPickerVisible}
					showSearch={pickerOpenedByButton}
					bind:searchQuery={emoteSearchQuery}
					onSearchKeydown={handleKeydown}
					columns={emoteSettings.picker_columns}
					maxHeightPx={emoteSettings.picker_max_height_px}
					emoteSizePx={emoteSettings.inline_emote_px}
				/>
				<form onsubmit={submitForm} aria-busy={sendPending} class="flex items-center">
					<input
						bind:this={chatInputEl}
						bind:value={chatInput}
						oninput={handleChatInput}
						onclick={syncOpenMentionCaret}
						onkeyup={(event) => {
							if (['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(event.key)) {
								syncOpenMentionCaret();
							}
						}}
						onblur={() => closeMentionPicker()}
						role={chatSettings.mention_autocomplete_enabled ? 'combobox' : undefined}
						aria-label="Chat message"
						aria-autocomplete={chatSettings.mention_autocomplete_enabled ? 'list' : undefined}
						aria-expanded={chatSettings.mention_autocomplete_enabled
							? mentionPickerVisible
							: undefined}
						aria-controls={mentionPickerVisible ? 'mention-suggestions' : undefined}
						maxlength={MAX_MESSAGE_LENGTH}
						onkeydown={handleKeydown}
						type="text"
						class="bg-background placeholder:text-muted-foreground h-full min-w-0 flex-1 p-3 text-sm outline-hidden focus:border-none focus:ring-0 disabled:cursor-not-allowed disabled:opacity-50"
						placeholder={username ? `Send message as ${username}` : 'Sign in to chat'}
					/>
					{#if showCounter}
						<span
							aria-live="polite"
							data-chat-counter
							class={cn(
								'shrink-0 px-2 text-xs tabular-nums',
								chatInput.length >= MAX_MESSAGE_LENGTH
									? 'text-destructive'
									: 'text-muted-foreground'
							)}
						>
							{chatInput.length}/{MAX_MESSAGE_LENGTH}
						</span>
					{/if}
					<button
						type="button"
						class="text-muted-foreground hover:text-foreground cursor-pointer p-2"
						onclick={toggleEmotePicker}
					>
						<Smile class="h-5 w-5" />
					</button>
				</form>
			</div>
		</div>
	</ChatTooltipHost>
</Tooltip.Provider>
