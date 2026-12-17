import { MediaQuery } from 'svelte/reactivity';
import type { ReduceMotionPreference } from '#lib/bindings.ts';

const REDUCED_MOTION_QUERY = '(prefers-reduced-motion: reduce)';

function systemPrefersReducedMotion(): boolean {
	return (
		typeof window !== 'undefined' &&
		typeof window.matchMedia === 'function' &&
		window.matchMedia(REDUCED_MOTION_QUERY).matches
	);
}

const systemReducedMotion =
	typeof window !== 'undefined' && typeof window.matchMedia === 'function'
		? new MediaQuery(REDUCED_MOTION_QUERY)
		: null;

class ReducedMotionState {
	#override = $state<boolean | null>(null);

	get active(): boolean {
		return this.#override ?? systemReducedMotion?.current ?? false;
	}

	setOverride(value: boolean | null): void {
		this.#override = value;
	}
}

export const reducedMotion = new ReducedMotionState();

export function prefersReducedMotion(): boolean {
	if (typeof document !== 'undefined') {
		const attr = document.documentElement.dataset.reduceMotion;
		if (attr === 'true') return true;
		if (attr === 'false') return false;
	}
	return systemPrefersReducedMotion();
}

export function applyReduceMotionPreference(preference: ReduceMotionPreference): () => void {
	if (typeof document === 'undefined' || typeof window === 'undefined') return () => {};
	const root = document.documentElement;
	const media =
		typeof window.matchMedia === 'function' ? window.matchMedia(REDUCED_MOTION_QUERY) : null;

	const update = () => {
		const reduced = preference === 'on' || (preference === 'system' && Boolean(media?.matches));
		root.dataset.reduceMotion = reduced ? 'true' : 'false';
		reducedMotion.setOverride(preference === 'system' ? null : reduced);
	};

	update();

	if (preference !== 'system' || !media) return () => {};

	media.addEventListener('change', update);
	return () => media.removeEventListener('change', update);
}
