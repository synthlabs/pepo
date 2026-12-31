import type { AppSettings, EmoteProviderId } from '#lib/bindings.ts';
import { DEFAULT_APP_SETTINGS } from '#lib/settings.ts';
import type { EditableSettingsSection, SettingsPatch, SettingsUpdate } from './autosave';

export const SETTINGS_CATEGORIES = [
	{ id: 'chat', label: 'Chat', description: 'How messages look and behave.' },
	{
		id: 'notifications',
		label: 'Notifications',
		description: 'Desktop alerts for mentions and channels going live.'
	},
	{ id: 'emotes', label: 'Emotes', description: 'Emote providers, autocomplete, and display.' },
	{
		id: 'translation',
		label: 'Translation',
		description: 'Read chat in your language.'
	},
	{ id: 'app', label: 'App', description: 'Appearance, diagnostics, and connection settings.' }
] as const;
export type SettingsCategory = (typeof SETTINGS_CATEGORIES)[number]['id'];
type SettingPath = {
	[Section in EditableSettingsSection]: `${Section}.${keyof AppSettings[Section] & string}`;
}[EditableSettingsSection];

export interface SettingControl {
	id: string;
	path: SettingPath;
	category: SettingsCategory;
	group?: string;
	label: string;
	description: string;
	info?: string;
	keywords?: string[];
	kind:
		| 'toggle'
		| 'number'
		| 'select'
		| 'segmented'
		| 'locale'
		| 'provider'
		| 'provider-order'
		| 'go-live-channels'
		| 'background-collection';
	more?: boolean;
	unit?: string;
	max?: number;
	provider?: EmoteProviderId;
	options?: { value: string; label: string }[];
}

const U32_MAX = 4_294_967_295;
const chatMore = { category: 'chat', more: true } as const;
const notificationsMore = { category: 'notifications', more: true } as const;
const emoteMore = { category: 'emotes', more: true } as const;
const translationMore = { category: 'translation', more: true } as const;
const appMore = { category: 'app', more: true } as const;

