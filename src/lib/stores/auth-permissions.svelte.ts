import { acquireSyncedState } from 'tauri-svelte-synced-store';
import type { AuthPermissionsState, TokenUpgradeState } from '#lib/bindings.ts';
import { getActivationUrl } from '#lib/auth.ts';
import { appErrors } from '#lib/errors/controller.ts';

export const DEFAULT_AUTH_PERMISSIONS: AuthPermissionsState = {
	account_user_id: null,
	account_login: null,
	scope_status: 'unknown',
	desired_scopes: [],
	granted_scopes: null,
	missing_scopes: [],
	extra_scopes: [],
	upgrade: { kind: 'idle' }
};

export interface ScopeDescription {
	raw: string;
	label: string;
	group: string;
}

const SCOPE_LABELS: Record<string, { label: string; group: string }> = {
	'user:read:chat': { label: 'Read chat messages', group: 'Chat' },
	'user:write:chat': { label: 'Send chat messages', group: 'Chat' },
	'user:read:follows': { label: 'Read followed channels', group: 'Account' },
	'user:read:emotes': { label: 'Read available emotes', group: 'Chat' },
	'user:read:blocked_users': { label: 'Read blocked users', group: 'Account' },
	'user:read:subscriptions': { label: 'Read channel subscriptions', group: 'Account' },
	'user:read:moderated_channels': { label: 'Detect channels you moderate', group: 'Moderation' },
	'moderator:manage:banned_users': {
		label: 'Ban, timeout, and unban users',
		group: 'Moderation'
	},
	'moderator:manage:chat_messages': { label: 'Delete chat messages', group: 'Moderation' },
	'moderator:manage:chat_settings': {
		label: 'Manage channel chat modes and settings',
		group: 'Moderation'
	},
	'moderator:read:blocked_terms': { label: 'View blocked-term events', group: 'Moderation' },
	'moderator:read:unban_requests': { label: 'View unban request events', group: 'Moderation' },
	'moderator:read:warnings': { label: 'View moderation warning events', group: 'Moderation' },
	'moderator:read:moderators': { label: 'View channel moderator changes', group: 'Moderation' },
	'moderator:read:vips': { label: 'View channel VIP changes', group: 'Moderation' }
};

export function describeScope(scope: string): ScopeDescription {
	const normalized = scope.trim().toLowerCase();
	const entry = SCOPE_LABELS[normalized];
	if (entry) {
		return { raw: normalized, label: entry.label, group: entry.group };
	}
	return { raw: normalized, label: normalized, group: 'Other' };
}

export function hasScopeUpdateAvailable(state: AuthPermissionsState): boolean {
	return state.scope_status === 'update_available';
}

export function isUpgradeModalOpen(upgrade: TokenUpgradeState): boolean {
	return upgrade.kind !== 'idle';
}

export function isUpgradeInProgress(upgrade: TokenUpgradeState): boolean {
	return (
		upgrade.kind === 'starting' ||
		upgrade.kind === 'showing_device_code' ||
		upgrade.kind === 'waiting_for_auth' ||
		upgrade.kind === 'account_mismatch'
	);
}

export function getUpgradeActivationUrl(upgrade: TokenUpgradeState): string {
	if (upgrade.kind !== 'showing_device_code' && upgrade.kind !== 'waiting_for_auth') {
		return '';
	}
	return getActivationUrl({
		device_code: upgrade.device_code,
		verification_uri: upgrade.verification_uri
	});
}

export const authPermissions = acquireSyncedState<AuthPermissionsState>(
	'auth_permissions',
	structuredClone(DEFAULT_AUTH_PERMISSIONS),
	{ mode: 'delta' }
);

void authPermissions.initialized.catch((error) => {
	appErrors.capture(error, {
		source: 'synced-store.auth_permissions',
		title: 'Could not sync account permissions'
	});
});
