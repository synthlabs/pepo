import { afterEach, describe, expect, it, vi } from 'vitest';
import type { AuthState, UserToken } from '#lib/bindings.ts';
import {
	copyTextToClipboard,
	getActivationUrl,
	hasUsableAuth,
	isDeviceCodePhase,
	isLoginPending
} from '#lib/auth.ts';

const token: UserToken = {
	access_token: 'access',
	client_id: 'client',
	login: 'viewer',
	user_id: '1234',
	refresh_token: 'refresh',
	expires_in: 3600,
	profile_image_url: '',
	scopes: null
};

function authState(state: Partial<AuthState>): AuthState {
	return {
		phase: 'unauthorized',
		device_code: '',
		verification_uri: '',
		token: null,
		...state
	};
}

describe('auth helpers', () => {
	afterEach(() => {
		vi.restoreAllMocks();
	});

	it('requires authorized phase and a token', () => {
		expect(hasUsableAuth(authState({ phase: 'authorized', token }))).toBe(true);
		expect(hasUsableAuth(authState({ phase: 'authorized', token: null }))).toBe(false);
		expect(hasUsableAuth(authState({ phase: 'unauthorized', token }))).toBe(false);
	});

	it('rejects in-progress auth states', () => {
		expect(hasUsableAuth(authState({ phase: 'waitingForDeviceCode' }))).toBe(false);
		expect(hasUsableAuth(authState({ phase: 'showingDeviceCode' }))).toBe(false);
		expect(hasUsableAuth(authState({ phase: 'waitingForAuth' }))).toBe(false);
		expect(hasUsableAuth(authState({ phase: 'failedAuth' }))).toBe(false);
	});

	it('identifies pending login phases', () => {
		expect(isLoginPending('waitingForDeviceCode')).toBe(true);
		expect(isLoginPending('showingDeviceCode')).toBe(true);
		expect(isLoginPending('waitingForAuth')).toBe(true);
		expect(isLoginPending('unauthorized')).toBe(false);
		expect(isLoginPending('failedAuth')).toBe(false);
		expect(isLoginPending('authorized')).toBe(false);
	});

	it('identifies device code phases', () => {
		expect(isDeviceCodePhase('showingDeviceCode')).toBe(true);
		expect(isDeviceCodePhase('waitingForAuth')).toBe(true);
		expect(isDeviceCodePhase('unauthorized')).toBe(false);
		expect(isDeviceCodePhase('waitingForDeviceCode')).toBe(false);
		expect(isDeviceCodePhase('failedAuth')).toBe(false);
		expect(isDeviceCodePhase('authorized')).toBe(false);
	});

	it('prefers verification_uri and falls back to Twitch activate URL', () => {
		expect(
			getActivationUrl({
				device_code: 'RCHBGSBT',
				verification_uri: 'https://www.twitch.tv/activate?device-code=EXACT123'
			})
		).toBe('https://www.twitch.tv/activate?device-code=EXACT123');
		expect(
			getActivationUrl({
				device_code: 'RCHBGSBT',
				verification_uri: '   '
			})
		).toBe('https://www.twitch.tv/activate?device-code=RCHBGSBT');
		expect(getActivationUrl({ device_code: '', verification_uri: '' })).toBe('');
	});

	it('copies text with clipboard API and falls back when unavailable', async () => {
		expect(await copyTextToClipboard('')).toBe(false);

		const writeText = vi.fn().mockResolvedValue(undefined);
		Object.defineProperty(navigator, 'clipboard', {
			value: { writeText },
			configurable: true
		});
		expect(await copyTextToClipboard('RCHBGSBT')).toBe(true);
		expect(writeText).toHaveBeenCalledWith('RCHBGSBT');

		writeText.mockRejectedValueOnce(new Error('denied'));
		const execCommand = vi.fn().mockReturnValue(true);
		Object.defineProperty(document, 'execCommand', {
			value: execCommand,
			configurable: true
		});
		expect(await copyTextToClipboard('FALLBACK')).toBe(true);
		expect(execCommand).toHaveBeenCalledWith('copy');
	});
});
