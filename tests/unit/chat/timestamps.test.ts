import { flushSync, mount, tick, unmount } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type {
	AppSettings,
	ChannelMessage,
	ChatTimestampBatch,
	FeedFrame,
	TimestampStyle
} from '#lib/bindings.ts';

const initialFormat = { locale: 'en-US', style: 'short', time_zone_revision: 0 } as const;

import type { DeliveryMode, StateUpdatePayload } from 'tauri-svelte-synced-store';
import { createSyncedStoreMock, MockChannel } from '../../support/unit/synced-store-mock';

const native = vi.hoisted(() => ({
	mock: null as ReturnType<typeof createSyncedStoreMock> | null,
	requests: [] as {
		value: AppSettings;
		baseRevision: number;
		subscriberId?: string;
		resolve: (saved: boolean) => void;
		reject: (error: Error) => void;
	}[],
	formatTimestamps: vi.fn(
		(
			locale: string,
			style: TimestampStyle,
			timestamps: string[]
		): ChatTimestampBatch | Promise<ChatTimestampBatch> => ({
			format: { locale, style, time_zone_revision: 0 },
			labels: timestamps.map((timestamp) =>
				new Date(timestamp).toLocaleTimeString(locale, { timeStyle: style })
			)
		})
	),
	receive: undefined as ((frame: FeedFrame) => void) | undefined,
	emit(value: AppSettings, excludeSubscriberId?: string) {
		this.mock!.emitSnapshot('app_settings', value, excludeSubscriberId);
	},
	emitStale(value: AppSettings, revision: number, excludeSubscriberId?: string) {
		for (const [id, channel] of this.mock!.channels.get('app_settings') ?? []) {
			if (excludeSubscriberId && id === excludeSubscriberId) continue;
			channel.onmessage({ kind: 'snapshot', revision, value: structuredClone(value) });
		}
	}
}));

vi.mock('@tauri-apps/api/core', () => ({
	Channel: MockChannel,
	invoke: async (
		command: string,
		args: {
			name?: string;
			subscriberId?: string;
			mode?: DeliveryMode;
			channel?: MockChannel;
			state?: StateUpdatePayload<AppSettings>;
			locale?: string;
			style?: TimestampStyle;
			timestamps?: string[];
		}
	) => {
		if (!native.mock) {
			native.mock = createSyncedStoreMock();
			native.mock.updateHandler = (update, helpers) =>
				new Promise((resolve, reject) => {
					const value = structuredClone(update.value as AppSettings);
					native.requests.push({
						value,
						baseRevision: update.baseRevision,
						subscriberId: update.subscriberId,
						resolve: (saved) => {
							if (saved) resolve(helpers.commit(value));
							else reject(new Error('Native save failed'));
						},
						reject
					});
				});
		}
		if (command === 'format_chat_timestamps') {
			return native.formatTimestamps(args.locale!, args.style!, args.timestamps!);
		}
		if (command === 'set_live_chat_visibility') {
			return null;
		}
		const result = await native.mock.invoke(
			command,
			args as Parameters<typeof native.mock.invoke>[1]
		);
		if (result === undefined) throw new Error(`Unexpected command ${command}`);
		return result;
	}
}));
vi.mock('$app/state', () => ({ page: { params: { provider: 'twitch', id: 'timestamps' } } }));
vi.mock('#lib/stores/auth.svelte.ts', () => ({
	authState: { obj: { phase: 'unauthorized', token: null } }
}));
vi.mock('$utils/log', () => ({ default: { debug: vi.fn(), info: vi.fn(), error: vi.fn() } }));
vi.mock('svelte/transition', () => ({
	fade: () => ({ duration: 0 }),
	slide: () => ({ duration: 0 })
}));
vi.mock('#lib/chat/feed.ts', () => ({
	openRoomFeed: (_channel: string, receive: (frame: FeedFrame) => void) => {
		native.receive = receive;
		return {
			ready: Promise.resolve({
				broadcaster_id: '1',
				broadcaster_login: 'timestamps',
				broadcaster_name: 'Timestamps'
			}),
			dispose: vi.fn()
		};
	}
}));
import ChatRoute from '../../../src/routes/app/chat/[provider]/[id]/+page.svelte';
import { DEFAULT_APP_SETTINGS } from '#lib/settings.ts';
import { settingsState, updateAppSettings } from '#lib/stores/settings.svelte.ts';

let component: ReturnType<typeof mount> | undefined;
type ChatEntry = ChannelMessage & { kind: 'chat' };
let messages: ChatEntry[];
let sequence = 0;

