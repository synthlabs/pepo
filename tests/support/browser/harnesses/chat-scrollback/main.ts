/* eslint-disable @typescript-eslint/no-explicit-any */
import { flushSync, mount, tick } from 'svelte';
import type { ChatHistoryPage, ChatTimelineEntry, HistoryCursor } from '#lib/bindings.ts';
import Fixture from './Fixture.svelte';
import '../../../../../src/app.css';

const params = new URLSearchParams(window.location.search);
const virtualize = params.get('virtualize') !== '0';

const TOTAL_PERSISTED = 260;
const INITIAL_WINDOW = 118;
const PAGE_SIZE = 50;

interface StoredRow {
	entryId: number;
	entry: ChatTimelineEntry;
}

function makeChatRow(entryId: number, index: number, channelSequence: number): StoredRow {
	// Vary line length deterministically so rows wrap to different heights (1-3 lines).
	const filler =
		entryId % 5 === 0
			? ' This is a multi-line message designed to exercise variable row height anchoring across pages.'
			: entryId % 3 === 0
				? ' Extra words for medium wrapping width.'
				: '';
	return {
		entryId,
		entry: {
			kind: 'chat',
			ts: `2026-12-27T12:${String(Math.floor(entryId / 60)).padStart(2, '0')}:${String(entryId % 60).padStart(2, '0')}Z`,
			formatted_time: '12:00',
			broadcaster_user_id: 'b1',
			broadcaster_user_name: 'Room',
			broadcaster_user_login: 'room',
			chatter_user_id: `u-${entryId % 10}`,
			chatter_user_login: `chatter${entryId % 10}`,
			chatter_user_name: `Chatter${entryId % 10}`,
			message_id: `msg-${entryId}`,
			text: `Row #${entryId}${filler}`,
			fragments: [{ Text: { index: 0, text: `Row #${entryId}${filler}` } }],
			message_type: 'text',
			badges: [],
			color: '#70c7ff',
			translation: null,
			index,
			channel_sequence: channelSequence,
			mentions_current_user: false,
			deleted: false
		}
	};
}

const persistedDb: StoredRow[] = [];
for (let id = 1; id <= TOTAL_PERSISTED; id++) {
	persistedDb.push(makeChatRow(id, 0, 0));
}

let failNextLoad = false;
let loadDelayMs = 25;
const loadLog: Array<{ cursor: HistoryCursor; limit: number; returned: number; error?: boolean }> =
	[];

async function onLoadOlder(cursor: HistoryCursor, limit: number): Promise<ChatHistoryPage> {
	await new Promise((resolve) => setTimeout(resolve, loadDelayMs));
	if (failNextLoad) {
		failNextLoad = false;
		loadLog.push({ cursor, limit, returned: 0, error: true });
		throw new Error('simulated sqlite error');
	}

	let beforeEntryId: number | null = null;
	if (cursor.type === 'entry_id') {
		beforeEntryId = cursor.entry_id;
	} else {
		const match = persistedDb.find(
			(row) => row.entry.kind === cursor.kind && row.entry.message_id === cursor.message_id
		);
		beforeEntryId = match ? match.entryId : null;
	}

	if (beforeEntryId === null) {
		loadLog.push({ cursor, limit, returned: 0 });
		return {
			entries: [],
			next_cursor: null,
			has_more: false,
			timestamp_format: { locale: 'en', style: 'short', time_zone_revision: 0 }
		};
	}

	const older = persistedDb.filter((row) => row.entryId < beforeEntryId!);
	const slice = older.slice(-limit);
	const has_more = older.length > slice.length;
	const next_cursor = slice.length > 0 ? slice[0].entryId : null;
	loadLog.push({ cursor, limit, returned: slice.length });
	return {
		entries: slice.map((row) => structuredClone(row.entry)),
		next_cursor,
		has_more,
		timestamp_format: { locale: 'en', style: 'short', time_zone_revision: 0 }
	};
}

