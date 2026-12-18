export interface SentHistoryStep {
	handled: boolean;
	value: string | null;
}

export function roomHistoryKey(provider: string, channelLogin: string): string {
	return `${provider.trim().toLowerCase()}:${channelLogin.trim().toLowerCase()}`;
}

export class SentMessageHistoryStore {
	private readonly byRoom = new Map<string, string[]>();
	private _generation = 0;

	get generation(): number {
		return this._generation;
	}

	record(roomKey: string, message: string): void {
		if (!roomKey || message.length === 0) return;
		let list = this.byRoom.get(roomKey);
		if (!list) {
			list = [];
			this.byRoom.set(roomKey, list);
		}
		if (list.at(-1) === message) return;
		list.push(message);
	}

	entries(roomKey: string): readonly string[] {
		return this.byRoom.get(roomKey) ?? [];
	}

	clear(): void {
		this.byRoom.clear();
		this._generation += 1;
	}

	createNavigator(roomKey: string): SentHistoryNavigator {
		return new SentHistoryNavigator(this, roomKey);
	}
}

export class SentHistoryNavigator {
	private index: number | null = null;
	private savedDraft = '';
	private generation: number;

	constructor(
		private readonly store: SentMessageHistoryStore,
		private readonly roomKey: string
	) {
		this.generation = store.generation;
	}

	private syncGeneration(): void {
		if (this.generation !== this.store.generation) {
			this.reset();
		}
	}

	reset(): void {
		this.index = null;
		this.savedDraft = '';
		this.generation = this.store.generation;
	}

	previous(currentInput: string): SentHistoryStep {
		this.syncGeneration();
		const list = this.store.entries(this.roomKey);
		if (list.length === 0) {
			this.reset();
			return { handled: false, value: null };
		}
		if (this.index === null) {
			this.savedDraft = currentInput;
			this.index = list.length - 1;
			return { handled: true, value: list[this.index] };
		}
		const clamped = Math.min(this.index, list.length - 1);
		if (clamped === 0) {
			this.index = 0;
			return { handled: true, value: null };
		}
		this.index = clamped - 1;
		return { handled: true, value: list[this.index] };
	}

	next(): SentHistoryStep {
		this.syncGeneration();
		if (this.index === null) {
			return { handled: false, value: null };
		}
		const list = this.store.entries(this.roomKey);
		if (list.length === 0) {
			this.reset();
			return { handled: false, value: null };
		}
		if (this.index < list.length - 1) {
			this.index += 1;
			return { handled: true, value: list[this.index] };
		}
		const restored = this.savedDraft;
		this.reset();
		return { handled: true, value: restored };
	}
}
