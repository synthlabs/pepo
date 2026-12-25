import { describe, expect, it, vi } from 'vitest';
import { createSyncedStoreMock, MockChannel } from '../../support/unit/synced-store-mock';

const state = vi.hoisted(() => ({
	mock: null as ReturnType<typeof createSyncedStoreMock> | null
}));
vi.mock('@tauri-apps/api/core', () => ({
	Channel: MockChannel,
	invoke: (command: string, args: Record<string, unknown>) => {
		state.mock ??= createSyncedStoreMock();
		return state.mock.invoke(command, args);
	}
}));

import {
	DEFAULT_AUTH_PERMISSIONS,
	describeScope,
	getUpgradeActivationUrl,
	hasScopeUpdateAvailable,
	isUpgradeInProgress,
	isUpgradeModalOpen
} from '#lib/stores/auth-permissions.svelte.ts';

describe('auth-permissions store helpers', () => {
	it('describes known moderation and viewer scopes and falls back for unknown scopes', () => {
		expect(describeScope('moderator:manage:banned_users')).toEqual({
			raw: 'moderator:manage:banned_users',
			label: 'Ban, timeout, and unban users',
			group: 'Moderation'
		});
		expect(describeScope('USER:READ:MODERATED_CHANNELS')).toEqual({
			raw: 'user:read:moderated_channels',
			label: 'Detect channels you moderate',
			group: 'Moderation'
		});
		expect(describeScope('future:custom:scope')).toEqual({
			raw: 'future:custom:scope',
			label: 'future:custom:scope',
			group: 'Other'
		});
	});

	it('detects scope updates and modal/progress states', () => {
		expect(hasScopeUpdateAvailable(DEFAULT_AUTH_PERMISSIONS)).toBe(false);
		expect(
			hasScopeUpdateAvailable({
				...DEFAULT_AUTH_PERMISSIONS,
				scope_status: 'update_available',
				missing_scopes: ['moderator:manage:banned_users']
			})
		).toBe(true);

		expect(isUpgradeModalOpen({ kind: 'idle' })).toBe(false);
		expect(isUpgradeModalOpen({ kind: 'starting', attempt_id: 1 })).toBe(true);
		expect(
			isUpgradeInProgress({
				kind: 'account_mismatch',
				attempt_id: 2,
				expected_user_id: '1',
				expected_login: 'alice',
				received_user_id: '2',
				received_login: 'bob'
			})
		).toBe(true);
		expect(
			isUpgradeInProgress({
				kind: 'completed',
				attempt_id: 2,
				login: 'alice',
				switched_account: false
			})
		).toBe(false);
		expect(
			isUpgradeInProgress({
				kind: 'failed',
				attempt_id: 2,
				error: 'timeout'
			})
		).toBe(false);
	});

	it('derives activation URLs from device-code upgrade phases', () => {
		expect(getUpgradeActivationUrl({ kind: 'idle' })).toBe('');
		expect(
			getUpgradeActivationUrl({
				kind: 'waiting_for_auth',
				attempt_id: 1,
				device_code: 'ABCD1234',
				verification_uri: 'https://www.twitch.tv/activate?device-code=ABCD1234'
			})
		).toBe('https://www.twitch.tv/activate?device-code=ABCD1234');
		expect(
			getUpgradeActivationUrl({
				kind: 'showing_device_code',
				attempt_id: 1,
				device_code: 'ABCD1234',
				verification_uri: ''
			})
		).toBe('https://www.twitch.tv/activate?device-code=ABCD1234');
	});
});
