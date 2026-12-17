import type { NetworkHealthSnapshot, NetworkIssue } from '#lib/bindings.ts';

export const TRANSIENT_WARNING_DELAY_MS = 60_000;

export interface NetworkHealthState {
	issues: NetworkIssue[];
	visibleIssues: NetworkIssue[];
}

export interface NetworkHealthOptions {
	warningDelayMs?: number;
	now?: () => number;
}

interface GraceEntry {
	revealAt: number;
	revealed: boolean;
}

export function isImmediateNetworkIssue(issue: NetworkIssue): boolean {
	return issue.core || !issue.retryable;
}

export class NetworkHealth {
	private native: NetworkHealthSnapshot = { revision: 0, issues: [] };
	private external = new Map<string, NetworkIssue>();
	private grace = new Map<string, GraceEntry>();
	private revealTimer: ReturnType<typeof setTimeout> | null = null;
	private listeners = new Set<(state: NetworkHealthState) => void>();
	private readonly warningDelayMs: number;
	private readonly now: () => number;

	constructor(options: NetworkHealthOptions = {}) {
		this.warningDelayMs = options.warningDelayMs ?? TRANSIENT_WARNING_DELAY_MS;
		this.now = options.now ?? (() => Date.now());
	}

	subscribe(listener: (state: NetworkHealthState) => void) {
		this.listeners.add(listener);
		listener(this.snapshot());
		return () => {
			this.listeners.delete(listener);
		};
	}

	receive(snapshot: NetworkHealthSnapshot) {
		if (snapshot.revision < this.native.revision) return;
		this.native = snapshot;
		this.reconcile();
	}

	setExternal(
		id: string,
		feature: string,
		message: string | null,
		cached = false,
		options: { retryable?: boolean; retryAt?: number; newAttempt?: boolean } = {}
	) {
		if (message === null) {
			if (!this.external.delete(id)) return;
		} else {
			const previous = this.external.get(id);
			if (
				previous?.message === message &&
				previous.cached === cached &&
				previous.retryable === (options.retryable ?? true) &&
				previous.retry_at === (options.retryAt ?? null) &&
				!options.newAttempt
			)
				return;
			this.external.set(id, {
				id,
				feature,
				message,
				category: 'request',
				failures: (previous?.failures ?? 0) + 1,
				affected: 1,
				cached,
				last_failure_at: this.now(),
				retry_at: options.retryAt ?? null,
				retryable: options.retryable ?? true,
				core: false,
				can_retry: false
			});
		}
		this.reconcile();
	}

	issues(): NetworkIssue[] {
		return [...this.native.issues, ...this.external.values()];
	}

	visibleIssues(): NetworkIssue[] {
		const currentTime = this.now();
		return this.issues().filter((issue) => {
			if (isImmediateNetworkIssue(issue)) return true;
			const entry = this.grace.get(issue.id);
			return entry !== undefined && (entry.revealed || currentTime >= entry.revealAt);
		});
	}

	dispose() {
		if (this.revealTimer !== null) {
			clearTimeout(this.revealTimer);
			this.revealTimer = null;
		}
	}

	private snapshot(): NetworkHealthState {
		return {
			issues: this.issues(),
			visibleIssues: this.visibleIssues()
		};
	}

	private reconcile() {
		const active = this.issues();
		const currentTime = this.now();
		const activeIds = new Set(active.map((issue) => issue.id));

		for (const id of this.grace.keys()) {
			if (!activeIds.has(id)) {
				this.grace.delete(id);
			}
		}

		for (const issue of active) {
			const existing = this.grace.get(issue.id);
			if (isImmediateNetworkIssue(issue)) {
				this.grace.set(issue.id, {
					revealAt: existing?.revealAt ?? currentTime,
					revealed: true
				});
			} else if (!existing) {
				this.grace.set(issue.id, {
					revealAt: currentTime + this.warningDelayMs,
					revealed: this.warningDelayMs <= 0
				});
			} else if (!existing.revealed && currentTime >= existing.revealAt) {
				existing.revealed = true;
			}
		}

		this.scheduleNextReveal(currentTime);
		this.publish(active, currentTime);
	}

	private scheduleNextReveal(currentTime: number) {
		if (this.revealTimer !== null) {
			clearTimeout(this.revealTimer);
			this.revealTimer = null;
		}
		let earliestRevealAt: number | undefined;
		for (const entry of this.grace.values()) {
			if (entry.revealed) continue;
			if (earliestRevealAt === undefined || entry.revealAt < earliestRevealAt) {
				earliestRevealAt = entry.revealAt;
			}
		}
		if (earliestRevealAt === undefined) return;
		const delayMs = Math.max(0, earliestRevealAt - currentTime);
		this.revealTimer = setTimeout(() => {
			this.revealTimer = null;
			this.reconcile();
		}, delayMs);
	}

	private publish(active: NetworkIssue[], currentTime: number) {
		const visibleIssues = active.filter((issue) => {
			if (isImmediateNetworkIssue(issue)) return true;
			const entry = this.grace.get(issue.id);
			return entry !== undefined && (entry.revealed || currentTime >= entry.revealAt);
		});
		const state: NetworkHealthState = { issues: active, visibleIssues };
		for (const listener of this.listeners) listener(state);
	}
}

export const networkHealth = new NetworkHealth();
import.meta.hot?.dispose(() => networkHealth.dispose());
