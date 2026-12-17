import { SvelteMap, SvelteSet } from 'svelte/reactivity';
import type { ChatSendErrorKind } from '#lib/bindings.ts';
import { formatCooldownMessage, type ChatSendFeedbackTone } from '#lib/chat/send-errors.ts';

export type ChatNoticeTone = ChatSendFeedbackTone | 'info';
export type ChatNoticePauseReason = 'hover' | 'focus';

export interface ChatNoticeCooldown {
	kind: ChatSendErrorKind;
	fallback: string;
	expiresAt: number;
}

export interface ChatNoticeItem {
	id: string;
	key: string;
	tone: ChatNoticeTone;
	message: string;
	countdown: ChatNoticeCooldown | null;
	dismissible: boolean;
}

export interface PushChatNoticeOptions {
	key?: string;
	tone?: ChatNoticeTone;
	timeoutMs?: number;
	countdown?: { kind: ChatSendErrorKind; retryAfterMs: number } | null;
	dismissible?: boolean;
}

interface InternalNoticeEntry extends ChatNoticeItem {
	remainingMs: number;
	timerStartedAt: number | null;
	dismissTimer: ReturnType<typeof setTimeout> | undefined;
	cooldownTimer: ReturnType<typeof setInterval> | undefined;
	pausedReasons: Set<ChatNoticePauseReason>;
}

const DEFAULT_TIMEOUT_MS = 5000;
const COOLDOWN_TICK_MS = 250;
const DEFAULT_MAX_VISIBLE = 3;

export class ChatNoticeDockController {
	items = $state.raw<ChatNoticeItem[]>([]);

	private readonly maxVisible: number;
	private readonly entries = new SvelteMap<string, InternalNoticeEntry>();
	private nextId = 1;
	private disposed = false;

	constructor(options: { maxVisible?: number } = {}) {
		this.maxVisible = Math.max(1, options.maxVisible ?? DEFAULT_MAX_VISIBLE);
	}

	push(message: string, options: PushChatNoticeOptions = {}): string | null {
		if (this.disposed) return null;

		const {
			key = 'composer',
			tone = 'error',
			timeoutMs = DEFAULT_TIMEOUT_MS,
			countdown = null,
			dismissible = true
		} = options;

		const existing = this.findByKey(key);
		const id = existing ? existing.id : `chat-notice-${this.nextId++}`;
		const pausedReasons = existing
			? existing.pausedReasons
			: new SvelteSet<ChatNoticePauseReason>();

		if (existing) {
			this.clearEntryTimers(existing);
		} else {
			while (this.entries.size >= this.maxVisible) {
				const oldestKey = this.entries.keys().next().value;
				if (!oldestKey) break;
				const oldest = this.entries.get(oldestKey);
				if (oldest) this.clearEntryTimers(oldest);
				this.entries.delete(oldestKey);
			}
		}

		let resolvedCountdown: ChatNoticeCooldown | null = null;
		let resolvedMessage = message;
		if (countdown && countdown.retryAfterMs > 0) {
			const expiresAt = Date.now() + countdown.retryAfterMs;
			resolvedCountdown = { kind: countdown.kind, fallback: message, expiresAt };
			resolvedMessage = formatCooldownMessage(countdown.kind, countdown.retryAfterMs, message);
		}

		const entry: InternalNoticeEntry = {
			id,
			key,
			tone,
			message: resolvedMessage,
			countdown: resolvedCountdown,
			dismissible,
			remainingMs: timeoutMs > 0 && Number.isFinite(timeoutMs) ? timeoutMs : Infinity,
			timerStartedAt: null,
			dismissTimer: undefined,
			cooldownTimer: undefined,
			pausedReasons
		};

		this.entries.set(id, entry);
		if (resolvedCountdown) {
			this.startCooldownTimer(entry);
		}
		this.startDismissTimer(entry);
		this.syncItems();
		return id;
	}

