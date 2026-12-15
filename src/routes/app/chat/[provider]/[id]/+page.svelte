<script lang="ts">
	import { slide } from 'svelte/transition';
	import { quadInOut } from 'svelte/easing';
	import { getContext, onDestroy, onMount, tick, untrack } from 'svelte';
	import { page } from '$app/state';
	import CircleAlert from '@lucide/svelte/icons/circle-alert';
	import Clock from '@lucide/svelte/icons/clock';
	import Smile from '@lucide/svelte/icons/smile';
	import {
		commands,
		type ChatRoomInfo,
		type ChatRoomRef,
		type ChatSendErrorKind,
		type Emote as EmoteType,
		type MentionSuggestion
	} from '$lib/bindings.ts';
	import ChatTimeline from '$lib/components/chat/chat-timeline.svelte';
	import ChatTooltipHost from '$lib/components/chat/chat-tooltip-host.svelte';
	import EmotePicker from '$lib/components/chat/+emote-picker.svelte';
	import MentionPicker from '$lib/components/chat/mention-picker.svelte';
	import * as Tooltip from '$lib/components/ui/tooltip';
	import {
		applyEmoteCompletion,
		parseBareEmoteQuery,
		parseColonQuery,
		type EmoteQueryMatch
	} from '$lib/chat/colon-macro';
	import { moveFocusRelative } from '$lib/chat/focus-navigation';
	import {
		applyMentionCompletion,
		parseMentionQuery,
		type MentionQueryMatch
	} from '$lib/chat/mention-macro';
	import { openRoomFeed } from '$lib/chat/feed';
	import {
		ComposerDiagnostics,
		type ComposerCompletionSnapshot,
		type EmoteCompletionMode
	} from '$lib/chat/send-diagnostics';
	import {
		captureChatSendError,
		formatCooldownMessage,
		type ChatSendFeedbackTone
	} from '$lib/chat/send-errors';
	import { openUserCard } from '$lib/chat/user-card';
	import { reducedMotion } from '$lib/motion.svelte';
	import {
		CONTENT_OVERLAY_CONTEXT,
		type AppOverlayPanel,
		type ContentOverlayController
	} from '$lib/overlay/content-overlay.svelte';
	import { authState } from '$lib/stores/auth.svelte';
	import { setLiveChatVisibility } from '$lib/stores/notifications.svelte';
	import { getNormalizedAppSettings } from '$lib/stores/settings.svelte';
	import { cn } from '$lib/utils';
	import Logger from '$utils/log';

	const MAX_MESSAGE_LENGTH = 500;
	const COUNTER_THRESHOLD = 400;
	const MENTION_MIN_CHARS = 1;
	const MENTION_RESULT_LIMIT = 10;

	let timeline = $state<ChatTimeline>();
	let chatInputEl = $state<HTMLInputElement>();
	let channel_name: string = $derived(page.params.id ?? '');
	let provider = $derived(page.params.provider ?? '');
	let chatInput = $state('');
	const composerDiagnostics = new ComposerDiagnostics();
	let hasInput = $derived(chatInput.length > 0);
	let showCounter = $derived(chatInput.length >= COUNTER_THRESHOLD);
	interface CooldownNotice {
		kind: ChatSendErrorKind;
		fallback: string;
		expiresAt: number;
	}

	let noticeState = $state<{
		active: boolean;
		msg: string;
		tone: ChatSendFeedbackTone;
		countdown: CooldownNotice | null;
	}>({
		active: false,
		msg: '',
		tone: 'error',
		countdown: null
	});
	let sendPending = $state(false);
	let messageErrorTimer: ReturnType<typeof setTimeout> | undefined;
	let cooldownTickTimer: ReturnType<typeof setInterval> | undefined;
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

	type EmotePickerSource = 'none' | 'button' | 'colon' | 'tab';

	interface InlineEmoteCycle {
		originalInput: string;
		originalCaret: number;
		rangeStart: number;
		currentEnd: number;
		matches: EmoteType[];
		index: number;
		previousCompletion: ComposerCompletionSnapshot;
	}

	// Emote completion & picker state
	let emotePickerVisible = $state(false);
	let emotePickerSource = $state<EmotePickerSource>('none');
	let emoteResults: EmoteType[] = $state([]);
	let selectedEmoteIndex = $state(0);
	let activeEmoteMatch = $state<EmoteQueryMatch | null>(null);
	let dismissedColon = $state<{ start: number; query: string } | null>(null);
	let emoteSearchQuery = $state('');
	let lastButtonSearchQuery = '';
	let searchDebounceTimer: ReturnType<typeof setTimeout> | undefined;
	let emoteRequestId = 0;
	let inlineEmoteCycle = $state<InlineEmoteCycle | null>(null);
	let tabSearchRequestId = 0;

	// Mention autocomplete state
	let activeMention = $state<MentionQueryMatch | null>(null);
	let mentionResults: MentionSuggestion[] = $state([]);
	let selectedMentionIndex = $state(0);
	let mentionPickerVisible = $state(false);
	let dismissedMention = $state<{ start: number; query: string } | null>(null);
	let mentionRequestId = 0;

	let roomFeed: ReturnType<typeof openRoomFeed> | undefined;
	let destroyed = false;
	const contentOverlay = getContext<ContentOverlayController<AppOverlayPanel> | undefined>(
		CONTENT_OVERLAY_CONTEXT
	);
	let timelineLiveEdge = $state(false);
	let reportedVisibilityKey: string | null = null;

	const reportLiveVisibility = (room: ChatRoomRef | null) => {
		const key = room ? `${room.provider}:${room.login}` : null;
		if (key === reportedVisibilityKey) return;
		reportedVisibilityKey = key;
		void setLiveChatVisibility(room);
	};

	$effect(() => {
		const visibleRoom =
			!destroyed && timelineLiveEdge && !contentOverlay?.visible && provider && channel_name
				? { provider, login: channel_name }
				: null;
		untrack(() => reportLiveVisibility(visibleRoom));
	});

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
		reportLiveVisibility(null);
		clearTimeout(messageErrorTimer);
		clearInterval(cooldownTickTimer);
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
		closeEmotePicker();
		dismissedColon = null;
		clearInlineEmoteCycle();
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
				if (feedback && !destroyed) {
					if (feedback.restoreDraft && chatInput === '') {
						chatInput = message;
						composerDiagnostics.inputChanged(message);
					}
					showMessageNotice(feedback.message, {
						tone: feedback.tone,
						countdown:
							feedback.retryAfterMs !== null
								? { kind: feedback.kind, retryAfterMs: feedback.retryAfterMs }
								: null
					});
				}
			} else {
				attempt.sent();
				if (!destroyed && noticeState.active && noticeState.tone === 'cooldown') {
					clearMessageNotice();
				}
				Logger.debug('message sent');
			}
		} catch (error) {
			attempt.failed(error, 'invoke');
			captureChatSendError(channel, error, attempt.diagnostics.attempt_id);
		} finally {
			if (!destroyed) sendPending = false;
		}
	};

	const clearMessageNotice = () => {
		clearTimeout(messageErrorTimer);
		clearInterval(cooldownTickTimer);
		messageErrorTimer = undefined;
		cooldownTickTimer = undefined;
		noticeState.active = false;
		noticeState.msg = '';
		noticeState.tone = 'error';
		noticeState.countdown = null;
	};

	const showMessageNotice = (
		msg: string,
		options: {
			tone?: ChatSendFeedbackTone;
			timeout?: number;
			countdown?: { kind: ChatSendErrorKind; retryAfterMs: number } | null;
		} = {}
	) => {
		if (destroyed) return;
		const { tone = 'error', timeout = 5000, countdown = null } = options;
		clearTimeout(messageErrorTimer);
		clearInterval(cooldownTickTimer);
		cooldownTickTimer = undefined;

		noticeState.tone = tone;
		noticeState.active = true;
		if (countdown && countdown.retryAfterMs > 0) {
			const expiresAt = Date.now() + countdown.retryAfterMs;
			noticeState.countdown = { kind: countdown.kind, fallback: msg, expiresAt };
			noticeState.msg = formatCooldownMessage(countdown.kind, countdown.retryAfterMs, msg);
			cooldownTickTimer = setInterval(() => {
				if (destroyed || !noticeState.countdown) {
					clearInterval(cooldownTickTimer);
					cooldownTickTimer = undefined;
					return;
				}
				const remainingMs = noticeState.countdown.expiresAt - Date.now();
				if (remainingMs <= 0) {
					clearMessageNotice();
					return;
				}
				noticeState.msg = formatCooldownMessage(
					noticeState.countdown.kind,
					remainingMs,
					noticeState.countdown.fallback
				);
			}, 250);
		} else {
			noticeState.countdown = null;
			noticeState.msg = msg;
		}
		messageErrorTimer = setTimeout(clearMessageNotice, timeout);
	};

	const showMessageError = (msg: string, timeout = 5000) => {
		showMessageNotice(msg, { tone: 'error', timeout });
	};

	const closeEmotePicker = (clearActive = true) => {
		clearTimeout(searchDebounceTimer);
		emoteRequestId += 1;
		emotePickerVisible = false;
		emotePickerSource = 'none';
		emoteResults = [];
		selectedEmoteIndex = 0;
		emoteSearchQuery = '';
		lastButtonSearchQuery = '';
		if (clearActive) activeEmoteMatch = null;
	};

	const clearInlineEmoteCycle = () => {
		tabSearchRequestId += 1;
		inlineEmoteCycle = null;
	};

	const restoreChatInputFocus = (caret: number) => {
		void tick().then(() => {
			if (destroyed || !chatInputEl) return;
			chatInputEl.focus();
			chatInputEl.setSelectionRange(caret, caret);
		});
	};

	$effect(() => {
		if (!emoteSettings.autocomplete_enabled && emotePickerSource === 'colon') {
			closeEmotePicker();
			dismissedColon = null;
		}
	});

	$effect(() => {
		if (!emoteSettings.tab_completion_enabled) {
			if (emotePickerSource === 'tab') closeEmotePicker();
			clearInlineEmoteCycle();
		}
	});

	$effect(() => {
		if (emoteSettings.tab_completion_mode !== 'picker' && emotePickerSource === 'tab') {
			closeEmotePicker();
		}
		if (emoteSettings.tab_completion_mode !== 'inline' && inlineEmoteCycle) {
			clearInlineEmoteCycle();
		}
	});

	// Button-mode search: debounced query into searchEmotes when query changes
	$effect(() => {
		if (emotePickerSource !== 'button') return;
		const query = emoteSearchQuery;
		if (query === lastButtonSearchQuery) return;
		lastButtonSearchQuery = query;
		clearTimeout(searchDebounceTimer);
		const requestId = ++emoteRequestId;
		searchDebounceTimer = setTimeout(async () => {
			const result = await commands.searchEmotes(
				query,
				channelInfo.broadcaster_id,
				emoteSettings.picker_result_limit
			);
			if (
				!destroyed &&
				requestId === emoteRequestId &&
				result.status === 'ok' &&
				emoteSearchQuery === query &&
				emotePickerSource === 'button'
			) {
				emoteResults = result.data;
				selectedEmoteIndex = 0;
			}
		}, emoteSettings.search_debounce_ms);
	});

	const scheduleCaretEmoteSearch = (source: 'colon' | 'tab', match: EmoteQueryMatch) => {
		clearTimeout(searchDebounceTimer);
		const requestId = ++emoteRequestId;
		const broadcasterId = channelInfo.broadcaster_id;
		const limit = emoteSettings.autocomplete_result_limit;
		searchDebounceTimer = setTimeout(async () => {
			const result = await commands.searchEmotes(match.query, broadcasterId, limit);
			if (
				destroyed ||
				requestId !== emoteRequestId ||
				mentionPickerVisible ||
				(source === 'colon' && !emoteSettings.autocomplete_enabled) ||
				(source === 'tab' &&
					(!emoteSettings.tab_completion_enabled ||
						emoteSettings.tab_completion_mode !== 'picker')) ||
				activeEmoteMatch?.start !== match.start ||
				activeEmoteMatch?.end !== match.end ||
				activeEmoteMatch?.query !== match.query
			) {
				return;
			}
			if (result.status === 'ok' && result.data.length > 0) {
				emotePickerSource = source;
				emoteResults = result.data;
				selectedEmoteIndex = 0;
				emotePickerVisible = true;
			} else {
				closeEmotePicker();
			}
		}, emoteSettings.search_debounce_ms);
	};

	const insertEmote = (emote: EmoteType, method: 'keyboard' | 'mouse' = 'mouse') => {
		const source = emotePickerSource;
		const match = activeEmoteMatch;
		const isCaretMatch = (source === 'colon' || source === 'tab') && match !== null;
		const mode: EmoteCompletionMode =
			source === 'colon' ? 'colon' : source === 'tab' ? 'tab_picker' : 'picker';
		const completion = isCaretMatch
			? applyEmoteCompletion(chatInput, match, emote.name)
			: {
					value:
						chatInput + (chatInput.endsWith(' ') || chatInput === '' ? '' : ' ') + emote.name + ' ',
					caret: 0
				};
		closeEmotePicker();
		dismissedColon = null;
		clearInlineEmoteCycle();
		if (completion.value.length > MAX_MESSAGE_LENGTH) {
			showMessageError(`Message cannot exceed ${MAX_MESSAGE_LENGTH} characters`);
			return;
		}
		chatInput = completion.value;
		composerDiagnostics.inserted(emote, mode, method, completion.value);
		if (isCaretMatch) {
			restoreChatInputFocus(completion.caret);
		}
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
		clearInlineEmoteCycle();
		composerDiagnostics.inputChanged(input.value);

		const start = input.selectionStart;
		const end = input.selectionEnd;
		const caret = start !== null && start === end ? start : null;

		let mentionMatched = false;
		if (!chatSettings.mention_autocomplete_enabled) {
			closeMentionPicker();
			dismissedMention = null;
		} else {
			const match = parseMentionQuery(input.value, caret, MENTION_MIN_CHARS);
			if (!match) {
				closeMentionPicker();
				dismissedMention = null;
			} else {
				mentionMatched = true;
				if (
					dismissedMention &&
					(dismissedMention.start !== match.start ||
						!match.query.startsWith(dismissedMention.query))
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
				} else {
					if (emotePickerSource !== 'none') {
						closeEmotePicker();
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
						.catch((err) => {
							console.warn('[DEBUG CATCH]', String(err), err?.stack);
							if (requestId === mentionRequestId && !destroyed) {
								mentionResults = [];
								mentionPickerVisible = false;
							}
						});
				}
			}
		}

		if (mentionMatched) return;
		if (emotePickerSource === 'button') return;

		const colonMatch = emoteSettings.autocomplete_enabled
			? parseColonQuery(input.value, caret, emoteSettings.autocomplete_min_chars)
			: null;

		if (colonMatch) {
			if (
				dismissedColon &&
				(dismissedColon.start !== colonMatch.start ||
					!colonMatch.query.startsWith(dismissedColon.query))
			) {
				dismissedColon = null;
			}
			activeEmoteMatch = colonMatch;
			if (
				dismissedColon &&
				dismissedColon.start === colonMatch.start &&
				dismissedColon.query === colonMatch.query
			) {
				closeEmotePicker(false);
				return;
			}
			scheduleCaretEmoteSearch('colon', colonMatch);
			return;
		}

		dismissedColon = null;

		if (emotePickerSource === 'tab') {
			const bareMatch =
				emoteSettings.tab_completion_enabled && emoteSettings.tab_completion_mode === 'picker'
					? parseBareEmoteQuery(input.value, caret, emoteSettings.autocomplete_min_chars)
					: null;
			if (bareMatch && activeEmoteMatch && bareMatch.start === activeEmoteMatch.start) {
				activeEmoteMatch = bareMatch;
				scheduleCaretEmoteSearch('tab', bareMatch);
			} else {
				closeEmotePicker();
			}
			return;
		}

		if (emotePickerSource === 'colon' || activeEmoteMatch) {
			closeEmotePicker();
		}
	};

	const syncOpenCaretCompletions = () => {
		if (!chatInputEl) return;
		const start = chatInputEl.selectionStart;
		const end = chatInputEl.selectionEnd;
		const collapsed = start !== null && start === end;
		if (mentionPickerVisible && activeMention && (!collapsed || start !== activeMention.end)) {
			closeMentionPicker();
		}
		if (
			(emotePickerSource === 'colon' || emotePickerSource === 'tab') &&
			activeEmoteMatch &&
			(!collapsed || start !== activeEmoteMatch.end)
		) {
			closeEmotePicker();
		}
		if (inlineEmoteCycle && (!collapsed || start !== inlineEmoteCycle.currentEnd)) {
			clearInlineEmoteCycle();
		}
	};

	const handleChatBlur = () => {
		closeMentionPicker();
		if (emotePickerSource === 'colon' || emotePickerSource === 'tab') {
			closeEmotePicker();
		}
		clearInlineEmoteCycle();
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
		restoreChatInputFocus(next.caret);
	};

	const toggleEmotePicker = async () => {
		closeMentionPicker();
		clearInlineEmoteCycle();
		if (emotePickerVisible && emotePickerSource === 'button') {
			closeEmotePicker();
			return;
		}

		clearTimeout(searchDebounceTimer);
		const requestId = ++emoteRequestId;
		emotePickerSource = 'button';
		activeEmoteMatch = null;
		emoteSearchQuery = '';
		lastButtonSearchQuery = '';
		const result = await commands.searchEmotes(
			'',
			channelInfo.broadcaster_id,
			emoteSettings.picker_result_limit
		);
		if (
			!destroyed &&
			requestId === emoteRequestId &&
			emotePickerSource === 'button' &&
			result.status === 'ok'
		) {
			emoteResults = result.data;
			selectedEmoteIndex = 0;
			emotePickerVisible = true;
		}
	};

	const triggerBareWordTabCompletion = async (
		match: EmoteQueryMatch,
		originValue: string,
		originCaret: number
	) => {
		const requestId = ++tabSearchRequestId;
		const broadcasterId = channelInfo.broadcaster_id;
		const limit = emoteSettings.autocomplete_result_limit;
		const mode = emoteSettings.tab_completion_mode;
		let result: Awaited<ReturnType<typeof commands.searchEmotes>>;
		try {
			result = await commands.searchEmotes(match.query, broadcasterId, limit);
		} catch {
			if (
				!destroyed &&
				requestId === tabSearchRequestId &&
				chatInputEl &&
				emoteSettings.tab_completion_no_match_behavior === 'move_focus'
			) {
				moveFocusRelative(chatInputEl, 1);
			}
			return;
		}
		if (
			destroyed ||
			requestId !== tabSearchRequestId ||
			mentionPickerVisible ||
			emotePickerVisible ||
			!emoteSettings.tab_completion_enabled ||
			emoteSettings.tab_completion_mode !== mode ||
			chatInput !== originValue ||
			!chatInputEl ||
			chatInputEl.selectionStart !== originCaret ||
			chatInputEl.selectionEnd !== originCaret
		) {
			return;
		}
		if (result.status !== 'ok' || result.data.length === 0) {
			if (emoteSettings.tab_completion_no_match_behavior === 'move_focus') {
				moveFocusRelative(chatInputEl, 1);
			}
			return;
		}
		if (mode === 'picker') {
			emotePickerSource = 'tab';
			activeEmoteMatch = match;
			emoteResults = result.data;
			selectedEmoteIndex = 0;
			emotePickerVisible = true;
			return;
		}
		const first = result.data[0];
		const next = applyEmoteCompletion(chatInput, match, first.name);
		if (next.value.length > MAX_MESSAGE_LENGTH) {
			showMessageError(`Message cannot exceed ${MAX_MESSAGE_LENGTH} characters`);
			return;
		}
		const previousCompletion = composerDiagnostics.snapshotCompletion();
		chatInput = next.value;
		inlineEmoteCycle = {
			originalInput: originValue,
			originalCaret: originCaret,
			rangeStart: match.start,
			currentEnd: next.caret,
			matches: result.data,
			index: 0,
			previousCompletion
		};
		composerDiagnostics.inserted(first, 'tab_inline', 'keyboard', next.value);
		restoreChatInputFocus(next.caret);
	};

	const cycleInlineEmote = (direction: 1 | -1) => {
		if (!inlineEmoteCycle) return;
		const { matches, index, rangeStart, currentEnd } = inlineEmoteCycle;
		const nextIndex = (index + direction + matches.length) % matches.length;
		const emote = matches[nextIndex];
		const next = applyEmoteCompletion(
			chatInput,
			{ start: rangeStart, end: currentEnd },
			emote.name
		);
		if (next.value.length > MAX_MESSAGE_LENGTH) {
			showMessageError(`Message cannot exceed ${MAX_MESSAGE_LENGTH} characters`);
			return;
		}
		chatInput = next.value;
		inlineEmoteCycle = {
			...inlineEmoteCycle,
			currentEnd: next.caret,
			index: nextIndex
		};
		composerDiagnostics.inserted(emote, 'tab_inline', 'keyboard', next.value);
		restoreChatInputFocus(next.caret);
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
		if (emotePickerVisible) {
			if (event.key === 'Tab' && emoteResults.length > 0) {
				event.preventDefault();
				if (event.shiftKey) {
					selectedEmoteIndex = (selectedEmoteIndex - 1 + emoteResults.length) % emoteResults.length;
				} else {
					selectedEmoteIndex = (selectedEmoteIndex + 1) % emoteResults.length;
				}
			} else if (event.key === 'Enter' && emoteResults.length > 0) {
				event.preventDefault();
				insertEmote(emoteResults[selectedEmoteIndex], 'keyboard');
			} else if (event.key === 'Escape') {
				event.preventDefault();
				if (emotePickerSource === 'colon' && activeEmoteMatch) {
					dismissedColon = { start: activeEmoteMatch.start, query: activeEmoteMatch.query };
				}
				closeEmotePicker();
			}
			return;
		}
		if (inlineEmoteCycle) {
			if (event.isComposing) return;
			if (event.key === 'Escape') {
				event.preventDefault();
				const { originalInput, originalCaret, previousCompletion } = inlineEmoteCycle;
				clearInlineEmoteCycle();
				chatInput = originalInput;
				composerDiagnostics.restoreCompletion(previousCompletion);
				restoreChatInputFocus(originalCaret);
				return;
			}
			if (event.key === 'Tab' && !event.ctrlKey && !event.metaKey && !event.altKey) {
				const start = chatInputEl?.selectionStart ?? null;
				const end = chatInputEl?.selectionEnd ?? null;
				if (start !== null && start === end && start === inlineEmoteCycle.currentEnd) {
					event.preventDefault();
					cycleInlineEmote(event.shiftKey ? -1 : 1);
					return;
				}
				clearInlineEmoteCycle();
			}
		}
		if (
			event.key === 'Tab' &&
			!event.shiftKey &&
			!event.ctrlKey &&
			!event.metaKey &&
			!event.altKey &&
			!event.isComposing &&
			emoteSettings.tab_completion_enabled &&
			chatInputEl
		) {
			const start = chatInputEl.selectionStart;
			const end = chatInputEl.selectionEnd;
			const caret = start !== null && start === end ? start : null;
			const match = parseBareEmoteQuery(chatInput, caret, emoteSettings.autocomplete_min_chars);
			if (match && caret !== null) {
				event.preventDefault();
				void triggerBareWordTabCompletion(match, chatInput, caret);
			}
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
					onLiveEdgeChange={(atLiveEdge) => {
						timelineLiveEdge = atLiveEdge;
					}}
				/>
			</div>
			{#if noticeState.active}
				<div
					transition:slide={{ easing: quadInOut, duration: reducedMotion.active ? 0 : 250 }}
					role={noticeState.tone === 'cooldown' ? 'status' : 'alert'}
					data-chat-input-error
					data-chat-input-tone={noticeState.tone}
					class={cn(
						'bg-background flex shrink-0 items-start gap-2 px-3 py-2 text-left text-sm leading-5',
						noticeState.tone === 'cooldown'
							? 'text-amber-800 dark:text-amber-400'
							: 'text-red-700 dark:text-red-400'
					)}
				>
					{#if noticeState.tone === 'cooldown'}
						<Clock class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
					{:else}
						<CircleAlert class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
					{/if}
					<span
						class={cn(
							'min-w-0 wrap-anywhere whitespace-pre-wrap',
							noticeState.countdown && 'tabular-nums'
						)}
					>
						{noticeState.msg}
					</span>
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
					showSearch={emotePickerSource === 'button'}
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
						data-chat-input
						oninput={handleChatInput}
						onclick={syncOpenCaretCompletions}
						onkeyup={(event) => {
							if (['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(event.key)) {
								syncOpenCaretCompletions();
							}
						}}
						onblur={handleChatBlur}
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
