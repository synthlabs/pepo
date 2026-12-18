import { flushSync, tick } from 'svelte';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { AuthState } from '#lib/bindings.ts';
import { createSyncedStoreMock, MockChannel } from '../../support/unit/synced-store-mock';

const harness = vi.hoisted(() => ({
	mock: null as ReturnType<typeof createSyncedStoreMock> | null,
	capturedErrors: [] as { error: unknown; options?: { source?: string; title?: string } }[]
}));

vi.mock('@tauri-apps/api/core', () => ({
	Channel: MockChannel,
	invoke: async (command: string, args: Record<string, unknown>) => {
		const result = await harness.mock!.invoke(command, args);
		if (result === undefined) throw new Error(`Unexpected command ${command}`);
		return result;
	}
}));

vi.mock('#lib/errors/controller.ts', () => ({
	appErrors: {
		capture(error: unknown, options?: { source?: string; title?: string }) {
			harness.capturedErrors.push({ error, options });
		}
	}
}));

async function flushEffects() {
	flushSync();
	await tick();
	flushSync();
}

function authorizedState(userId: string, login: string, accessToken = 'token-1'): AuthState {
	return {
		phase: 'authorized',
		device_code: '',
		verification_uri: '',
		token: {
			access_token: accessToken,
			client_id: 'client',
			login,
			user_id: userId,
			refresh_token: 'refresh',
			expires_in: 3600,
			profile_image_url: ''
		}
	};
}

const UNAUTHORIZED_STATE: AuthState = {
	phase: 'unauthorized',
	device_code: '',
	verification_uri: '',
	token: null
};

describe('sentMessageHistory auth lifecycle reset', () => {
	beforeEach(async () => {
		if (harness.mock) {
			const { closeAllSyncedStates } = await import('tauri-svelte-synced-store');
			await closeAllSyncedStates();
		}
		vi.resetModules();
		harness.mock = createSyncedStoreMock();
		harness.capturedErrors = [];
	});

	it('preserves history across same-user token refreshes and clears on logout or account switch', async () => {
		const { authState } = await import('#lib/stores/auth.svelte.ts');
		const { sentMessageHistory } = await import('#lib/stores/sent-history.svelte.ts');

		// Before authState is ready, recording is not prematurely cleared.
		sentMessageHistory.record('twitch:maya', 'before-ready');
		await flushEffects();
		expect(sentMessageHistory.entries('twitch:maya')).toEqual(['before-ready']);

		// Initial authorized snapshot keeps existing entries.
		harness.mock!.emitSnapshot('auth_state', authorizedState('42', 'jerod', 'token-1'));
		await authState.initialized;
		await flushEffects();
		sentMessageHistory.record('twitch:maya', 'hello');
		expect(sentMessageHistory.entries('twitch:maya')).toEqual(['before-ready', 'hello']);

		// Same-user token refresh preserves history.
		harness.mock!.emitSnapshot('auth_state', authorizedState('42', 'jerod', 'token-2'));
		await flushEffects();
		expect(sentMessageHistory.entries('twitch:maya')).toEqual(['before-ready', 'hello']);

		// Logout clears history across channels.
		sentMessageHistory.record('twitch:other', 'other-msg');
		harness.mock!.emitSnapshot('auth_state', UNAUTHORIZED_STATE);
		await flushEffects();
		expect(sentMessageHistory.entries('twitch:maya')).toEqual([]);
		expect(sentMessageHistory.entries('twitch:other')).toEqual([]);

		// Logging in as another account and then switching accounts clears history.
		harness.mock!.emitSnapshot('auth_state', authorizedState('42', 'jerod', 'token-3'));
		await flushEffects();
		sentMessageHistory.record('twitch:maya', 'from-jerod');
		expect(sentMessageHistory.entries('twitch:maya')).toEqual(['from-jerod']);

		harness.mock!.emitSnapshot('auth_state', authorizedState('99', 'alt_user', 'token-4'));
		await flushEffects();
		expect(sentMessageHistory.entries('twitch:maya')).toEqual([]);
	});
});
