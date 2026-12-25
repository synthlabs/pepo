import type { AuthPermissionsState } from '#lib/bindings.ts';

export const DEFAULT_MOCK_AUTH_PERMISSIONS: AuthPermissionsState = {
	account_user_id: '2',
	account_login: 'jerod',
	scope_status: 'up_to_date',
	desired_scopes: ['user:read:chat'],
	granted_scopes: ['user:read:chat'],
	missing_scopes: [],
	extra_scopes: [],
	upgrade: { kind: 'idle' }
};

export function createAuthPermissionsMock(initial?: Partial<AuthPermissionsState>) {
	let ready = $state(true);
	let obj = $state<AuthPermissionsState>({
		...structuredClone(DEFAULT_MOCK_AUTH_PERMISSIONS),
		...initial
	});

	return {
		get ready() {
			return ready;
		},
		set ready(value: boolean) {
			ready = value;
		},
		get obj() {
			return obj;
		},
		set obj(value: AuthPermissionsState) {
			obj = value;
		},
		initialized: Promise.resolve(),
		close: () => Promise.resolve()
	};
}