	dismiss(id: string): void {
		const entry = this.entries.get(id);
		if (!entry) return;
		this.clearEntryTimers(entry);
		this.entries.delete(id);
		this.syncItems();
	}

	clearByKey(key: string): void {
		const entry = this.findByKey(key);
		if (!entry) return;
		this.dismiss(entry.id);
	}

	clearByTone(tone: ChatNoticeTone): void {
		let changed = false;
		for (const [id, entry] of this.entries) {
			if (entry.tone !== tone) continue;
			this.clearEntryTimers(entry);
			this.entries.delete(id);
			changed = true;
		}
		if (changed) this.syncItems();
	}

	pause(id: string, reason: ChatNoticePauseReason): void {
		const entry = this.entries.get(id);
		if (!entry) return;
		if (entry.pausedReasons.size === 0 && entry.dismissTimer !== undefined) {
			const elapsed = Date.now() - (entry.timerStartedAt ?? Date.now());
			entry.remainingMs = Math.max(0, entry.remainingMs - elapsed);
			clearTimeout(entry.dismissTimer);
			entry.dismissTimer = undefined;
			entry.timerStartedAt = null;
		}
		entry.pausedReasons.add(reason);
	}

	resume(id: string, reason: ChatNoticePauseReason): void {
		const entry = this.entries.get(id);
		if (!entry) return;
		entry.pausedReasons.delete(reason);
		if (entry.pausedReasons.size > 0) return;
		if (Number.isFinite(entry.remainingMs) && entry.remainingMs <= 0) {
			this.dismiss(id);
			return;
		}
		this.startDismissTimer(entry);
	}

	dispose(): void {
		this.disposed = true;
		for (const entry of this.entries.values()) {
			this.clearEntryTimers(entry);
		}
		this.entries.clear();
		this.items = [];
	}

	private findByKey(key: string): InternalNoticeEntry | undefined {
		for (const entry of this.entries.values()) {
			if (entry.key === key) return entry;
		}
		return undefined;
	}

	private startDismissTimer(entry: InternalNoticeEntry): void {
		if (this.disposed) return;
		if (entry.dismissTimer !== undefined) {
			clearTimeout(entry.dismissTimer);
			entry.dismissTimer = undefined;
		}
		if (!Number.isFinite(entry.remainingMs) || entry.remainingMs <= 0) return;
		if (entry.pausedReasons.size > 0) return;
		entry.timerStartedAt = Date.now();
		entry.dismissTimer = setTimeout(() => {
			this.dismiss(entry.id);
		}, entry.remainingMs);
	}

	private startCooldownTimer(entry: InternalNoticeEntry): void {
		if (this.disposed || !entry.countdown) return;
		entry.cooldownTimer = setInterval(() => {
			if (this.disposed || !entry.countdown) {
				clearInterval(entry.cooldownTimer);
				entry.cooldownTimer = undefined;
				return;
			}
			const remainingMs = entry.countdown.expiresAt - Date.now();
			if (remainingMs <= 0) {
				this.dismiss(entry.id);
				return;
			}
			const nextMessage = formatCooldownMessage(
				entry.countdown.kind,
				remainingMs,
				entry.countdown.fallback
			);
			if (nextMessage !== entry.message) {
				entry.message = nextMessage;
				this.syncItems();
			}
		}, COOLDOWN_TICK_MS);
	}

	private clearEntryTimers(entry: InternalNoticeEntry): void {
		if (entry.dismissTimer !== undefined) {
			clearTimeout(entry.dismissTimer);
			entry.dismissTimer = undefined;
		}
		if (entry.cooldownTimer !== undefined) {
			clearInterval(entry.cooldownTimer);
			entry.cooldownTimer = undefined;
		}
		entry.timerStartedAt = null;
	}

	private syncItems(): void {
		this.items = [...this.entries.values()].map(
			({ id, key, tone, message, countdown, dismissible }) => ({
				id,
				key,
				tone,
				message,
				countdown,
				dismissible
			})
		);
	}
}
