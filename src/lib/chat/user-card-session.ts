import type { UserCardState } from '#lib/bindings.ts';

export interface UserCardApi {
	listen: (receive: (state: UserCardState) => void) => Promise<() => void>;
	snapshot: () => Promise<UserCardState | null>;
	ready: () => Promise<void>;
	onError?: (error: unknown) => void;
}

export class UserCardSession {
	private revision = -1;
	private generation = 0;
	private readyStarted = false;
	private unlisten?: () => void;

	constructor(
		private api: UserCardApi,
		private publish: (state: UserCardState) => void
	) {}

	async start(): Promise<void> {
		this.stop();
		const generation = this.generation;
		let awaitingStart = true;
		let hasState = false;
		const runReady = () => {
			if (this.readyStarted || generation !== this.generation) return;
			this.readyStarted = true;
			void Promise.resolve()
				.then(() => {
					if (generation !== this.generation) return;
					return this.api.ready();
				})
				.catch((error) => {
					if (generation === this.generation) this.api.onError?.(error);
				});
		};
		const receive = (state: UserCardState) => {
			if (generation !== this.generation || state.revision < this.revision) return;
			this.revision = state.revision;
			hasState = true;
			this.publish(state);
			if (!awaitingStart) runReady();
		};
		const unlisten = await this.api.listen(receive);
		if (generation !== this.generation) {
			unlisten();
			return;
		}
		this.unlisten = unlisten;
		const initial = await this.api.snapshot();
		if (generation !== this.generation) return;
		if (initial !== null) receive(initial);
		awaitingStart = false;
		if (hasState && !this.readyStarted && generation === this.generation) {
			this.readyStarted = true;
			await this.api.ready();
		}
	}

	stop(): void {
		this.generation += 1;
		this.revision = -1;
		this.readyStarted = false;
		this.unlisten?.();
		this.unlisten = undefined;
	}
}