export const SETTINGS_CONTROLS: SettingControl[] = [
	// Chat — Display
	{
		id: 'chat.show_timestamps',
		path: 'chat.show_timestamps',
		category: 'chat',
		group: 'Display',
		label: 'Show timestamps',
		description: 'Display when each message was sent beside the username.',
		kind: 'toggle'
	},
	{
		id: 'chat.show_badges',
		path: 'chat.show_badges',
		category: 'chat',
		group: 'Display',
		label: 'Show badges',
		description: 'Display subscriber, moderator, and channel icons next to names.',
		kind: 'toggle'
	},
	{
		id: 'chat.show_emotes',
		path: 'chat.show_emotes',
		category: 'chat',
		group: 'Display',
		label: 'Show emotes',
		description: 'Render Twitch and third-party emotes as images instead of text.',
		kind: 'toggle'
	},
	{
		id: 'chat.alternate_backgrounds',
		path: 'chat.alternate_backgrounds',
		category: 'chat',
		group: 'Display',
		label: 'Alternating row backgrounds',
		description: 'Highlight every other message slightly so fast chat is easier to follow.',
		kind: 'toggle'
	},
	{
		id: 'chat.show_history_divider',
		path: 'chat.show_history_divider',
		category: 'chat',
		group: 'Display',
		label: 'New-message divider',
		description:
			'Draw a line between past messages and new messages arriving since you opened the room.',
		keywords: ['history'],
		kind: 'toggle'
	},
	{
		id: 'chat.deleted_message_display',
		path: 'chat.deleted_message_display',
		category: 'chat',
		group: 'Display',
		label: 'Deleted messages',
		description: 'Choose how messages deleted or cleared by moderators appear in chat.',
		keywords: ['moderation', 'removed', 'tombstone', 'muted', 'marker', 'cleared'],
		kind: 'select',
		options: [
			{ value: 'muted', label: 'Show muted' },
			{ value: 'marker', label: 'Show deleted marker' },
			{ value: 'remove', label: 'Completely remove' }
		]
	},

	// Chat — Mentions
	{
		id: 'chat.highlight_mentions',
		path: 'chat.highlight_mentions',
		category: 'chat',
		group: 'Mentions',
		label: 'Highlight messages mentioning you',
		description: 'Add a background highlight to messages that include your username.',
		kind: 'toggle'
	},
	{
		id: 'chat.mention_autocomplete_enabled',
		path: 'chat.mention_autocomplete_enabled',
		category: 'chat',
		group: 'Mentions',
		label: 'Mention suggestions',
		description: "Suggest chatters' names when you start typing @ in the message box.",
		keywords: ['autocomplete'],
		kind: 'toggle'
	},

	// Chat — Chat history
	{
		id: 'chat.history_persistence_enabled',
		path: 'chat.history_persistence_enabled',
		category: 'chat',
		group: 'Chat history',
		label: 'Save chat history',
		description:
			'Store chat messages locally on this device so history persists across restarts. Turning this off pauses reading and writing without deleting saved data.',
		keywords: [
			'persistence',
			'persist',
			'sqlite',
			'database',
			'storage',
			'local',
			'disk',
			'history'
		],
		kind: 'toggle'
	},
	{
		id: 'chat.message_limit',
		path: 'chat.message_limit',
		category: 'chat',
		group: 'Chat history',
		label: 'Chat history limit',
		description:
			'How many messages Pepo keeps in memory for each channel before trimming older ones.',
		info: 'Also sets the normal cleanup target for the active room. Higher values use more memory in busy channels.',
		keywords: ['message history limit', 'messages'],
		kind: 'number',
		unit: 'msgs'
	},

	// Chat — User-cards
	{
		id: 'chat.user_card_close_on_unfocus',
		path: 'chat.user_card_close_on_unfocus',
		category: 'chat',
		group: 'User-cards',
		label: 'Close user-cards automatically',
		description:
			"Dismiss a chatter's user-card when you click back into chat. Pin a user-card to keep it open.",
		keywords: ['unfocus'],
		kind: 'toggle'
	},

	// Chat — More options
	{
		...chatMore,
		id: 'chat.inline_badge_px',
		path: 'chat.inline_badge_px',
		label: 'Badge size',
		description: 'Scale subscriber, moderator, and channel badges larger or smaller in chat.',
		kind: 'number',
		unit: 'px',
		max: U32_MAX
	},
	{
		...chatMore,
		id: 'chat.timestamp_style',
		path: 'chat.timestamp_style',
		label: 'Timestamp detail',
		description:
			'Choose whether timestamps show hours and minutes only or include seconds and time zone.',
		keywords: ['style'],
		kind: 'select',
		options: [
			{ value: 'short', label: 'Short' },
			{ value: 'medium', label: 'Medium' },
			{ value: 'long', label: 'Long' },
			{ value: 'full', label: 'Full' }
		]
	},
	{
		...chatMore,
		id: 'chat.timestamp_locale',
		path: 'chat.timestamp_locale',
		label: 'Timestamp format',
		description: 'Controls 12-hour vs. 24-hour clocks and regional punctuation.',
		info: 'Uses a standard language/region tag (BCP 47), such as en for US 12-hour time or en-GB for UK 24-hour time.',
		keywords: ['locale'],
		kind: 'locale'
	},
	{
		...chatMore,
		id: 'chat.show_login_for_different_display_name',
		path: 'chat.show_login_for_different_display_name',
		label: 'Show login beside localized names',
		description:
			"Include a chatter's account login when their display name uses different characters.",
		info: 'Applies when a display name differs from the Twitch login by more than letter casing (for example, Japanese or Korean display names).',
		kind: 'toggle'
	},
	{
		...chatMore,
		id: 'chat.use_display_names_in_mentions',
		path: 'chat.use_display_names_in_mentions',
		label: 'Format @mentions with display name',
		description:
			"Replace typed @usernames with the chatter's formatted display name once seen in chat.",
		info: 'Uses the display name Pepo has observed in this session instead of the raw text typed by the sender.',
		kind: 'toggle'
	},
	{
		...chatMore,
		id: 'chat.bold_mentions',
		path: 'chat.bold_mentions',
		label: 'Bold @mentions',
		description: 'Give @mentions extra visual weight so they stand out in message text.',
		kind: 'toggle'
	},
	{
		...chatMore,
		id: 'chat.moderation_notices_enabled',
		path: 'chat.moderation_notices_enabled',
		label: 'Moderation notices',
		description: 'Show moderation events in chat when someone is timed out, banned, etc.',
		keywords: ['ban', 'timeout', 'clear'],
		kind: 'toggle'
	},
	{
		...chatMore,
		id: 'chat.clear_chat_on_chat_cleared',
		path: 'chat.clear_chat_on_chat_cleared',
		label: 'Clear chat on channel clear',
		description:
			'Erase chat messages and system notices for a channel when a moderator clears the whole chat.',
		info: 'Off by default so whole-chat clears leave existing messages visible. When enabled, clearing a channel also empties its retained history in memory.',
		keywords: ['clear chat', 'chat cleared', 'wipe', 'moderation'],
		kind: 'toggle'
	},
	{
		...chatMore,
		id: 'chat.center_system_messages',
		path: 'chat.center_system_messages',
		label: 'Center system notices',
		description:
			'Place subscription and moderation notices between horizontal lines instead of inline with chat.',
		info: 'Hides timestamps on centered notices to keep the divider layout clean.',
		keywords: ['system messages'],
		kind: 'toggle'
	},
	{
		...chatMore,
		id: 'chat.show_system_message_background',
		path: 'chat.show_system_message_background',
		label: 'Shade system notices',
		description: 'Add a background color to subscription and moderation events.',
		keywords: ['system message background', 'system background'],
		kind: 'toggle'
	},
	{
		...chatMore,
		id: 'chat.user_card_chrome',
		path: 'chat.user_card_chrome',
		label: 'User-card window style',
		description:
			"Choose between Pepo's minimal toolbar or your system's standard window title bar.",
		info: 'Applies to newly opened user-cards; user-cards already open keep their current style.',
		keywords: ['chrome'],
		kind: 'select',
		options: [
			{ value: 'compact', label: 'Compact' },
			{ value: 'native', label: 'Native' }
		]
	},
	{
		...chatMore,
		id: 'chat.user_card_placement',
		path: 'chat.user_card_placement',
		label: 'User-card position',
		description: "Choose where new user-cards appear when you click a chatter's name.",
		info: 'On Linux Wayland sessions, the desktop compositor controls window placement regardless of this setting.',
		keywords: ['placement', 'wayland'],
		kind: 'select',
		options: [
			{ value: 'near_username', label: 'Near username' },
			{ value: 'centered', label: 'Centered over Pepo' },
			{ value: 'os', label: 'Let system decide' }
		]
	},
	{
		...chatMore,
		id: 'chat.background_collection',
		path: 'chat.background_collection',
		label: 'Background chat collection',
		description:
			'Choose which channel categories keep collecting messages in the background so history and mentions stay up to date.',
		info: 'Pepo can collect up to 50 channels at once in fixed priority order: Open (always included), Recent (channels visited this session while Recent is checked, newest first), Live (live followed channels), then Offline (offline followed channels).',
		keywords: ['channel join mode', 'all', 'open', 'recent', 'live', 'offline'],
		kind: 'background-collection'
	},
	{
		...chatMore,
		id: 'chat.retry_rejected_sends',
		path: 'chat.retry_rejected_sends',
		label: 'Retry failed message sends',
		description:
			'Automatically try sending once more if Twitch rejects a message without a clear reason.',
		info: 'Waits 1 second and resends once on generic Twitch rejections. Explicit moderation or slow-mode rejections are not retried.',
		kind: 'toggle'
	},
	{
		...chatMore,
		id: 'chat.trim_trailing_whitespace',
		path: 'chat.trim_trailing_whitespace',
		label: 'Trim trailing spaces on send',
		description:
			'Remove trailing whitespace when sending a message, including the space added after emote or mention completion.',
		info: 'Turn this off to send trailing spaces as typed. Leading spaces are preserved, and whitespace-only messages are still blocked.',
		keywords: ['trailing space', 'whitespace', 'trim', 'emote completion'],
		kind: 'toggle'
	},
	{
		...chatMore,
		id: 'chat.pause_message_gc_while_paused',
		path: 'chat.pause_message_gc_while_paused',
		label: 'Freeze history while scrolled up',
		description: 'Stop trimming older messages while you are scrolled up reading earlier chat.',
		info: 'Prevents messages you are reading from disappearing when new chat exceeds the history limit. Cleanup resumes when you return to the bottom.',
		keywords: ['gc', 'paused'],
		kind: 'toggle'
	},
	{
		...chatMore,
		id: 'chat.batch_live_messages',
		path: 'chat.batch_live_messages',
		label: 'Batch fast chat updates',
		description:
			'Group incoming messages into short bursts instead of rendering each message individually.',
		info: 'Helps keep scrolling smooth and lowers CPU usage in very fast chats.',
		kind: 'toggle'
	},
	{
		...chatMore,
		id: 'chat.message_batch_interval_ms',
		path: 'chat.message_batch_interval_ms',
		label: 'Chat batch interval',
		description: 'How often queued messages appear when batching is on or scrolling is paused.',
		kind: 'number',
		unit: 'ms',
		max: U32_MAX
	},
	{
		...chatMore,
		id: 'chat.message_gc_interval_ms',
		path: 'chat.message_gc_interval_ms',
		label: 'History cleanup interval',
		description: 'How frequently Pepo trims older messages beyond your history limit.',
		keywords: ['gc'],
		kind: 'number',
		unit: 'ms',
		max: U32_MAX
	},
	{
		...chatMore,
		id: 'chat.autoscroll_threshold_px',
		path: 'chat.autoscroll_threshold_px',
		label: 'Auto-scroll snap distance',
		description: 'How close to the bottom you need to be for chat to keep following new messages.',
		keywords: ['autoscroll threshold'],
		kind: 'number',
		unit: 'px',
		max: U32_MAX
	},

	// Notifications — Desktop alerts
	{
		id: 'notifications.desktop_enabled',
		path: 'notifications.desktop_enabled',
		category: 'notifications',
		group: 'Desktop alerts',
		label: 'Desktop notifications',
		description:
			'Send a system notification when you are mentioned or a channel you configure goes live.',
		kind: 'toggle'
	},
	{
		id: 'notifications.sound_enabled',
		path: 'notifications.sound_enabled',
		category: 'notifications',
		group: 'Desktop alerts',
		label: 'Enable notification sounds',
		description: 'Use your default system alert sound when triggering a notification.',
		kind: 'toggle'
	},

	// Notifications — Mentions
	{
		id: 'notifications.mentions_enabled',
		path: 'notifications.mentions_enabled',
		category: 'notifications',
		group: 'Mentions',
		label: 'Notify on mentions',
		description: 'Alert when someone mentions your username in chat.',
		kind: 'toggle'
	},

	// Notifications — Live channels
	{
		id: 'notifications.go_live_enabled',
		path: 'notifications.go_live_enabled',
		category: 'notifications',
		group: 'Live channels',
		label: 'Notify when channels go live',
		description: 'Send an alert when a channel on your watch list goes live.',
		keywords: ['live alerts', 'go-live', 'went-live'],
		kind: 'toggle'
	},
	{
		id: 'notifications.go_live_channels',
		path: 'notifications.go_live_channels',
		category: 'notifications',
		group: 'Live channels',
		label: 'Channels',
		description:
			"Pick which channels trigger live alerts. You can add any Twitch channel, even ones you don't follow.",
		keywords: ['live channels', 'go-live channels', 'went-live channels'],
		kind: 'go-live-channels'
	},

	// Notifications — More options
	{
		...notificationsMore,
		id: 'notifications.mention_alert_mode',
		path: 'notifications.mention_alert_mode',
		label: 'When to send mention alerts',
		description: 'Limit desktop alerts based on which chats are open or whether Pepo is focused.',
		kind: 'select',
		options: [
			{ value: 'every_joined_chat', label: 'Any joined chat' },
			{ value: 'open_chats_only', label: 'Open chats only' },
			{ value: 'only_when_unfocused', label: 'Only when Pepo is unfocused' }
		]
	},
	{
		...notificationsMore,
		id: 'notifications.visible_mention_alert_mode',
		path: 'notifications.visible_mention_alert_mode',
		label: 'Visible mention alerts',
		description:
			'Choose whether mentions in the active live chat play a sound, send a desktop alert, or stay silent. Visible mentions remain marked read.',
		keywords: [
			'visible',
			'active chat',
			'suppress',
			'unread',
			'sound',
			'alert for visible mentions'
		],
		kind: 'select',
		options: [
			{ value: 'off', label: 'Off' },
			{ value: 'sound_only', label: 'Sound only' },
			{ value: 'desktop_alert', label: 'Desktop alert' }
		]
	},
	{
		...notificationsMore,
		id: 'notifications.mention_match_bare_username',
		path: 'notifications.mention_match_bare_username',
		label: 'Match mentions without @',
		description: 'Trigger alerts even when someone types your username without a leading @.',
		kind: 'toggle'
	},
	{
		...notificationsMore,
		id: 'notifications.mention_match_whole_username',
		path: 'notifications.mention_match_whole_username',
		label: 'Require whole-word matches',
		description: 'Ignore partial matches when your username appears inside a longer word.',
		keywords: ['whole username'],
		kind: 'toggle'
	},
	{
		...notificationsMore,
		id: 'notifications.mention_match_case',
		path: 'notifications.mention_match_case',
		label: 'Case-sensitive matching',
		description: 'Only trigger when capitalization matches your Twitch login exactly.',
		keywords: ['match case'],
		kind: 'toggle'
	},

	// Emotes — Providers
	...(
		[
			{
				provider: 'twitch',
				label: 'Twitch',
				description: 'Official global, subscriber, and channel emotes from Twitch.'
			},
			{
				provider: 'bttv',
				label: 'BetterTTV (BTTV)',
				description: 'Global and channel emotes from BetterTTV.'
			},
			{
				provider: 'ffz',
				label: 'FrankerFaceZ (FFZ)',
				description: 'Global and channel emotes from FrankerFaceZ.'
			},
			{
				provider: 'seventv',
				label: '7TV',
				description: 'Global and channel emotes from 7TV.'
			}
		] as const
	).map(({ provider, label, description }) => ({
		id: `emotes.providers.${provider}`,
		path: 'emotes.providers' as const,
		category: 'emotes' as const,
		group: 'Providers',
		label,
		description,
		kind: 'provider' as const,
		provider
	})),

	// Emotes — Typing & display
	{
		id: 'emotes.autocomplete_enabled',
		path: 'emotes.autocomplete_enabled',
		category: 'emotes',
		group: 'Typing & display',
		label: 'Colon autocomplete',
		description: 'Suggest matching emotes as you type : followed by a name.',
		kind: 'toggle'
	},
	{
		id: 'emotes.tab_completion_enabled',
		path: 'emotes.tab_completion_enabled',
		category: 'emotes',
		group: 'Typing & display',
		label: 'Tab completion',
		description: 'Press Tab after typing part of an emote name to complete it without a colon.',
		kind: 'toggle'
	},
	{
		id: 'emotes.search_sort_order',
		path: 'emotes.search_sort_order',
		category: 'emotes',
		group: 'Typing & display',
		label: 'Emote suggestion order',
		description:
			'Sort emote picker, colon autocomplete, and Tab completion results by your most used emotes or default order.',
		keywords: ['sort', 'most used', 'frequency', 'usage', 'ranking', 'order'],
		kind: 'select',
		options: [
			{ value: 'most_used', label: 'Most used' },
			{ value: 'default', label: 'Default order' }
		]
	},
	{
		id: 'emotes.inline_emote_px',
		path: 'emotes.inline_emote_px',
		category: 'emotes',
		group: 'Typing & display',
		label: 'Emote size',
		description: 'Scale emote images in chat messages and the emote picker.',
		kind: 'number',
		unit: 'px',
		max: U32_MAX
	},

	// Emotes — More options
	{
		...emoteMore,
		id: 'emotes.providers.order',
		path: 'emotes.providers',
		label: 'Provider priority',
		description:
			'When an emote exists in multiple providers, Pepo uses the higher one in this list.',
		kind: 'provider-order'
	},
	{
		...emoteMore,
		id: 'emotes.tab_completion_mode',
		path: 'emotes.tab_completion_mode',
		label: 'Tab completion behavior',
		description:
			'Open the suggestion popup on Tab or cycle straight through matches in the chat box.',
		kind: 'select',
		options: [
			{ value: 'picker', label: 'Popup picker' },
			{ value: 'inline', label: 'Inline cycling' }
		]
	},
	{
		...emoteMore,
		id: 'emotes.tab_completion_no_match_behavior',
		path: 'emotes.tab_completion_no_match_behavior',
		label: 'When Tab finds no match',
		description:
			'Choose whether Tab moves keyboard focus to the next button or stays in the chat box.',
		kind: 'select',
		options: [
			{ value: 'move_focus', label: 'Move focus normally' },
			{ value: 'stay_in_input', label: 'Stay in chat input' }
		]
	},
	{
		...emoteMore,
		id: 'emotes.autocomplete_min_chars',
		path: 'emotes.autocomplete_min_chars',
		label: 'Minimum characters to suggest',
		description: 'How many letters you must type before emote suggestions or Tab completion start.',
		keywords: ['characters'],
		kind: 'number',
		unit: 'chars'
	},
	{
		...emoteMore,
		id: 'emotes.search_debounce_ms',
		path: 'emotes.search_debounce_ms',
		label: 'Search typing delay',
		description: 'Brief pause after each keystroke before updating emote matches.',
		info: 'Also known as search debounce. Lower values feel more immediate; higher values do less work while typing quickly.',
		keywords: ['debounce'],
		kind: 'number',
		unit: 'ms'
	},
	{
		...emoteMore,
		id: 'emotes.autocomplete_result_limit',
		path: 'emotes.autocomplete_result_limit',
		label: 'Autocomplete suggestion limit',
		description: 'Cap how many matches appear in the inline suggestion popup.',
		keywords: ['results'],
		kind: 'number',
		unit: 'emotes'
	},
	{
		...emoteMore,
		id: 'emotes.picker_result_limit',
		path: 'emotes.picker_result_limit',
		label: 'Picker search limit',
		description: 'Cap how many matches load when searching inside the emote picker.',
		keywords: ['results'],
		kind: 'number',
		unit: 'emotes'
	},
	{
		...emoteMore,
		id: 'emotes.picker_columns',
		path: 'emotes.picker_columns',
		label: 'Picker grid columns',
		description: 'How many emotes sit side by side on each row of the picker.',
		keywords: ['columns'],
		kind: 'number',
		unit: 'cols'
	},
	{
		...emoteMore,
		id: 'emotes.picker_max_height_px',
		path: 'emotes.picker_max_height_px',
		label: 'Picker max height',
		description: 'Tallest the emote picker can grow before scrolling.',
		kind: 'number',
		unit: 'px',
		max: U32_MAX
	},
	{
		...emoteMore,
		id: 'emotes.track_usage',
		path: 'emotes.track_usage',
		label: 'Track emote usage',
		description:
			'Remember how often you send each emote so suggestions can sort by most used. Turning this off deletes saved usage counts from disk and uses default order.',
		keywords: ['usage', 'counts', 'tracking', 'history', 'most used', 'privacy'],
		kind: 'toggle'
	},

	// Translation — Main
	{
		id: 'translation.enabled',
		path: 'translation.enabled',
		category: 'translation',
		label: 'Translate chat',
		description: 'Automatically translate incoming messages written in other languages.',
		info: 'Translations run locally on this device using downloaded language models. Nothing is sent to an external translation service.',
		kind: 'toggle'
	},
	{
		id: 'translation.target_language',
		path: 'translation.target_language',
		category: 'translation',
		label: 'Translate into',
		description: 'The language Pepo translates messages into across all channels.',
		kind: 'select',
		options: [
			{ value: 'eng', label: 'English' },
			{ value: 'rus', label: 'Russian' }
		]
	},
	{
		id: 'translation.layout',
		path: 'translation.layout',
		category: 'translation',
		label: 'Translation layout',
		description:
			'Choose how translated text and its language tag line up below the original message.',
		kind: 'select',
		options: [
			{ value: 'language_tag', label: 'Language tag' },
			{ value: 'message_text', label: 'Aligned with message' },
			{ value: 'timestamp_end', label: 'After timestamp' },
			{ value: 'connector', label: 'Connector' }
		]
	},

	// Translation — Advanced
	{
		...translationMore,
		id: 'translation.translate_history',
		path: 'translation.translate_history',
		label: 'Translate loaded history',
		description: 'Also translate older messages already sitting in the chat room when you open it.',
		keywords: ['retained'],
		kind: 'toggle'
	},
	{
		...translationMore,
		id: 'translation.translate_deleted_messages',
		path: 'translation.translate_deleted_messages',
		label: 'Translate deleted messages',
		description: 'Keep translating messages after moderators delete or clear them.',
		info: 'Off by default so moderation cancels queued and in-flight translations and ignores late translation updates for deleted messages.',
		keywords: ['moderation', 'deleted', 'cleared'],
		kind: 'toggle'
	},
	{
		...translationMore,
		id: 'translation.detection_policy',
		path: 'translation.detection_policy',
		label: 'Language detection',
		description: 'Decide whether to skip uncertain messages or translate using the best guess.',
		info: 'Reliable only avoids awkward translations on slang, emotes, or very short messages. Best guess translates more messages with occasional false detections.',
		kind: 'select',
		options: [
			{ value: 'reliable_only', label: 'Reliable only' },
			{ value: 'best_guess', label: 'Best guess' }
		]
	},
	{
		...translationMore,
		id: 'translation.queue_policy',
		path: 'translation.queue_policy',
		label: 'Priority under heavy chat',
		description:
			'Choose whether fresh live messages jump ahead or older messages finish first when chat moves fast.',
		info: 'When the queue is full, Newest first drops the oldest waiting message to stay current; Oldest first preserves arrival order and skips incoming requests until space opens.',
		keywords: ['queue', 'order'],
		kind: 'select',
		options: [
			{ value: 'newest_first', label: 'Newest first' },
			{ value: 'oldest_first', label: 'Oldest first' }
		]
	},
	{
		...translationMore,
		id: 'translation.queue_capacity',
		path: 'translation.queue_capacity',
		label: 'Translation queue limit',
		description: 'How many messages can wait for translation at once across all open chats.',
		info: 'Includes both queued messages and translations currently running (maximum 256).',
		keywords: ['capacity', 'requests'],
		kind: 'number',
		unit: 'reqs',
		max: 256
	},
	{
		...translationMore,
		id: 'translation.max_in_flight',
		path: 'translation.max_in_flight',
		label: 'Parallel translations',
		description: 'How many messages Pepo translates at the same time.',
		info: 'Higher values can speed up busy chats on fast CPUs but use more processor resources. Capped by the translation queue limit.',
		keywords: ['concurrent', 'in-flight', 'requests'],
		kind: 'number',
		unit: 'reqs',
		max: 256
	},

	// App — Appearance
	{
		id: 'appearance.theme',
		path: 'appearance.theme',
		category: 'app',
		group: 'Appearance',
		label: 'Theme',
		description: 'Choose light or dark colors, or follow your operating system automatically.',
		kind: 'segmented',
		options: [
			{ value: 'system', label: 'System' },
			{ value: 'light', label: 'Light' },
			{ value: 'dark', label: 'Dark' }
		]
	},
	{
		id: 'appearance.reduce_motion',
		path: 'appearance.reduce_motion',
		category: 'app',
		group: 'Appearance',
		label: 'Reduce motion',
		description: 'Turn off animations and transitions across Pepo, or follow your system setting.',
		kind: 'segmented',
		options: [
			{ value: 'system', label: 'System' },
			{ value: 'on', label: 'On' },
			{ value: 'off', label: 'Off' }
		]
	},

	// App — Diagnostics & activity
	{
		id: 'diagnostics.capture_window_errors',
		path: 'diagnostics.capture_window_errors',
		category: 'app',
		group: 'Diagnostics & activity',
		label: 'Offer bug reports on crashes',
		description: 'Prompt to submit a diagnostic report if Pepo hits an unexpected error.',
		info: 'Captures unhandled window errors so you can review and optionally send a bug report. Nothing is sent automatically without your confirmation.',
		keywords: ['uncaught errors', 'diagnostics'],
		kind: 'toggle'
	},

	// App — Advanced
	{
		...appMore,
		id: 'network.connect_timeout_secs',
		path: 'network.connect_timeout_secs',
		kind: 'number',
		unit: 'sec',
		max: 3600,
		label: 'Twitch connection timeout',
		description: 'How long Pepo waits to connect to Twitch services.',
		info: 'Applies to Twitch API and metadata connections. Restart Pepo after changing this.',
		keywords: ['api', 'network']
	},
	{
		...appMore,
		id: 'network.request_timeout_secs',
		path: 'network.request_timeout_secs',
		kind: 'number',
		unit: 'sec',
		max: 3600,
		label: 'Twitch request timeout',
		description: 'How long Pepo waits for a response from Twitch before timing out.',
		info: 'Applies to standard API calls. Large downloads and report uploads use separate limits. Restart Pepo after changing this.',
		keywords: ['api', 'network']
	},
	{
		...appMore,
		id: 'providers.http_connect_timeout_secs',
		path: 'providers.http_connect_timeout_secs',
		kind: 'number',
		unit: 'sec',
		max: 3600,
		label: 'Emote service connection timeout',
		description: 'How long Pepo waits to connect to BTTV, FFZ, and 7TV.',
		info: 'Applies to new requests without restarting Pepo.',
		keywords: ['provider', 'network']
	},
	{
		...appMore,
		id: 'providers.http_request_timeout_secs',
		path: 'providers.http_request_timeout_secs',
		kind: 'number',
		unit: 'sec',
		max: 3600,
		label: 'Emote service request timeout',
		description: 'How long Pepo waits for emote and badge lists from third-party services.',
		info: 'Applies to new requests without restarting Pepo.',
		keywords: ['provider', 'network']
	},
	{
		...appMore,
		id: 'network.metadata_concurrency',
		path: 'network.metadata_concurrency',
		kind: 'number',
		unit: 'reqs',
		max: 32,
		label: 'Background request limit',
		description:
			'How many background lookups for channel info, badges, and emotes can run at once.',
		info: 'Caps optional background requests (at most one per provider at a time, up to 32 total). Opened channels take priority. Applies to subsequent requests.',
		keywords: ['concurrency', 'metadata', 'network']
	},
	{
		...appMore,
		id: 'network.retry_base_secs',
		path: 'network.retry_base_secs',
		kind: 'number',
		unit: 'sec',
		max: 86400,
		label: 'Initial retry delay',
		description: 'How long Pepo waits before trying again after a background request fails.',
		info: 'Uses exponential backoff: each consecutive failure doubles the delay until it reaches the maximum retry delay.',
		keywords: ['backoff', 'network']
	},
	{
		...appMore,
		id: 'network.retry_max_secs',
		path: 'network.retry_max_secs',
		kind: 'number',
		unit: 'sec',
		max: 86400,
		label: 'Maximum retry delay',
		description: 'Longest wait between automatic retries when a service stays unreachable.',
		info: 'Caps normal exponential backoff. Server-requested wait times (Retry-After) are still honored.',
		keywords: ['backoff', 'network']
	},
	{
		...appMore,
		id: 'providers.stale_metadata_fallback',
		path: 'providers.stale_metadata_fallback',
		kind: 'toggle',
		label: 'Use cached emotes when offline',
		description: 'Keep showing previously saved emotes and badges if refreshing them fails.',
		info: 'Serves cached provider metadata even past the normal 30-day retention window until a fresh load succeeds.',
		keywords: ['stale', 'cached', 'badges', 'network']
	}
];

