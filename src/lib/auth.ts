import type { AuthPhase, AuthState } from '#lib/bindings.ts';

export function hasUsableAuth(authState: AuthState): boolean {
	return authState.phase === 'authorized' && authState.token !== null;
}

export function isDeviceCodePhase(phase: AuthPhase): boolean {
	return phase === 'showingDeviceCode' || phase === 'waitingForAuth';
}

export function isLoginPending(phase: AuthPhase): boolean {
	return phase === 'waitingForDeviceCode' || isDeviceCodePhase(phase);
}

export function getActivationUrl(
	authState: Pick<AuthState, 'device_code' | 'verification_uri'>
): string {
	const explicit = authState.verification_uri.trim();
	if (explicit.length > 0) return explicit;
	const code = authState.device_code.trim();
	if (code.length === 0) return '';
	return `https://www.twitch.tv/activate?device-code=${encodeURIComponent(code)}`;
}

export async function copyTextToClipboard(text: string): Promise<boolean> {
	if (!text) return false;
	try {
		if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
			await navigator.clipboard.writeText(text);
			return true;
		}
	} catch {
		// Fall through to legacy selection copy when WebView clipboard API rejects.
	}

	if (typeof document === 'undefined' || !document.body) return false;
	const textarea = document.createElement('textarea');
	textarea.value = text;
	textarea.setAttribute('readonly', '');
	textarea.style.position = 'fixed';
	textarea.style.opacity = '0';
	textarea.style.pointerEvents = 'none';
	document.body.appendChild(textarea);
	textarea.select();
	try {
		return document.execCommand('copy');
	} catch {
		return false;
	} finally {
		document.body.removeChild(textarea);
	}
}
