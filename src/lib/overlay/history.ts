const DISARM_FALLBACK_TIMEOUT_MS = 120;

export interface OverlayHistoryAdapter {
	push: (state: App.PageState) => Promise<boolean>;
	back: () => void;
}

export function readOverlayHistoryToken(state: unknown): number | null {
	if (!state || typeof state !== 'object') return null;
	const marker = (state as App.PageState).pepoOverlayHistory;
	return typeof marker?.token === 'number' ? marker.token : null;
}

export class OverlayHistoryBridge {
	private readonly adapter: OverlayHistoryAdapter;
	private readonly onBack: () => boolean;
	private nextToken = 0;
	private activeToken: number | null = null;
	private pushing = false;
	private backing = false;
	private queuedBacks = 0;
	private rearm = false;
	private disarmPromise: Promise<void> | null = null;
	private resolveDisarm: (() => void) | null = null;
	private disarmTimer: ReturnType<typeof setTimeout> | null = null;
	private disposed = false;

	constructor(options: { adapter: OverlayHistoryAdapter; onBack: () => boolean }) {
		this.adapter = options.adapter;
		this.onBack = options.onBack;
	}

	get armed(): boolean {
		return this.rearm || (this.activeToken !== null && !this.disarmPromise);
	}

	arm(): boolean {
		if (this.disposed) return false;
		if (this.disarmPromise) {
			this.rearm = true;
			return true;
		}
		if (this.activeToken !== null) return true;
		const token = ++this.nextToken;
		this.activeToken = token;
		this.pushing = true;
		void this.push(token);
		return true;
	}

	private async push(token: number): Promise<void> {
		let pushed = false;
		try {
			pushed = await this.adapter.push({ pepoOverlayHistory: { token } });
		} catch {
			// A cancelled or rejected navigation must never pop the underlying route.
		}
		if (this.activeToken !== token || this.disposed) return;
		this.pushing = false;
		if (!pushed) {
			this.activeToken = null;
			if (!this.disarmPromise && this.queuedBacks) this.onBack();
			this.queuedBacks = 0;
			this.settleDisarm();
			return;
		}
		this.flushBack();
	}

	requestBack(): boolean {
		if (!this.armed || this.disposed) return false;
		this.queuedBacks++;
		this.flushBack();
		return true;
	}

	private flushBack(): void {
		if (this.pushing || this.activeToken === null) return;
		if (this.disarmPromise && !this.disarmTimer) {
			this.disarmTimer = setTimeout(() => {
				this.activeToken = null;
				this.backing = false;
				this.settleDisarm();
			}, DISARM_FALLBACK_TIMEOUT_MS);
		}
		if (this.backing) return;
		if (!this.disarmPromise && !this.queuedBacks) return;
		this.backing = true;
		if (this.queuedBacks) this.queuedBacks--;
		this.adapter.back();
	}

	disarm(): Promise<void> {
		this.rearm = false;
		this.queuedBacks = 0;
		if (this.disarmPromise) return this.disarmPromise;
		if (this.activeToken === null || this.disposed) return Promise.resolve();
		const promise = new Promise<void>((resolve) => {
			this.resolveDisarm = resolve;
		});
		this.disarmPromise = promise;
		this.flushBack();
		return promise;
	}

	afterDisarm(callback: () => void): void {
		if (!this.armed && !this.disarmPromise) {
			callback();
			return;
		}
		void this.disarm().then(() => {
			if (!this.disposed) callback();
		});
	}

	invalidate(): void {
		this.activeToken = null;
		this.pushing = false;
		this.backing = false;
		this.queuedBacks = 0;
		this.rearm = false;
		this.settleDisarm();
	}

	dispose(): void {
		this.disposed = true;
		this.invalidate();
	}

	private settleDisarm(): void {
		if (this.disarmTimer !== null) clearTimeout(this.disarmTimer);
		this.disarmTimer = null;
		this.resolveDisarm?.();
		this.resolveDisarm = null;
		this.disarmPromise = null;
		if (this.rearm) {
			this.rearm = false;
			this.arm();
		}
	}

	observe(state: App.PageState): void {
		if (this.disposed) return;
		const token = readOverlayHistoryToken(state);
		if (token === this.activeToken) return;
		if (token !== null) {
			// Forward can revisit a dismissed overlay. Skip its stale marker.
			this.activeToken = token;
			this.pushing = false;
			void this.disarm();
			return;
		}
		if (this.pushing && !this.backing) return;
		this.activeToken = null;
		this.backing = false;
		if (this.disarmPromise) {
			this.settleDisarm();
		} else if (this.onBack()) {
			this.arm();
		} else {
			this.queuedBacks = 0;
		}
	}
}