document.body.style.margin = '0';
document.body.style.height = '100vh';

const app = mount(Fixture, {
	target: document.body,
	props: {
		virtualize,
		onLoadOlder,
		historyPageSize: PAGE_SIZE,
		historyTriggerPx: 220
	}
});

const feed = document.querySelector<HTMLElement>('[data-chat-timeline]')!;
const rows = () => [...feed.querySelectorAll<HTMLElement>('[data-chat-message-index]')];
const frames = async () => {
	await tick();
	for (let i = 0; i < 4; i++) await new Promise(requestAnimationFrame);
};

// Hydrate initial window [141..=260] with cursor 141 + has_more: true, then 2 live messages.
const initialRows = persistedDb.slice(-INITIAL_WINDOW).map((row, idx) => ({
	...structuredClone(row.entry),
	index: idx + 1,
	...(row.entry.kind === 'chat' ? { channel_sequence: idx } : {})
}));

flushSync(() =>
	app.applyFrame({
		cursor: INITIAL_WINDOW,
		timestamp_format: { locale: 'en', style: 'short', time_zone_revision: 0 },
		event: {
			type: 'snapshot',
			messages: initialRows,
			pagination: {
				oldest_cursor: persistedDb[TOTAL_PERSISTED - INITIAL_WINDOW].entryId,
				has_more: true
			}
		}
	})
);

let nextLiveIndex = INITIAL_WINDOW + 1;
let nextLiveSeq = INITIAL_WINDOW;
let nextPersistedId = TOTAL_PERSISTED + 1;

function emitLive(count: number) {
	for (let i = 0; i < count; i++) {
		const row = makeChatRow(nextPersistedId++, nextLiveIndex++, nextLiveSeq++);
		persistedDb.push(row);
		app.applyFrame({
			cursor: row.entry.index,
			timestamp_format: { locale: 'en', style: 'short', time_zone_revision: 0 },
			event: { type: 'message', message: structuredClone(row.entry) }
		});
	}
}

emitLive(2);

function captureAnchor() {
	const viewportTop = feed.getBoundingClientRect().top;
	const row = rows().find((el) => el.getBoundingClientRect().bottom > viewportTop);
	if (!row) return null;
	return {
		key: row.dataset.chatMessageIndex!,
		top: row.getBoundingClientRect().top,
		text: row.textContent?.trim() ?? ''
	};
}

function anchorTop(key: string): number | null {
	const el = feed.querySelector<HTMLElement>(`[data-chat-message-index="${key}"]`);
	return el ? el.getBoundingClientRect().top : null;
}

function metadata() {
	const mounted = rows();
	const divider = feed.querySelector<HTMLElement>('[data-chat-history-divider]');
	const dividerPrevKey = divider?.previousElementSibling?.getAttribute('data-chat-message-index');
	return {
		virtualize,
		retainedCount: Number(feed.dataset.chatRetainedCount ?? mounted.length),
		mountedCount: mounted.length,
		firstKey: mounted[0]?.dataset.chatMessageIndex ?? null,
		lastKey: mounted.at(-1)?.dataset.chatMessageIndex ?? null,
		scrollTop: feed.scrollTop,
		scrollHeight: feed.scrollHeight,
		clientHeight: feed.clientHeight,
		distanceFromBottom: Math.max(0, feed.scrollHeight - feed.clientHeight - feed.scrollTop),
		paused: !!document.querySelector('button[aria-label^="Jump to"]'),
		loading: !!feed.querySelector('[data-chat-history-loading]'),
		error: !!feed.querySelector('[data-chat-history-error]'),
		atStart: !!feed.querySelector('[data-chat-history-start]'),
		hasDivider: !!divider,
		dividerPrevKey: dividerPrevKey ?? null,
		loads: loadLog.length,
		lastLoad: loadLog.at(-1) ?? null
	};
}

