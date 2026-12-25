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

import type { ModerationCapabilitiesState } from '#lib/bindings.ts';
import {
	DEFAULT_MODERATION_CAPABILITIES,
	resolveChannelModerationCapabilities
} from '#lib/stores/moderation-capabilities.svelte.ts';

describe('moderation-capabilities store helpers', () => {
	it('returns unknown fallback when provider has not synced yet', () => {
		const caps = resolveChannelModerationCapabilities(
			DEFAULT_MODERATION_CAPABILITIES,
			'twitch',
			'123'
		);
		expect(caps.role).toBe('unknown');
		expect(caps.can_delete_messages).toBe(false);
		expect(caps.detailed_ingestion).toEqual({ kind: 'role_unknown' });
	});

	it('returns explicit channel capabilities for moderator, broadcaster, and revoked channels', () => {
		const state: ModerationCapabilitiesState = {
			providers: {
				twitch: {
					account_user_id: '100',
					grants: {
						scopes_known: true,
						read_moderated_channels: true,
						manage_banned_users: true,
						manage_chat_messages: true,
						manage_chat_settings: true,
						detailed_moderation_events: true,
						missing_action_scopes: [],
						missing_chat_settings_scopes: [],
						missing_detailed_event_scopes: []
					},
					moderated_channels_status: 'ready',
					channels: {
						'200': {
							role: 'moderator',
							role_source: 'moderated_channels_api',
							can_delete_messages: true,
							can_ban_and_timeout: true,
							can_manage_chat_settings: true,
							can_subscribe_detailed_moderation: true,
							detailed_ingestion: { kind: 'eligible' },
							missing_scopes: []
						},
						'300': {
							role: 'viewer',
							role_source: 'revoked',
							can_delete_messages: false,
							can_ban_and_timeout: false,
							can_manage_chat_settings: false,
							can_subscribe_detailed_moderation: false,
							detailed_ingestion: {
								kind: 'permission_revoked',
								reason: 'authorization_revoked'
							},
							missing_scopes: []
						}
					}
				}
			}
		};

		expect(resolveChannelModerationCapabilities(state, 'twitch', '200').role).toBe('moderator');
		expect(resolveChannelModerationCapabilities(state, 'twitch', '200').can_ban_and_timeout).toBe(
			true
		);
		expect(resolveChannelModerationCapabilities(state, 'twitch', '300').detailed_ingestion).toEqual(
			{
				kind: 'permission_revoked',
				reason: 'authorization_revoked'
			}
		);
		// Unlisted channel when moderated_channels_status === 'ready' resolves cleanly to viewer.
		const viewer = resolveChannelModerationCapabilities(state, 'twitch', '999');
		expect(viewer.role).toBe('viewer');
		expect(viewer.detailed_ingestion).toEqual({ kind: 'ineligible_role' });
	});

	it('surfaces missing scopes when moderated channels lookup lacks scope', () => {
		const state: ModerationCapabilitiesState = {
			providers: {
				twitch: {
					account_user_id: '100',
					grants: {
						scopes_known: true,
						read_moderated_channels: false,
						manage_banned_users: false,
						manage_chat_messages: false,
						manage_chat_settings: false,
						detailed_moderation_events: false,
						missing_action_scopes: [
							'moderator:manage:banned_users',
							'moderator:manage:chat_messages'
						],
						missing_chat_settings_scopes: ['moderator:manage:chat_settings'],
						missing_detailed_event_scopes: ['moderator:read:warnings']
					},
					moderated_channels_status: 'missing_scope',
					channels: {}
				}
			}
		};

		const unknownRoom = resolveChannelModerationCapabilities(state, 'twitch', '200');
		expect(unknownRoom.role).toBe('unknown');
		expect(unknownRoom.detailed_ingestion).toEqual({
			kind: 'missing_scopes',
			missing: ['moderator:read:warnings']
		});
		expect(unknownRoom.missing_scopes).toContain('user:read:moderated_channels');
		expect(unknownRoom.missing_scopes).toContain('moderator:manage:banned_users');
	});
});
