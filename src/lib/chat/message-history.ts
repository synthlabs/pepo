import type { ChatSettings } from '#lib/bindings.ts';

export type MessageHistoryState = Pick<
	ChatSettings,
	| 'message_limit'
	| 'pause_message_gc_while_paused'
	| 'batch_live_messages'
	| 'message_batch_interval_ms'
	| 'message_gc_interval_ms'
> & {
	paused: boolean;
	interacting: boolean;
	message_count: number;
	defer_gc?: boolean;
	keep_paused_history?: boolean;
};

interface MessageHistoryCallbacks<T> {
	getState: () => MessageHistoryState;
	append: (messages: T[]) => void;
	trim: (count: number, replacesAll: boolean) => void;
}

export class MessageHistoryScheduler<T> {
	private pending: T[] = [];
	private messageTimer: ReturnType<typeof setTimeout> | undefined;
	private gcTimer: ReturnType<typeof setTimeout> | undefined;
	private messageInterval = 0;
	private gcInterval = 0;
	private disposed = false;

	constructor(private callbacks: MessageHistoryCallbacks<T>) {}

	enqueue(message: T): void {
		if (this.disposed) return;
		this.pending.push(message);
		this.update();
	}

	update(): void {
		if (this.disposed) return;
		const state = this.callbacks.getState();
		if (!state.paused && !state.batch_live_messages) {
			this.flushMessages();
		} else if (this.pending.length > 0) {
			if (this.messageInterval !== state.message_batch_interval_ms) this.cancelMessageTimer();
			if (this.messageTimer === undefined) {
				this.messageInterval = state.message_batch_interval_ms;
				this.messageTimer = setTimeout(() => this.flushMessages(), this.messageInterval);
			}
		}

		this.scheduleGarbageCollection();
	}

	flushMessages(): void {
		this.cancelMessageTimer();
		if (this.disposed || this.pending.length === 0) return;
		const batch = this.pending;
		this.pending = [];
		this.callbacks.append(batch);
		this.scheduleGarbageCollection();
	}

	resume(options?: { deferGc?: boolean }): void {
		if (this.disposed) return;
		this.cancelGcTimer();
		const state = this.callbacks.getState();
		const replacesAll = this.pending.length >= state.message_limit;
		this.flushMessages();
		if (!options?.deferGc || replacesAll) {
			this.collectGarbage(replacesAll);
		}
	}

	collectGarbageStep(maxCount?: number): boolean {
		this.cancelGcTimer();
		if (this.disposed) return false;
		const state = this.callbacks.getState();
		if (!this.canCollect(state)) return false;
		const excess = state.message_count - state.message_limit;
		const count = maxCount !== undefined && maxCount > 0 ? Math.min(excess, maxCount) : excess;
		this.callbacks.trim(count, false);
		return this.canCollect(this.callbacks.getState());
	}

	reset(): void {
		this.cancelMessageTimer();
		this.cancelGcTimer();
		this.pending = [];
	}

	pendingMessages(): readonly T[] {
		return this.pending;
	}

	transformPending(transform: (pending: readonly T[]) => T[]): void {
		if (this.disposed || this.pending.length === 0) return;
		const next = transform(this.pending);
		if (next === this.pending) return;
		this.pending = next;
		if (this.pending.length === 0) this.cancelMessageTimer();
	}

	dispose(): void {
		this.disposed = true;
		this.cancelMessageTimer();
		this.cancelGcTimer();
		this.pending = [];
	}

	private canCollect(state: MessageHistoryState): boolean {
		return (
			state.message_count > state.message_limit &&
			!state.interacting &&
			(!state.paused || (!state.pause_message_gc_while_paused && !state.keep_paused_history))
		);
	}

	private scheduleGarbageCollection(): void {
		if (this.disposed) return;
		const state = this.callbacks.getState();
		if (state.defer_gc || !this.canCollect(state)) {
			this.cancelGcTimer();
			return;
		}
		if (this.gcInterval !== state.message_gc_interval_ms) this.cancelGcTimer();
		if (this.gcTimer === undefined) {
			this.gcInterval = state.message_gc_interval_ms;
			this.gcTimer = setTimeout(() => this.collectGarbage(), this.gcInterval);
		}
	}

	private collectGarbage(replacesAll = false): void {
		this.cancelGcTimer();
		if (this.disposed) return;
		const state = this.callbacks.getState();
		if (this.canCollect(state)) {
			this.callbacks.trim(state.message_count - state.message_limit, replacesAll);
		}
	}

	private cancelMessageTimer(): void {
		if (this.messageTimer !== undefined) clearTimeout(this.messageTimer);
		this.messageTimer = undefined;
	}

	private cancelGcTimer(): void {
		if (this.gcTimer !== undefined) clearTimeout(this.gcTimer);
		this.gcTimer = undefined;
	}
}
