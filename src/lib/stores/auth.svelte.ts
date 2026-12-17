import { acquireSyncedState } from 'tauri-svelte-synced-store';
import type { AuthState } from '#lib/bindings.ts';
import { appErrors } from '#lib/errors/controller.ts';

export const DEFAULT_AUTH_STATE: AuthState = {
	phase: 'unauthorized',
	device_code: '',
	verification_uri: '',
	token: null
};

export const authState = acquireSyncedState<AuthState>(
	'auth_state',
	structuredClone(DEFAULT_AUTH_STATE),
	{ mode: 'delta' }
);

void authState.initialized.catch((error) => {
	appErrors.capture(error, {
		source: 'synced-store.auth_state',
		title: 'Could not sync authentication state'
	});
});