export const PROVIDER_LABELS: Record<EmoteProviderId, string> = {
	twitch: 'Twitch',
	bttv: 'BTTV',
	ffz: 'FFZ',
	seventv: '7TV'
};

export function controlValue(
	settings: AppSettings,
	control: SettingControl
): string | number | boolean {
	if (control.kind === 'provider') {
		return (
			settings.emotes.providers.find((provider) => provider.id === control.provider)?.enabled ??
			true
		);
	}
	const [section, field] = control.path.split('.') as [EditableSettingsSection, string];
	return (settings[section] as unknown as Record<string, string | number | boolean>)[field];
}

export function controlUpdate(
	control: SettingControl,
	value: string | number | boolean
): SettingsUpdate {
	if (control.kind === 'provider') {
		const id = control.provider;
		return (current) => ({
			emotes: {
				providers: current.emotes.providers.map((provider) => ({
					...provider,
					enabled: provider.id === id ? Boolean(value) : provider.enabled
				}))
			}
		});
	}
	const [section, field] = control.path.split('.');
	return { [section]: { [field]: value } } as SettingsPatch;
}

export function matchingControls(query: string): SettingControl[] {
	const terms = query.trim().toLowerCase().split(/\s+/);
	return SETTINGS_CONTROLS.filter((control) => {
		const category = SETTINGS_CATEGORIES.find((item) => item.id === control.category)!;
		const text = [
			control.label,
			control.description,
			control.info ?? '',
			control.group ?? '',
			category.label,
			...(control.keywords ?? []),
			...(control.options?.map((option) => option.label) ?? [])
		]
			.join(' ')
			.toLowerCase();
		return terms.every((term) => text.includes(term));
	});
}