function checkAlternatingParity(): { ok: boolean; mismatchIndex: number } {
	const chatRows = rows().filter((el) => !el.hasAttribute('data-chat-system-message'));
	for (let i = 1; i < chatRows.length; i++) {
		const prevPrimary = chatRows[i - 1].classList.contains('bg-content-primary');
		const currPrimary = chatRows[i].classList.contains('bg-content-primary');
		if (prevPrimary === currPrimary) {
			return { ok: false, mismatchIndex: i };
		}
	}
	return { ok: true, mismatchIndex: -1 };
}

window.scrollbackFixture = {
	metadata,
	captureAnchor,
	anchorTop,
	checkAlternatingParity,
	setFailNextLoad: (fail: boolean) => {
		failNextLoad = fail;
	},
	setLoadDelay: (ms: number) => {
		loadDelayMs = ms;
	},
	updateSettings: async (patch: Record<string, any>) => {
		app.updateSettings(patch);
		await frames();
		return metadata();
	},
	scrollUpToTopZone: async (targetScrollTop = 120) => {
		feed.dispatchEvent(new WheelEvent('wheel', { deltaY: -120, bubbles: true }));
		feed.scrollTop = targetScrollTop;
		feed.dispatchEvent(new Event('scroll'));
		await new Promise((resolve) => setTimeout(resolve, 300));
		await frames();
		return metadata();
	},
	scrollToTopPositionWithoutLoad: async (targetScrollTop: number) => {
		feed.dispatchEvent(new WheelEvent('wheel', { deltaY: -120, bubbles: true }));
		feed.scrollTop = targetScrollTop;
		feed.dispatchEvent(new Event('scroll'));
		await new Promise((resolve) => setTimeout(resolve, 300));
		await frames();
		return metadata();
	},
	clickRetry: async () => {
		feed.querySelector<HTMLButtonElement>('[data-chat-history-retry]')!.click();
		await new Promise((resolve) => setTimeout(resolve, loadDelayMs + 80));
		await frames();
		return metadata();
	},
	jumpToBottom: async () => {
		document.querySelector<HTMLButtonElement>('button[aria-label^="Jump to"]')!.click();
		await frames();
		return metadata();
	},
	waitRetainedCount: async (expected: number) => {
		for (let i = 0; i < 400; i++) {
			await tick();
			if (metadata().retainedCount === expected && !metadata().loading) {
				await frames();
				return metadata();
			}
			await new Promise((resolve) => setTimeout(resolve, 10));
		}
		throw new Error(
			`Timed out waiting for retainedCount=${expected}, got ${JSON.stringify(metadata())}`
		);
	},
	waitCondition: async (fn: () => boolean) => {
		for (let i = 0; i < 400; i++) {
			await tick();
			if (fn()) {
				await frames();
				return metadata();
			}
			await new Promise((resolve) => setTimeout(resolve, 10));
		}
		throw new Error(`Timed out waiting for condition: ${JSON.stringify(metadata())}`);
	},
	waitForError: async () => {
		for (let i = 0; i < 400; i++) {
			await tick();
			if (metadata().error) {
				await frames();
				return metadata();
			}
			await new Promise((resolve) => setTimeout(resolve, 10));
		}
		throw new Error(`Timed out waiting for error: ${JSON.stringify(metadata())}`);
	},
	waitForStart: async () => {
		for (let i = 0; i < 400; i++) {
			await tick();
			if (metadata().atStart && !metadata().loading) {
				await frames();
				return metadata();
			}
			await new Promise((resolve) => setTimeout(resolve, 10));
		}
		throw new Error(`Timed out waiting for beginning-of-history: ${JSON.stringify(metadata())}`);
	},
	emitLive: async (count: number) => {
		emitLive(count);
		await frames();
		return metadata();
	}
};

void (async () => {
	await document.fonts.ready;
	await frames();
	window.fixtureReady = metadata();
})();
