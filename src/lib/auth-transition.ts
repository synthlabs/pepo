export const GOOSE_MOVE_DURATION_MS = 520;
export const GOOSE_MOVE_EASING = 'cubic-bezier(0.16, 1, 0.3, 1)';
export const SIDEBAR_ENTER_DURATION_MS = 720;
export const SIDEBAR_ENTER_EASING = 'cubic-bezier(0.22, 1, 0.36, 1)';
export const CANVAS_FADE_DURATION_MS = 720;
export const HANDOFF_CHECK_FADE_MS = 220;

export interface LoginHandoffRect {
	left: number;
	top: number;
	width: number;
	height: number;
}

export interface LoginHandoffPayload {
	logo: LoginHandoffRect;
	check: LoginHandoffRect | null;
}

interface PendingHandoff {
	payload: LoginHandoffPayload;
	capturedAt: number;
	shellConsumed: boolean;
	logoConsumed: boolean;
}

const HANDOFF_TTL_MS = 2000;
let pending: PendingHandoff | null = null;

function copyRect(rect: LoginHandoffRect): LoginHandoffRect {
	return {
		left: rect.left,
		top: rect.top,
		width: rect.width,
		height: rect.height
	};
}

export function setLoginHandoff(payload: LoginHandoffPayload): void {
	pending = {
		payload: {
			logo: copyRect(payload.logo),
			check: payload.check ? copyRect(payload.check) : null
		},
		capturedAt: performance.now(),
		shellConsumed: false,
		logoConsumed: false
	};
}

export function consumeLoginHandoff(part: 'shell' | 'logo'): LoginHandoffPayload | null {
	if (!pending) return null;
	if (performance.now() - pending.capturedAt > HANDOFF_TTL_MS) {
		pending = null;
		return null;
	}

	if (part === 'shell') {
		if (pending.shellConsumed) return null;
		pending.shellConsumed = true;
	} else {
		if (pending.logoConsumed) return null;
		pending.logoConsumed = true;
	}

	const payload = pending.payload;
	if (pending.shellConsumed && pending.logoConsumed) {
		pending = null;
	}
	return payload;
}

export function clearLoginHandoff(): void {
	pending = null;
}
