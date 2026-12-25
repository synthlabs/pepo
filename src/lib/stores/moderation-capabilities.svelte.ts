import { acquireSyncedState } from 'tauri-svelte-synced-store';
import type {
	ChannelModerationCapabilities,
	ModerationCapabilitiesState,
	ModerationScopeGrants
} from '#lib/bindings.ts';
import { appErrors } from '#lib/errors/controller.ts';

export const DEFAULT_MODERATION_CAPABILITIES: ModerationCapabilitiesState = {
	providers: {}
};

export const DEFAULT_MODERATION_SCOPE_GRANTS: ModerationScopeGrants = {
	scopes_known: false,
	read_moderated_channels: false,
	manage_banned_users: false,
	manage_chat_messages: false,
	manage_chat_settings: false,
	detailed_moderation_events: false,
	missing_action_scopes: [],
	missing_chat_settings_scopes: [],
	missing_detailed_event_scopes: []
};

export const DEFAULT_CHANNEL_MODERATION_CAPABILITIES: ChannelModerationCapabilities = {
	role: 'unknown',
	role_source: 'unavailable',
	can_delete_messages: false,
	can_ban_and_timeout: false,
	can_manage_chat_settings: false,
	can_subscribe_detailed_moderation: false,
	detailed_ingestion: { kind: 'role_unknown' },
	missing_scopes: []
};

export function resolveChannelModerationCapabilities(
	state: ModerationCapabilitiesState,
	provider: string,
	broadcasterId: string
): ChannelModerationCapabilities {
	const providerState = state.providers?.[provider];
	if (!providerState) {
		return structuredClone(DEFAULT_CHANNEL_MODERATION_CAPABILITIES);
	}
	const existing = providerState.channels?.[broadcasterId];
	if (existing) {
		return existing;
	}
	if (providerState.moderated_channels_status === 'ready') {
		return {
			role: 'viewer',
			role_source: provider === 'twitch' ? 'moderated_channels_api' : 'provider_static',
			can_delete_messages: false,
			can_ban_and_timeout: false,
			can_manage_chat_settings: false,
			can_subscribe_detailed_moderation: false,
			detailed_ingestion: { kind: 'ineligible_role' },
			missing_scopes: []
		};
	}
	const missingDetailed = providerState.grants.missing_detailed_event_scopes ?? [];
	const combinedMissing = [
		...(providerState.grants.scopes_known && !providerState.grants.read_moderated_channels
			? ['user:read:moderated_channels']
			: []),
		...(providerState.grants.missing_action_scopes ?? []),
		...(providerState.grants.missing_chat_settings_scopes ?? []),
		...missingDetailed
	];
	const missingScopes = combinedMissing
		.filter((scope, index) => combinedMissing.indexOf(scope) === index)
		.sort();
	return {
		role: 'unknown',
		role_source: 'unavailable',
		can_delete_messages: false,
		can_ban_and_timeout: false,
		can_manage_chat_settings: false,
		can_subscribe_detailed_moderation: false,
		detailed_ingestion:
			providerState.grants.scopes_known && missingDetailed.length > 0
				? { kind: 'missing_scopes', missing: missingDetailed }
				: { kind: 'role_unknown' },
		missing_scopes: missingScopes
	};
}

export const moderationCapabilities = acquireSyncedState<ModerationCapabilitiesState>(
	'moderation_capabilities',
	structuredClone(DEFAULT_MODERATION_CAPABILITIES),
	{ mode: 'delta' }
);

void moderationCapabilities.initialized.catch((error) => {
	appErrors.capture(error, {
		source: 'synced-store.moderation_capabilities',
		title: 'Could not sync moderation capabilities'
	});
});