function message(index: number): ChatEntry {
	return {
		kind: 'chat',
		index,
		channel_sequence: index,
		ts: '2026-10-25T16:15:00Z',
		formatted_time: new Date('2026-10-25T16:15:00Z').toLocaleTimeString('en-US', {
			timeStyle: 'short'
		}),
		broadcaster_user_id: '1',
		broadcaster_user_name: 'Timestamps',
		broadcaster_user_login: 'timestamps',
		chatter_user_id: String(index),
		chatter_user_name: `User${index}`,
		message_id: String(index),
		text: 'Hello',
		fragments: [{ Text: { index: 0, text: 'Hello' } }],
		message_type: 'text',
		badges: [],
		color: '#70c7ff',
		translation: null
	};
}

async function flushUi() {
	for (let pass = 0; pass < 3; pass++) {
		flushSync();
		await tick();
		await vi.advanceTimersByTimeAsync(1);
	}
}

function expectCalls(count: number) {
	expect(native.formatTimestamps).toHaveBeenCalledTimes(count);
	native.formatTimestamps.mockClear();
}

function cells() {
	return [
		...document.querySelectorAll<HTMLSpanElement>('[data-chat-message-index] span.text-gray-500')
	];
}

function expectedText(ts = messages[0].ts) {
	const { timestamp_locale: locale, timestamp_style: timeStyle } = settingsState.value.chat;
	return new Intl.DateTimeFormat(locale, { timeStyle }).format(new Date(ts));
}

async function resetMessages() {
	native.receive!({
		cursor: 500,
		timestamp_format: initialFormat,
		event: {
			type: 'reset',
			messages: messages.map((message) => ({
				...message,
				formatted_time: expectedText(message.ts)
			}))
		}
	});
	await flushUi();
}

async function acknowledge(index: number, saved = true) {
	const request = native.requests[index];
	request.resolve(saved);
	await flushUi();
}

beforeEach(async () => {
	vi.useFakeTimers();
	vi.spyOn(console, 'log').mockImplementation(() => {});
	vi.stubGlobal('matchMedia', (media: string) => ({
		media,
		matches: false,
		addEventListener: vi.fn(),
		removeEventListener: vi.fn()
	}));
	await flushUi();
	native.requests = [];
	const baseline = structuredClone(DEFAULT_APP_SETTINGS);
	baseline.channel_cache.poll_interval_secs = 1000 + sequence++;
	baseline.chat.timestamp_locale = 'en-US';
	baseline.chat.batch_live_messages = false;
	baseline.translation.layout = 'message_text';
	native.emit(baseline);
	await flushUi();
	const target = document.createElement('div');
	document.body.append(target);
	component = mount(ChatRoute, { target });
	await flushUi();
	messages = Array.from({ length: 500 }, (_, index) => message(index + 1));
	native.receive!({
		cursor: 500,
		timestamp_format: initialFormat,
		event: { type: 'snapshot', messages: structuredClone(messages) }
	});
	await flushUi();
	expect(cells().length).toBeGreaterThan(0);
	expect(cells().length).toBeLessThan(messages.length);
	expectCalls(0);
});

afterEach(async () => {
	for (let pass = 0; settingsState.saving && pass < 10; pass++) {
		for (const request of native.requests) request.resolve(false);
		await flushUi();
	}
	if (component) await unmount(component);
	component = undefined;
	document.body.replaceChildren();
	native.formatTimestamps.mockClear();
	vi.restoreAllMocks();
	vi.unstubAllGlobals();
	vi.useRealTimers();
});

