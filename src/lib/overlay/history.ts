const SVELTEKIT_STATES_KEY = 'sveltekit:states';
const DISARM_FALLBACK_TIMEOUT_MS = 120;

export interface OverlayHistoryMarker {
	token: number;
}

export interface OverlayHistoryAdapter {
	pushState: (url: string, state: App.PageState) => void;
	back: () => void;
	addPopstateListener: (listener: (event: PopStateEvent) => void) => () => void;
}

export interface OverlayHistoryBridgeOptions {
	adapter: OverlayHistoryAdapter;
	onBack: () => boolean;
	disarmTimeoutMs?: number;
}

export function readOverlayHistoryToken(state: unknown): number | null {
	if (!state || typeof state !== 'object') return null;
	const record = state as Record<string, unknown>;
	const nested = record[SVELTEKIT_STATES_KEY];
	const candidates = [nested, record];
	for (const candidate of candidates) {
		if (!candidate || typeof candidate !== 'object') continue;
		const marker = (candidate as Record<string, unknown>).pepoOverlayHistory;
		if (
			marker &&
			typeof marker === 'object' &&
			typeof (marker as Record<string, unknown>).token === 'number'
		) {
			return (marker as OverlayHistoryMarker).token;
		}
	}
	return null;
}

export class OverlayHistoryBridge {
	private readonly adapter: OverlayHistoryAdapter;
	private readonly onBack: () => boolean;
	private readonly disarmTimeoutMs: number;
	private readonly removePopstateListener: () => void;

	private nextToken = 0;
	private activeToken: number | null = null;
	private pendingInternalPops = 0;
	private disarmPromise: Promise<void> | null = null;
	private resolveDisarm: (() => void) | null = null;
	private disarmTimer: ReturnType<typeof setTimeout> | null = null;
	private disposed = false;

	constructor(options: OverlayHistoryBridgeOptions) {
		this.adapter = options.adapter;
		this.onBack = options.onBack;
		this.disarmTimeoutMs = options.disarmTimeoutMs ?? DISARM_FALLBACK_TIMEOUT_MS;
		this.removePopstateListener = this.adapter.addPopstateListener((event) => {
			this.handlePopstate(event);
		});
	}

	get armed(): boolean {
		return this.activeToken !== null;
	}

	arm(): boolean {
		if (this.disposed) return false;
		if (this.activeToken !== null) return true;
		const token = ++this.nextToken;
		try {
			this.adapter.pushState('', { pepoOverlayHistory: { token } });
			this.activeToken = token;
			return true;
		} catch {
			return false;
		}
	}

	disarm(): Promise<void> {
		if (this.disposed) return Promise.resolve();
		if (this.activeToken === null) {
			return this.disarmPromise ?? Promise.resolve();
		}
		this.activeToken = null;
		return this.scheduleInternalBack();
	}

	requestBack(): boolean {
		if (this.disposed || this.activeToken === null) return false;
		this.adapter.back();
		return true;
	}

	afterDisarm(callback: () => void): void {
		if (this.disposed) {
			callback();
			return;
		}
		if (this.activeToken !== null) {
			void this.disarm().then(() => {
				callback();
			});
			return;
		}
		if (this.disarmPromise) {
			void this.disarmPromise.then(() => {
				callback();
			});
			return;
		}
		callback();
	}

	invalidate(): void {
		this.activeToken = null;
	}

	dispose(): void {
		if (this.disposed) return;
		this.disposed = true;
		this.activeToken = null;
		this.pendingInternalPops = 0;
		this.settleDisarm();
		this.removePopstateListener();
	}

	private scheduleInternalBack(): Promise<void> {
		this.pendingInternalPops += 1;
		if (!this.disarmPromise) {
			this.disarmPromise = new Promise<void>((resolve) => {
				this.resolveDisarm = resolve;
			});
		}
		this.clearDisarmTimer();
		this.disarmTimer = setTimeout(() => {
			this.pendingInternalPops = 0;
			this.settleDisarm();
		}, this.disarmTimeoutMs);
		this.adapter.back();
		return this.disarmPromise;
	}

	private clearDisarmTimer(): void {
		if (this.disarmTimer !== null) {
			clearTimeout(this.disarmTimer);
			this.disarmTimer = null;
		}
	}

	private settleDisarm(): void {
		this.clearDisarmTimer();
		const resolve = this.resolveDisarm;
		this.resolveDisarm = null;
		this.disarmPromise = null;
		resolve?.();
	}

	private handlePopstate(event: PopStateEvent): void {
		if (this.disposed) return;
		const entryToken = readOverlayHistoryToken(event.state);

		if (this.pendingInternalPops > 0) {
			this.pendingInternalPops -= 1;
			if (this.pendingInternalPops === 0) {
				this.settleDisarm();
			}
			return;
		}

		// Stale sentinel entry (e.g., Forward into a dismissed overlay or Back across an unmanaged route).
		if (entryToken !== null && entryToken !== this.activeToken) {
			this.activeToken = null;
			this.scheduleInternalBack();
			return;
		}

		if (this.activeToken !== null && entryToken !== this.activeToken) {
			this.activeToken = null;
			const stillActive = this.onBack();
			if (stillActive && !this.disposed) {
				this.arm();
			}
		}
	}
}

export function createOverlayHistoryBridge(options: {
	pushState: (url: string, state: App.PageState) => void;
	onBack: () => boolean;
}): OverlayHistoryBridge {
	return new OverlayHistoryBridge({
		adapter: {
			pushState: options.pushState,
			back: () => window.history.back(),
			addPopstateListener: (listener) => {
				window.addEventListener('popstate', listener);
				return () => window.removeEventListener('popstate', listener);
			}
		},
		onBack: options.onBack
	});
}
