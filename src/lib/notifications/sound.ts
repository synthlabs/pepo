export const DESKTOP_NOTIFICATION_SOUND_EVENT = 'desktop_notification_sound';

export interface NotificationAudioGainParam {
	setValueAtTime(value: number, startTime: number): unknown;
	linearRampToValueAtTime(value: number, endTime: number): unknown;
	exponentialRampToValueAtTime(value: number, endTime: number): unknown;
}

export interface NotificationAudioGainNode {
	gain: NotificationAudioGainParam;
	connect(destination: unknown): unknown;
}

export interface NotificationAudioOscillatorNode {
	type: OscillatorType;
	frequency: { setValueAtTime(value: number, startTime: number): unknown };
	connect(destination: unknown): unknown;
	start(when?: number): void;
	stop(when?: number): void;
}

export interface NotificationAudioContext {
	currentTime: number;
	state?: AudioContextState;
	destination: unknown;
	resume?: () => Promise<void>;
	createOscillator(): NotificationAudioOscillatorNode;
	createGain(): NotificationAudioGainNode;
}

let sharedContext: NotificationAudioContext | null = null;

function defaultAudioContextFactory(): NotificationAudioContext | null {
	if (typeof window === 'undefined') return null;
	if (sharedContext) return sharedContext;
	const AudioCtor =
		window.AudioContext ??
		(window as Window & { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
	if (!AudioCtor) return null;
	sharedContext = new AudioCtor();
	return sharedContext;
}

export function playFallbackNotificationSound(
	getAudioContext: () => NotificationAudioContext | null = defaultAudioContextFactory
): void {
	try {
		const ctx = getAudioContext();
		if (!ctx) return;
		if (ctx.state === 'suspended' && ctx.resume) {
			void ctx.resume().catch(() => {});
		}
		const now = ctx.currentTime;
		const notes: [number, number, number][] = [
			[880, now, 0.08],
			[1174.66, now + 0.075, 0.11]
		];
		for (const [frequency, start, duration] of notes) {
			const osc = ctx.createOscillator();
			const gain = ctx.createGain();
			osc.type = 'sine';
			osc.frequency.setValueAtTime(frequency, start);
			gain.gain.setValueAtTime(0.0001, start);
			gain.gain.linearRampToValueAtTime(0.14, start + 0.01);
			gain.gain.exponentialRampToValueAtTime(0.0001, start + duration);
			osc.connect(gain);
			gain.connect(ctx.destination);
			osc.start(start);
			osc.stop(start + duration + 0.01);
		}
	} catch {
		// Audio playback is best-effort; ignore unavailable or blocked Web Audio contexts.
	}
}

export function bindNotificationSoundFallback(deps: {
	listen: (event: string, handler: () => void) => Promise<() => void>;
	play?: () => void;
}): () => void {
	const play = deps.play ?? (() => playFallbackNotificationSound());
	let active = true;
	let unlisten: (() => void) | null = null;

	void deps
		.listen(DESKTOP_NOTIFICATION_SOUND_EVENT, () => {
			if (!active) return;
			play();
		})
		.then((stop) => {
			if (!active) {
				stop();
			} else {
				unlisten = stop;
			}
		})
		.catch(() => {});

	return () => {
		active = false;
		unlisten?.();
		unlisten = null;
	};
}