describe('native chat timestamp labels', () => {
	it('uses the native notice label and updates alignment without a formatting request', async () => {
		const notice = {
			kind: 'system' as const,
			index: 501,
			ts: messages[0].ts,
			formatted_time: 'Native notice timestamp',
			message_id: 'notice',
			broadcaster_user_id: '1',
			broadcaster_user_login: 'timestamps',
			broadcaster_user_name: 'Timestamps',
			icon: null,
			segments: [{ type: 'text' as const, text: 'A notice' }]
		};
		native.receive!({ cursor: 501, event: { type: 'message', message: notice } });
		await flushUi();
		expectCalls(0);
		const row = document.querySelector('[data-chat-system-message]')!;
		expect(row.classList.contains('text-center')).toBe(false);
		expect(row.querySelector('span')?.textContent).toBe('Native notice timestamp');
		const center = updateAppSettings({ chat: { center_system_messages: true } });
		await flushUi();
		expectCalls(0);
		expect(row.classList.contains('text-center')).toBe(true);
		await acknowledge(0);
		expect(await center).toBe(true);
		expectCalls(0);
		const hide = updateAppSettings({ chat: { show_timestamps: false } });
		await flushUi();
		expectCalls(0);
		expect(row.querySelector('span.text-xs')).toBeNull();
		await acknowledge(1);
		expect(await hide).toBe(true);
	});
	it('does not reformat for theme edits, acknowledgements, or theme rollback', async () => {
		const originalCells = cells();
		const light = updateAppSettings({ appearance: { theme: 'light' } });
		await flushUi();
		expectCalls(0);
		await acknowledge(0);
		expect(await light).toBe(true);
		expectCalls(0);
		expect(settingsState).toMatchObject({ saving: false, result: 'saved' });

		const dark = updateAppSettings({ appearance: { theme: 'dark' } });
		await flushUi();
		expectCalls(0);
		await acknowledge(1, false);
		expect(await dark).toBe(false);
		expectCalls(0);
		expect(settingsState.value.appearance.theme).toBe('light');
		expect(settingsState).toMatchObject({ saving: false, result: 'error' });
		expect(cells()).toEqual(originalCells);
	});

	it('does not reformat for unrelated chat edits or fresh identical settings snapshots', async () => {
		const edit = updateAppSettings({ chat: { alternate_backgrounds: false } });
		await flushUi();
		expectCalls(0);
		await acknowledge(0);
		expect(await edit).toBe(true);
		expectCalls(0);
		const incoming = structuredClone(native.requests[0].value);
		incoming.network.metadata_concurrency += 1;
		native.emit(incoming);
		await flushUi();
		expectCalls(0);
		native.emit(structuredClone(incoming));
		await flushUi();
		expectCalls(0);
	});

	it.each([{ timestamp_locale: 'en-GB' }, { timestamp_style: 'long' as const }])(
		'requests one native batch for %j and none on acknowledgement',
		async (chat) => {
			const edit = updateAppSettings({ chat });
			await flushUi();
			expectCalls(1);
			expect(cells().every((cell) => cell.textContent === expectedText())).toBe(true);
			await acknowledge(0);
			expect(await edit).toBe(true);
			expectCalls(0);
		}
	);

	it.each(['false', 'rejection'])(
		'restores confirmed timestamp text on save %s',
		async (failure) => {
			const original = cells()[0].textContent;
			const edit = updateAppSettings({ chat: { timestamp_style: 'long' } });
			await flushUi();
			expectCalls(1);
			expect(cells()[0].textContent).toBe(expectedText());
			if (failure === 'false') native.requests[0].resolve(false);
			else native.requests[0].reject(new Error('Native save failed'));
			await flushUi();
			expect(await edit).toBe(false);
			expectCalls(1);
			expect(cells().every((cell) => cell.textContent === original)).toBe(true);
			native.emitStale(native.requests[0].value, native.requests[0].baseRevision);
			await flushUi();
			expectCalls(0);
			expect(settingsState).toMatchObject({ saving: false, result: 'error' });
		}
	);

	it('retains a newer timestamp edit when an earlier save fails and ignores stale echoes', async () => {
		const earlier = updateAppSettings({ chat: { timestamp_locale: 'en-GB' } });
		await flushUi();
		expectCalls(1);
		const previousText = cells()[0].textContent;
		const later = updateAppSettings({ chat: { timestamp_locale: 'de-DE' } });
		await flushUi();
		expectCalls(1);
		expect(cells()[0].textContent).toBe(previousText);
		expect(native.requests).toHaveLength(1);
		const previousCells = cells();
		await acknowledge(0, false);
		expect(await earlier).toBe(false);
		expectCalls(0);
		expect(cells()).toEqual(previousCells);
		expect(native.requests[1].value.chat.timestamp_locale).toBe('de-DE');
		expect(cells()[0].textContent).toBe(expectedText());
		await acknowledge(1);
		expect(await later).toBe(true);
		expectCalls(0);
		native.emitStale(native.requests[0].value, native.requests[0].baseRevision);
		await flushUi();
		expectCalls(0);
		expect(settingsState.value.chat.timestamp_locale).toBe('de-DE');
	});

	it('does not reformat a queued timestamp edit when the preceding theme save settles', async () => {
		const theme = updateAppSettings({ appearance: { theme: 'light' } });
		await flushUi();
		expectCalls(0);
		const locale = updateAppSettings({ chat: { timestamp_locale: 'en-GB' } });
		await flushUi();
		expectCalls(1);
		await acknowledge(0);
		expect(await theme).toBe(true);
		expectCalls(0);
		expect(native.requests[1].value.appearance.theme).toBe('light');
		await acknowledge(1);
		expect(await locale).toBe(true);
		expectCalls(0);
	});

	it('ignores an older native timestamp reply after the effective preference changes', async () => {
		const delayed = Promise.withResolvers<ChatTimestampBatch>();
		native.formatTimestamps.mockReturnValueOnce(delayed.promise);
		const older = updateAppSettings({ chat: { timestamp_locale: 'en-GB' } });
		await flushUi();
		expectCalls(1);
		const newer = updateAppSettings({ chat: { timestamp_style: 'long' } });
		await flushUi();

		delayed.resolve({
			format: { locale: 'en-GB', style: 'short', time_zone_revision: 0 },
			labels: ['Stale label']
		});
		await flushUi();
		expectCalls(1);
		expect(cells().every((cell) => cell.textContent === expectedText())).toBe(true);
		await acknowledge(0);
		expect(await older).toBe(true);
		await acknowledge(1);
		expect(await newer).toBe(true);
		expectCalls(0);
	});

	it('uses labels from replacement snapshots without a batch request', async () => {
		await resetMessages();
		expectCalls(0);
		messages.at(-1)!.ts = '2026-10-25T16:16:00Z';
		await resetMessages();
		expectCalls(0);
		expect(cells().at(-1)!.textContent).toBe(expectedText(messages.at(-1)!.ts));
		const previousText = cells().at(-1)!.textContent;
		messages.at(-1)!.ts = '2026-10-25T16:16:01Z';
		await resetMessages();
		expectCalls(0);
		expect(cells().at(-1)!.textContent).toBe(previousText);
		const theme = updateAppSettings({ appearance: { theme: 'light' } });
		await flushUi();
		expectCalls(0);
		await acknowledge(0);
		expect(await theme).toBe(true);
		expectCalls(0);
	});

	it('uses labels for live messages and retains them after a reset', async () => {
		const next = message(501);
		native.receive!({ cursor: 501, event: { type: 'message', message: next } });
		await flushUi();
		expectCalls(0);
		expect(document.querySelector('[data-chat-message-index="501"]')).not.toBeNull();
		expect(cells().at(-1)!.textContent).toBe(next.formatted_time);
		messages = [...messages.slice(1), next];
		await resetMessages();
		expectCalls(0);
		expect(document.querySelector('[data-chat-message-index="501"]')).not.toBeNull();
		expect(cells().at(-1)!.textContent).toBe(expectedText(next.ts));
	});

	it('reuses the native label for the translation placeholder', async () => {
		native.receive!({ cursor: 501, event: { type: 'message', message: message(501) } });
		await flushUi();
		expectCalls(0);
		const visible = cells().at(-1)!;
		const translation = { source_language: 'rus', target_language: 'eng', translated_text: 'Hi' };
		const translate = async (translated_text: string) => {
			native.receive!({
				cursor: 502,
				event: {
					type: 'translation',
					update: { message_id: '501', translation: { ...translation, translated_text } }
				}
			});
			await flushUi();
		};
		await translate('Hi');
		expectCalls(0);
		const placeholder = cells().at(-1)!;
		expect(cells().at(-2)).toBe(visible);
		expect(visible.hasAttribute('aria-hidden')).toBe(false);
		expect(placeholder.getAttribute('aria-hidden')).toBe('true');
		expect(placeholder.classList.contains('invisible')).toBe(true);
		expect(placeholder.textContent).toBe(visible.textContent);
		await translate('Updated translation');
		expectCalls(0);
		const style = updateAppSettings({ chat: { timestamp_style: 'long' } });
		await flushUi();
		expectCalls(1);
		expect(visible.textContent).toBe(expectedText());
		expect(placeholder.textContent).toBe(visible.textContent);
		await acknowledge(0);
		expect(await style).toBe(true);
		expectCalls(0);
	});

	it('defers formatting while hidden and uses current preferences when shown again', async () => {
		const hide = updateAppSettings({ chat: { show_timestamps: false } });
		await flushUi();
		expectCalls(0);
		expect(cells()).toHaveLength(0);
		await acknowledge(0);
		expect(await hide).toBe(true);
		const edit = updateAppSettings({
			chat: { timestamp_locale: 'de-DE', timestamp_style: 'long' }
		});
		await flushUi();
		await acknowledge(1);
		expect(await edit).toBe(true);
		expectCalls(0);
		const show = updateAppSettings({ chat: { show_timestamps: true } });
		await flushUi();
		expectCalls(1);
		expect(cells().every((cell) => cell.textContent === expectedText())).toBe(true);
		await acknowledge(2);
		expect(await show).toBe(true);
		expectCalls(0);
	});
});
