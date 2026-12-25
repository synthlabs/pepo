import { flushSync, mount, tick, unmount } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AuthPermissionsState } from '#lib/bindings.ts';
import type { DeliveryMode } from 'tauri-svelte-synced-store';
import { createSyncedStoreMock, MockChannel } from '../../../support/unit/synced-store-mock';

const native = vi.hoisted(() => ({
	mock: null as ReturnType<typeof createSyncedStoreMock> | null,
	startTokenUpgrade: vi.fn<() => Promise<null>>(),
	cancelTokenUpgrade: vi.fn<() => Promise<null>>(),
	restartTokenUpgrade: vi.fn<() => Promise<null>>(),
	confirmAccountSwitch: vi.fn<(attemptId: number) => Promise<null>>(),
	dismissTokenUpgrade: vi.fn<() => Promise<null>>(),
	openUrl: vi.fn<(url: string) => Promise<void>>(),
	emitPermissions(value: AuthPermissionsState) {
		this.mock!.emitSnapshot('auth_permissions', value);
	}
}));

vi.mock('@tauri-apps/api/core', () => ({
	Channel: MockChannel,
	invoke: async (
		command: string,
		args: {
			name?: string;
			subscriberId?: string;
			mode?: DeliveryMode;
			channel?: MockChannel;
			attemptId?: number;
		}
	) => {
		if (!native.mock) {
			native.mock = createSyncedStoreMock();
		}
		if (command === 'start_token_upgrade') return native.startTokenUpgrade();
		if (command === 'cancel_token_upgrade') return native.cancelTokenUpgrade();
		if (command === 'restart_token_upgrade') return native.restartTokenUpgrade();
		if (command === 'confirm_token_upgrade_account_switch') {
			return native.confirmAccountSwitch(args.attemptId ?? 0);
		}
		if (command === 'dismiss_token_upgrade') return native.dismissTokenUpgrade();
		const result = await native.mock.invoke(command, args);
		if (result === undefined) throw new Error(`Unexpected command ${command}`);
		return result;
	}
}));

vi.mock('@tauri-apps/plugin-opener', () => ({
	openUrl: (url: string) => native.openUrl(url)
}));

import AccountPermissionsSetting from '#lib/components/settings/account-permissions-setting.svelte';

let component: ReturnType<typeof mount> | undefined;

async function flushUi() {
	for (let pass = 0; pass < 3; pass++) {
		flushSync();
		await tick();
	}
}

function basePermissions(overrides: Partial<AuthPermissionsState> = {}): AuthPermissionsState {
	return {
		account_user_id: '100',
		account_login: 'alice',
		scope_status: 'up_to_date',
		desired_scopes: ['user:read:chat', 'moderator:manage:banned_users'],
		granted_scopes: ['user:read:chat', 'moderator:manage:banned_users'],
		missing_scopes: [],
		extra_scopes: [],
		upgrade: { kind: 'idle' },
		...overrides
	};
}

beforeEach(async () => {
	native.startTokenUpgrade.mockReset().mockResolvedValue(null);
	native.cancelTokenUpgrade.mockReset().mockResolvedValue(null);
	native.restartTokenUpgrade.mockReset().mockResolvedValue(null);
	native.confirmAccountSwitch.mockReset().mockResolvedValue(null);
	native.dismissTokenUpgrade.mockReset().mockResolvedValue(null);
	native.openUrl.mockReset().mockResolvedValue(undefined);
	document.body.innerHTML = '';
	const target = document.createElement('div');
	document.body.append(target);
	component = mount(AccountPermissionsSetting, { target });
	await flushUi();
});

afterEach(() => {
	if (component) {
		unmount(component);
		component = undefined;
	}
	document.body.innerHTML = '';
});