export function resetSettingsPatch(category: SettingsCategory | 'all'): SettingsPatch {
	const defaults = structuredClone(DEFAULT_APP_SETTINGS);
	if (category === 'chat') return { chat: defaults.chat };
	if (category === 'notifications') return { notifications: defaults.notifications };
	if (category === 'translation') return { translation: defaults.translation };
	if (category === 'emotes') return { emotes: defaults.emotes };
	if (category === 'app')
		return {
			appearance: defaults.appearance,
			diagnostics: defaults.diagnostics,
			network: defaults.network,
			providers: {
				http_connect_timeout_secs: defaults.providers.http_connect_timeout_secs,
				http_request_timeout_secs: defaults.providers.http_request_timeout_secs,
				stale_metadata_fallback: defaults.providers.stale_metadata_fallback
			}
		};
	return {
		appearance: defaults.appearance,
		diagnostics: defaults.diagnostics,
		chat: defaults.chat,
		notifications: defaults.notifications,
		translation: defaults.translation,
		emotes: defaults.emotes,
		network: defaults.network,
		providers: {
			http_connect_timeout_secs: defaults.providers.http_connect_timeout_secs,
			http_request_timeout_secs: defaults.providers.http_request_timeout_secs,
			stale_metadata_fallback: defaults.providers.stale_metadata_fallback
		}
	};
}

export function validateControlInput(
	control: SettingControl,
	input: string
): { value: string | number; error?: never } | { error: string; value?: never } {
	const text = input.trim();
	if (control.kind === 'locale') {
		try {
			if (!text) throw new RangeError();
			Intl.getCanonicalLocales(text);
			return { value: text };
		} catch {
			return { error: 'Enter a valid locale, such as en or en-GB.' };
		}
	}
	const value = Number(text);
	const max = control.max ?? Number.MAX_SAFE_INTEGER;
	if (!/^\d+$/.test(text) || !Number.isSafeInteger(value) || value < 1 || value > max) {
		return { error: `Enter a whole number from 1 to ${max.toLocaleString('en')}.` };
	}
	return { value };
}