describe('AccountPermissionsSetting', () => {
	it('renders scope update status, expandable scope details, and starts upgrade flow', async () => {
		native.emitPermissions(
			basePermissions({
				scope_status: 'update_available',
				granted_scopes: ['user:read:chat'],
				missing_scopes: ['moderator:manage:banned_users', 'user:read:moderated_channels']
			})
		);
		await flushUi();

		expect(
			document.querySelector('[data-permissions-status="update_available"]')?.textContent?.trim()
		).toBe('Update available');

		const toggle = document.querySelector<HTMLButtonElement>('[data-permissions-details-toggle]');
		expect(toggle).not.toBeNull();
		toggle!.click();
		await flushUi();

		const detailsText = document.querySelector('[data-permissions-details]')?.textContent ?? '';
		expect(detailsText).toContain('moderator:manage:banned_users');
		expect(detailsText).toContain('user:read:moderated_channels');

		const updateBtn = document.querySelector<HTMLButtonElement>('[data-update-permissions-button]');
		expect(updateBtn?.textContent?.trim()).toBe('Update permissions');
		updateBtn!.click();
		await flushUi();

		expect(native.startTokenUpgrade).toHaveBeenCalledTimes(1);
	});

	it('displays device code modal, opens browser, and cancels cleanly', async () => {
		native.emitPermissions(
			basePermissions({
				upgrade: {
					kind: 'waiting_for_auth',
					attempt_id: 4,
					device_code: 'WXYZ9876',
					verification_uri: 'https://www.twitch.tv/activate?device-code=WXYZ9876'
				}
			})
		);
		await flushUi();

		expect(document.querySelector('[data-upgrade-device-code]')?.textContent?.trim()).toBe(
			'WXYZ9876'
		);

		document.querySelector<HTMLButtonElement>('[data-upgrade-open-browser]')!.click();
		await flushUi();
		expect(native.openUrl).toHaveBeenCalledWith(
			'https://www.twitch.tv/activate?device-code=WXYZ9876'
		);

		document.querySelector<HTMLButtonElement>('[data-upgrade-cancel]')!.click();
		await flushUi();
		expect(native.cancelTokenUpgrade).toHaveBeenCalledTimes(1);
	});

	it('prompts on account mismatch with Continue, Restart, and Cancel actions', async () => {
		native.emitPermissions(
			basePermissions({
				upgrade: {
					kind: 'account_mismatch',
					attempt_id: 7,
					expected_user_id: '100',
					expected_login: 'alice',
					received_user_id: '200',
					received_login: 'bob'
				}
			})
		);
		await flushUi();

		const message =
			document
				.querySelector('[data-upgrade-mismatch-message]')
				?.textContent?.replace(/\s+/g, ' ') ?? '';
		expect(message).toContain(
			'You were updating your login for alice, but it looks like you are now attempting to log in with bob.'
		);

		document.querySelector<HTMLButtonElement>('[data-upgrade-mismatch-restart]')!.click();
		await flushUi();
		expect(native.restartTokenUpgrade).toHaveBeenCalledTimes(1);

		document.querySelector<HTMLButtonElement>('[data-upgrade-mismatch-continue]')!.click();
		await flushUi();
		expect(native.confirmAccountSwitch).toHaveBeenCalledWith(7);

		document.querySelector<HTMLButtonElement>('[data-upgrade-cancel]')!.click();
		await flushUi();
		expect(native.cancelTokenUpgrade).toHaveBeenCalledTimes(1);
	});

	it('renders completion and failure states with dismiss and retry controls', async () => {
		native.emitPermissions(
			basePermissions({
				upgrade: {
					kind: 'completed',
					attempt_id: 8,
					login: 'alice',
					switched_account: false
				}
			})
		);
		await flushUi();

		expect(document.querySelector('[data-upgrade-completed-message]')?.textContent).toContain(
			'Updated Twitch permissions for'
		);
		document.querySelector<HTMLButtonElement>('[data-upgrade-done]')!.click();
		await flushUi();
		expect(native.dismissTokenUpgrade).toHaveBeenCalledTimes(1);

		native.emitPermissions(
			basePermissions({
				upgrade: {
					kind: 'failed',
					attempt_id: 9,
					error: 'Could not contact Twitch to start sign-in. Try again.'
				}
			})
		);
		await flushUi();

		expect(document.querySelector('[data-upgrade-error]')?.textContent?.trim()).toBe(
			'Could not contact Twitch to start sign-in. Try again.'
		);
		document.querySelector<HTMLButtonElement>('[data-upgrade-retry]')!.click();
		await flushUi();
		expect(native.startTokenUpgrade).toHaveBeenCalledTimes(1);
	});
});
