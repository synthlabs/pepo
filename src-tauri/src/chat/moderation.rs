use super::ProviderId;
use crate::types::normalize_scope_strings;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet};

pub const MODERATION_CAPABILITIES_KEY: &str = "moderation_capabilities";

const SCOPE_READ_MODERATED_CHANNELS: &str = "user:read:moderated_channels";
const SCOPE_MANAGE_BANNED_USERS: &str = "moderator:manage:banned_users";
const SCOPE_READ_BANNED_USERS: &str = "moderator:read:banned_users";
const SCOPE_MANAGE_CHAT_MESSAGES: &str = "moderator:manage:chat_messages";
const SCOPE_READ_CHAT_MESSAGES: &str = "moderator:read:chat_messages";
const SCOPE_MANAGE_CHAT_SETTINGS: &str = "moderator:manage:chat_settings";
const SCOPE_READ_CHAT_SETTINGS: &str = "moderator:read:chat_settings";
const SCOPE_READ_BLOCKED_TERMS: &str = "moderator:read:blocked_terms";
const SCOPE_MANAGE_BLOCKED_TERMS: &str = "moderator:manage:blocked_terms";
const SCOPE_READ_UNBAN_REQUESTS: &str = "moderator:read:unban_requests";
const SCOPE_MANAGE_UNBAN_REQUESTS: &str = "moderator:manage:unban_requests";
const SCOPE_READ_WARNINGS: &str = "moderator:read:warnings";
const SCOPE_MANAGE_WARNINGS: &str = "moderator:manage:warnings";
const SCOPE_READ_MODERATORS: &str = "moderator:read:moderators";
const SCOPE_READ_VIPS: &str = "moderator:read:vips";

#[derive(Clone, Debug, Deserialize, Serialize, specta::Type)]
pub struct ModerationUser {
    pub user_id: String,
    pub login: String,
    pub display_name: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, specta::Type)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ModerationAction {
    MessageDeleted {
        target: ModerationUser,
        message_id: String,
    },
    // The reader stream does not identify whether this was a ban or a timeout.
    UserMessagesCleared {
        target: ModerationUser,
    },
    ChatCleared,
}

#[derive(Clone, Debug, Deserialize, Serialize, specta::Type)]
pub struct ModerationEvent {
    pub notification_id: String,
    pub ts: String,
    pub broadcaster_user_id: String,
    pub broadcaster_user_login: String,
    pub broadcaster_user_name: String,
    pub action: ModerationAction,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ChannelModerationRole {
    #[default]
    Unknown,
    Viewer,
    Moderator,
    Broadcaster,
}

impl ChannelModerationRole {
    pub fn is_privileged(self) -> bool {
        matches!(self, Self::Moderator | Self::Broadcaster)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ModerationRoleSource {
    #[default]
    Unavailable,
    BroadcasterMatch,
    ModeratedChannelsApi,
    ProviderStatic,
    Revoked,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ModeratedChannelsSyncStatus {
    #[default]
    Idle,
    Loading,
    Ready,
    MissingScope,
    Error,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(default)]
pub struct ModerationScopeGrants {
    pub scopes_known: bool,
    pub read_moderated_channels: bool,
    pub manage_banned_users: bool,
    pub manage_chat_messages: bool,
    pub manage_chat_settings: bool,
    pub detailed_moderation_events: bool,
    pub missing_action_scopes: Vec<String>,
    pub missing_chat_settings_scopes: Vec<String>,
    pub missing_detailed_event_scopes: Vec<String>,
}

impl ModerationScopeGrants {
    pub fn all_granted() -> Self {
        Self {
            scopes_known: true,
            read_moderated_channels: true,
            manage_banned_users: true,
            manage_chat_messages: true,
            manage_chat_settings: true,
            detailed_moderation_events: true,
            missing_action_scopes: Vec::new(),
            missing_chat_settings_scopes: Vec::new(),
            missing_detailed_event_scopes: Vec::new(),
        }
    }

    pub fn from_scopes(scopes: Option<&[String]>) -> Self {
        let Some(scopes) = scopes else {
            return Self::default();
        };
        let granted: HashSet<String> = normalize_scope_strings(scopes).into_iter().collect();
        let has = |scope: &str| granted.contains(scope);
        let has_any = |a: &str, b: &str| has(a) || has(b);

        let read_moderated_channels = has(SCOPE_READ_MODERATED_CHANNELS);
        let manage_banned_users = has(SCOPE_MANAGE_BANNED_USERS);
        let manage_chat_messages = has(SCOPE_MANAGE_CHAT_MESSAGES);
        let manage_chat_settings = has(SCOPE_MANAGE_CHAT_SETTINGS);

        let mut missing_action_scopes = Vec::new();
        if !manage_banned_users {
            missing_action_scopes.push(SCOPE_MANAGE_BANNED_USERS.to_owned());
        }
        if !manage_chat_messages {
            missing_action_scopes.push(SCOPE_MANAGE_CHAT_MESSAGES.to_owned());
        }

        let mut missing_chat_settings_scopes = Vec::new();
        if !manage_chat_settings {
            missing_chat_settings_scopes.push(SCOPE_MANAGE_CHAT_SETTINGS.to_owned());
        }

        // Twitch channel.moderate v2 requires all 8 scope categories.
        let mut missing_detailed_event_scopes = Vec::new();
        if !has_any(SCOPE_READ_BLOCKED_TERMS, SCOPE_MANAGE_BLOCKED_TERMS) {
            missing_detailed_event_scopes.push(SCOPE_READ_BLOCKED_TERMS.to_owned());
        }
        if !has_any(SCOPE_READ_CHAT_SETTINGS, SCOPE_MANAGE_CHAT_SETTINGS) {
            missing_detailed_event_scopes.push(SCOPE_MANAGE_CHAT_SETTINGS.to_owned());
        }
        if !has_any(SCOPE_READ_UNBAN_REQUESTS, SCOPE_MANAGE_UNBAN_REQUESTS) {
            missing_detailed_event_scopes.push(SCOPE_READ_UNBAN_REQUESTS.to_owned());
        }
        if !has_any(SCOPE_READ_BANNED_USERS, SCOPE_MANAGE_BANNED_USERS) {
            missing_detailed_event_scopes.push(SCOPE_MANAGE_BANNED_USERS.to_owned());
        }
        if !has_any(SCOPE_READ_CHAT_MESSAGES, SCOPE_MANAGE_CHAT_MESSAGES) {
            missing_detailed_event_scopes.push(SCOPE_MANAGE_CHAT_MESSAGES.to_owned());
        }
        if !has_any(SCOPE_READ_WARNINGS, SCOPE_MANAGE_WARNINGS) {
            missing_detailed_event_scopes.push(SCOPE_READ_WARNINGS.to_owned());
        }
        if !has(SCOPE_READ_MODERATORS) {
            missing_detailed_event_scopes.push(SCOPE_READ_MODERATORS.to_owned());
        }
        if !has(SCOPE_READ_VIPS) {
            missing_detailed_event_scopes.push(SCOPE_READ_VIPS.to_owned());
        }

        missing_action_scopes.sort();
        missing_chat_settings_scopes.sort();
        missing_detailed_event_scopes.sort();

        Self {
            scopes_known: true,
            read_moderated_channels,
            manage_banned_users,
            manage_chat_messages,
            manage_chat_settings,
            detailed_moderation_events: missing_detailed_event_scopes.is_empty(),
            missing_action_scopes,
            missing_chat_settings_scopes,
            missing_detailed_event_scopes,
        }
    }

    pub fn all_missing_scopes(&self) -> Vec<String> {
        if !self.scopes_known {
            return Vec::new();
        }
        let mut set = BTreeSet::new();
        if !self.read_moderated_channels {
            set.insert(SCOPE_READ_MODERATED_CHANNELS.to_owned());
        }
        for scope in &self.missing_action_scopes {
            set.insert(scope.clone());
        }
        for scope in &self.missing_chat_settings_scopes {
            set.insert(scope.clone());
        }
        for scope in &self.missing_detailed_event_scopes {
            set.insert(scope.clone());
        }
        set.into_iter().collect()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DetailedModerationAuthState {
    Eligible,
    IneligibleRole,
    #[default]
    RoleUnknown,
    MissingScopes {
        missing: Vec<String>,
    },
    PermissionRevoked {
        reason: String,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(default)]
pub struct ChannelModerationCapabilities {
    pub role: ChannelModerationRole,
    pub role_source: ModerationRoleSource,
    pub can_delete_messages: bool,
    pub can_ban_and_timeout: bool,
    pub can_manage_chat_settings: bool,
    pub can_subscribe_detailed_moderation: bool,
    pub detailed_ingestion: DetailedModerationAuthState,
    pub missing_scopes: Vec<String>,
}

impl ChannelModerationCapabilities {
    pub fn viewer(source: ModerationRoleSource) -> Self {
        Self {
            role: ChannelModerationRole::Viewer,
            role_source: source,
            can_delete_messages: false,
            can_ban_and_timeout: false,
            can_manage_chat_settings: false,
            can_subscribe_detailed_moderation: false,
            detailed_ingestion: DetailedModerationAuthState::IneligibleRole,
            missing_scopes: Vec::new(),
        }
    }

    pub fn static_privileged(role: ChannelModerationRole, can_moderate: bool) -> Self {
        if !can_moderate || !role.is_privileged() {
            return Self::viewer(ModerationRoleSource::ProviderStatic);
        }
        Self {
            role,
            role_source: ModerationRoleSource::ProviderStatic,
            can_delete_messages: true,
            can_ban_and_timeout: true,
            can_manage_chat_settings: true,
            can_subscribe_detailed_moderation: true,
            detailed_ingestion: DetailedModerationAuthState::Eligible,
            missing_scopes: Vec::new(),
        }
    }

    pub fn derive(
        role: ChannelModerationRole,
        role_source: ModerationRoleSource,
        grants: &ModerationScopeGrants,
        revoked_reason: Option<&str>,
    ) -> Self {
        if let Some(reason) = revoked_reason {
            return Self {
                role: if role == ChannelModerationRole::Broadcaster {
                    ChannelModerationRole::Broadcaster
                } else {
                    ChannelModerationRole::Viewer
                },
                role_source: if role == ChannelModerationRole::Broadcaster {
                    role_source
                } else {
                    ModerationRoleSource::Revoked
                },
                can_delete_messages: false,
                can_ban_and_timeout: false,
                can_manage_chat_settings: false,
                can_subscribe_detailed_moderation: false,
                detailed_ingestion: DetailedModerationAuthState::PermissionRevoked {
                    reason: reason.to_owned(),
                },
                missing_scopes: if grants.scopes_known {
                    grants.all_missing_scopes()
                } else {
                    Vec::new()
                },
            };
        }

        match role {
            ChannelModerationRole::Viewer => Self::viewer(role_source),
            ChannelModerationRole::Unknown => {
                let detailed_ingestion =
                    if grants.scopes_known && !grants.missing_detailed_event_scopes.is_empty() {
                        DetailedModerationAuthState::MissingScopes {
                            missing: grants.missing_detailed_event_scopes.clone(),
                        }
                    } else {
                        DetailedModerationAuthState::RoleUnknown
                    };
                Self {
                    role,
                    role_source,
                    can_delete_messages: false,
                    can_ban_and_timeout: false,
                    can_manage_chat_settings: false,
                    can_subscribe_detailed_moderation: false,
                    detailed_ingestion,
                    missing_scopes: grants.all_missing_scopes(),
                }
            }
            ChannelModerationRole::Moderator | ChannelModerationRole::Broadcaster => {
                let can_delete_messages = grants.scopes_known && grants.manage_chat_messages;
                let can_ban_and_timeout = grants.scopes_known && grants.manage_banned_users;
                let can_manage_chat_settings = grants.scopes_known && grants.manage_chat_settings;
                let can_subscribe_detailed_moderation =
                    grants.scopes_known && grants.detailed_moderation_events;

                let detailed_ingestion = if !grants.scopes_known {
                    DetailedModerationAuthState::RoleUnknown
                } else if grants.detailed_moderation_events {
                    DetailedModerationAuthState::Eligible
                } else {
                    DetailedModerationAuthState::MissingScopes {
                        missing: grants.missing_detailed_event_scopes.clone(),
                    }
                };

                let mut missing = BTreeSet::new();
                if grants.scopes_known {
                    for scope in &grants.missing_action_scopes {
                        missing.insert(scope.clone());
                    }
                    for scope in &grants.missing_chat_settings_scopes {
                        missing.insert(scope.clone());
                    }
                    for scope in &grants.missing_detailed_event_scopes {
                        missing.insert(scope.clone());
                    }
                }

                Self {
                    role,
                    role_source,
                    can_delete_messages,
                    can_ban_and_timeout,
                    can_manage_chat_settings,
                    can_subscribe_detailed_moderation,
                    detailed_ingestion,
                    missing_scopes: missing.into_iter().collect(),
                }
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(default)]
pub struct ProviderModerationState {
    pub account_user_id: Option<String>,
    pub grants: ModerationScopeGrants,
    pub moderated_channels_status: ModeratedChannelsSyncStatus,
    pub channels: HashMap<String, ChannelModerationCapabilities>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(default)]
pub struct ModerationCapabilitiesState {
    pub providers: HashMap<String, ProviderModerationState>,
}

#[derive(Clone, Debug)]
enum ProviderCapabilityBackend {
    Dynamic(DynamicProviderCapabilities),
    Static {
        account_user_id: Option<String>,
        channels: HashMap<String, ChannelModerationCapabilities>,
    },
}

#[derive(Clone, Debug, Default)]
struct DynamicProviderCapabilities {
    account_user_id: Option<String>,
    grants: ModerationScopeGrants,
    moderated_channels_status: ModeratedChannelsSyncStatus,
    moderated_channels: HashSet<String>,
    revoked_channels: HashMap<String, String>,
}

impl DynamicProviderCapabilities {
    fn capabilities_for(&self, broadcaster_id: &str) -> ChannelModerationCapabilities {
        let is_broadcaster = self
            .account_user_id
            .as_deref()
            .is_some_and(|id| !id.is_empty() && id == broadcaster_id);
        let revoked_reason = self
            .revoked_channels
            .get(broadcaster_id)
            .map(String::as_str);

        if is_broadcaster {
            return ChannelModerationCapabilities::derive(
                ChannelModerationRole::Broadcaster,
                ModerationRoleSource::BroadcasterMatch,
                &self.grants,
                revoked_reason,
            );
        }

        if revoked_reason.is_some() {
            return ChannelModerationCapabilities::derive(
                ChannelModerationRole::Viewer,
                ModerationRoleSource::Revoked,
                &self.grants,
                revoked_reason,
            );
        }

        if self.moderated_channels.contains(broadcaster_id) {
            return ChannelModerationCapabilities::derive(
                ChannelModerationRole::Moderator,
                ModerationRoleSource::ModeratedChannelsApi,
                &self.grants,
                None,
            );
        }

        match self.moderated_channels_status {
            ModeratedChannelsSyncStatus::Ready => {
                ChannelModerationCapabilities::viewer(ModerationRoleSource::ModeratedChannelsApi)
            }
            ModeratedChannelsSyncStatus::Idle
            | ModeratedChannelsSyncStatus::Loading
            | ModeratedChannelsSyncStatus::MissingScope
            | ModeratedChannelsSyncStatus::Error => ChannelModerationCapabilities::derive(
                ChannelModerationRole::Unknown,
                ModerationRoleSource::Unavailable,
                &self.grants,
                None,
            ),
        }
    }

    fn snapshot(&self) -> ProviderModerationState {
        let mut channels = HashMap::new();
        if let Some(account_id) = self.account_user_id.as_deref().filter(|id| !id.is_empty()) {
            channels.insert(account_id.to_owned(), self.capabilities_for(account_id));
        }
        for broadcaster_id in &self.moderated_channels {
            channels.insert(
                broadcaster_id.clone(),
                self.capabilities_for(broadcaster_id),
            );
        }
        for broadcaster_id in self.revoked_channels.keys() {
            channels.insert(
                broadcaster_id.clone(),
                self.capabilities_for(broadcaster_id),
            );
        }
        ProviderModerationState {
            account_user_id: self.account_user_id.clone(),
            grants: self.grants.clone(),
            moderated_channels_status: self.moderated_channels_status,
            channels,
        }
    }
}

#[derive(Default)]
pub(crate) struct ModerationCapabilityStore {
    providers: HashMap<ProviderId, ProviderCapabilityBackend>,
}

impl ModerationCapabilityStore {
    fn dynamic_mut(&mut self, provider: ProviderId) -> &mut DynamicProviderCapabilities {
        let entry = self.providers.entry(provider).or_insert_with(|| {
            ProviderCapabilityBackend::Dynamic(DynamicProviderCapabilities::default())
        });
        if !matches!(entry, ProviderCapabilityBackend::Dynamic(_)) {
            *entry = ProviderCapabilityBackend::Dynamic(DynamicProviderCapabilities::default());
        }
        match entry {
            ProviderCapabilityBackend::Dynamic(dynamic) => dynamic,
            ProviderCapabilityBackend::Static { .. } => unreachable!(),
        }
    }

    pub fn configure_dynamic_provider(
        &mut self,
        provider: ProviderId,
        account_user_id: String,
        grants: ModerationScopeGrants,
    ) -> bool {
        let before = self.snapshot();
        let dynamic = self.dynamic_mut(provider);
        let account_changed = dynamic.account_user_id.as_deref() != Some(account_user_id.as_str());
        if account_changed {
            dynamic.moderated_channels.clear();
            dynamic.revoked_channels.clear();
            dynamic.moderated_channels_status = ModeratedChannelsSyncStatus::Idle;
        }
        let scopes_upgraded =
            grants.detailed_moderation_events && !dynamic.grants.detailed_moderation_events;
        if scopes_upgraded {
            dynamic.revoked_channels.clear();
        }
        dynamic.account_user_id = Some(account_user_id);
        dynamic.grants = grants;
        if dynamic.grants.scopes_known && !dynamic.grants.read_moderated_channels {
            dynamic.moderated_channels.clear();
            dynamic.moderated_channels_status = ModeratedChannelsSyncStatus::MissingScope;
        }
        self.snapshot() != before
    }

    pub fn set_moderated_channels_status(
        &mut self,
        provider: ProviderId,
        status: ModeratedChannelsSyncStatus,
    ) -> bool {
        let before = self.snapshot();
        let dynamic = self.dynamic_mut(provider);
        dynamic.moderated_channels_status = status;
        if status == ModeratedChannelsSyncStatus::MissingScope {
            dynamic.moderated_channels.clear();
        }
        self.snapshot() != before
    }

    pub fn mark_moderated_channels_error_if_unready(&mut self, provider: ProviderId) -> bool {
        let before = self.snapshot();
        let dynamic = self.dynamic_mut(provider);
        if dynamic.moderated_channels_status != ModeratedChannelsSyncStatus::Ready {
            dynamic.moderated_channels_status = ModeratedChannelsSyncStatus::Error;
        }
        self.snapshot() != before
    }

    pub fn replace_moderated_channels(
        &mut self,
        provider: ProviderId,
        broadcaster_ids: HashSet<String>,
    ) -> bool {
        let before = self.snapshot();
        let dynamic = self.dynamic_mut(provider);
        // If Twitch authoritatively lists a channel again, clear any prior role-loss revocation for it.
        dynamic
            .revoked_channels
            .retain(|broadcaster_id, _| !broadcaster_ids.contains(broadcaster_id));
        dynamic.moderated_channels = broadcaster_ids;
        dynamic.moderated_channels_status = ModeratedChannelsSyncStatus::Ready;
        self.snapshot() != before
    }

    pub fn report_channel_permission_loss(
        &mut self,
        provider: ProviderId,
        broadcaster_id: &str,
        reason: String,
    ) -> bool {
        let before = self.snapshot();
        let dynamic = self.dynamic_mut(provider);
        dynamic.moderated_channels.remove(broadcaster_id);
        dynamic
            .revoked_channels
            .insert(broadcaster_id.to_owned(), reason);
        self.snapshot() != before
    }

    pub fn set_static_provider_channels(
        &mut self,
        provider: ProviderId,
        account_user_id: Option<String>,
        channels: HashMap<String, ChannelModerationCapabilities>,
    ) -> bool {
        let before = self.snapshot();
        self.providers.insert(
            provider,
            ProviderCapabilityBackend::Static {
                account_user_id,
                channels,
            },
        );
        self.snapshot() != before
    }

    pub fn capabilities_for(
        &self,
        provider: ProviderId,
        broadcaster_id: &str,
    ) -> ChannelModerationCapabilities {
        match self.providers.get(&provider) {
            Some(ProviderCapabilityBackend::Dynamic(dynamic)) => {
                dynamic.capabilities_for(broadcaster_id)
            }
            Some(ProviderCapabilityBackend::Static { channels, .. }) => {
                channels.get(broadcaster_id).cloned().unwrap_or_else(|| {
                    ChannelModerationCapabilities::viewer(ModerationRoleSource::ProviderStatic)
                })
            }
            None => ChannelModerationCapabilities::default(),
        }
    }

    pub fn detailed_moderation_eligibility(
        &self,
        provider: ProviderId,
        broadcaster_id: &str,
    ) -> DetailedModerationAuthState {
        self.capabilities_for(provider, broadcaster_id)
            .detailed_ingestion
    }

    pub fn snapshot(&self) -> ModerationCapabilitiesState {
        let mut providers = HashMap::with_capacity(self.providers.len());
        for (&provider, backend) in &self.providers {
            let state = match backend {
                ProviderCapabilityBackend::Dynamic(dynamic) => dynamic.snapshot(),
                ProviderCapabilityBackend::Static {
                    account_user_id,
                    channels,
                } => ProviderModerationState {
                    account_user_id: account_user_id.clone(),
                    grants: ModerationScopeGrants::all_granted(),
                    moderated_channels_status: ModeratedChannelsSyncStatus::Ready,
                    channels: channels.clone(),
                },
            };
            providers.insert(provider.as_str().to_owned(), state);
        }
        ModerationCapabilitiesState { providers }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full_moderation_scopes() -> Vec<String> {
        vec![
            "user:read:chat",
            "user:read:moderated_channels",
            "moderator:manage:banned_users",
            "moderator:manage:chat_messages",
            "moderator:manage:chat_settings",
            "moderator:read:blocked_terms",
            "moderator:read:unban_requests",
            "moderator:read:warnings",
            "moderator:read:moderators",
            "moderator:read:vips",
        ]
        .into_iter()
        .map(ToOwned::to_owned)
        .collect()
    }

    #[test]
    fn scope_grants_accept_either_read_or_manage_for_channel_moderate_v2() {
        let grants = ModerationScopeGrants::from_scopes(Some(&full_moderation_scopes()));
        assert!(grants.scopes_known);
        assert!(grants.read_moderated_channels);
        assert!(grants.manage_banned_users);
        assert!(grants.manage_chat_messages);
        assert!(grants.manage_chat_settings);
        assert!(grants.detailed_moderation_events);
        assert!(grants.missing_action_scopes.is_empty());
        assert!(grants.missing_chat_settings_scopes.is_empty());
        assert!(grants.missing_detailed_event_scopes.is_empty());

        // Switching read scopes to manage scopes still satisfies channel.moderate v2.
        let manage_variants: Vec<String> = vec![
            "moderator:manage:blocked_terms",
            "moderator:read:chat_settings",
            "moderator:manage:unban_requests",
            "moderator:read:banned_users",
            "moderator:read:chat_messages",
            "moderator:manage:warnings",
            "moderator:read:moderators",
            "moderator:read:vips",
        ]
        .into_iter()
        .map(ToOwned::to_owned)
        .collect();
        let read_only_actions = ModerationScopeGrants::from_scopes(Some(&manage_variants));
        assert!(read_only_actions.detailed_moderation_events);
        assert!(!read_only_actions.manage_banned_users);
        assert!(!read_only_actions.manage_chat_messages);
        assert!(!read_only_actions.manage_chat_settings);
    }

    #[test]
    fn broadcaster_is_detected_even_without_moderated_channels_scope_and_reports_missing_scopes() {
        let mut store = ModerationCapabilityStore::default();
        let legacy_scopes = vec!["user:read:chat".to_owned(), "user:write:chat".to_owned()];
        store.configure_dynamic_provider(
            ProviderId::TWITCH,
            "100".to_owned(),
            ModerationScopeGrants::from_scopes(Some(&legacy_scopes)),
        );

        let own_channel = store.capabilities_for(ProviderId::TWITCH, "100");
        assert_eq!(own_channel.role, ChannelModerationRole::Broadcaster);
        assert_eq!(
            own_channel.role_source,
            ModerationRoleSource::BroadcasterMatch
        );
        assert!(!own_channel.can_delete_messages);
        assert!(!own_channel.can_ban_and_timeout);
        assert!(!own_channel.can_manage_chat_settings);
        assert!(!own_channel.can_subscribe_detailed_moderation);
        assert!(matches!(
            own_channel.detailed_ingestion,
            DetailedModerationAuthState::MissingScopes { ref missing } if missing.len() == 8
        ));

        let other_channel = store.capabilities_for(ProviderId::TWITCH, "200");
        assert_eq!(other_channel.role, ChannelModerationRole::Unknown);
        assert_eq!(other_channel.role_source, ModerationRoleSource::Unavailable);
    }

    #[test]
    fn moderator_role_gain_loss_and_permission_revocation_update_handoff_state() {
        let mut store = ModerationCapabilityStore::default();
        store.configure_dynamic_provider(
            ProviderId::TWITCH,
            "100".to_owned(),
            ModerationScopeGrants::from_scopes(Some(&full_moderation_scopes())),
        );
        store.replace_moderated_channels(ProviderId::TWITCH, HashSet::from(["200".to_owned()]));

        let mod_channel = store.capabilities_for(ProviderId::TWITCH, "200");
        assert_eq!(mod_channel.role, ChannelModerationRole::Moderator);
        assert!(mod_channel.can_delete_messages);
        assert!(mod_channel.can_ban_and_timeout);
        assert!(mod_channel.can_manage_chat_settings);
        assert!(mod_channel.can_subscribe_detailed_moderation);
        assert_eq!(
            store.detailed_moderation_eligibility(ProviderId::TWITCH, "200"),
            DetailedModerationAuthState::Eligible
        );

        let viewer_channel = store.capabilities_for(ProviderId::TWITCH, "300");
        assert_eq!(viewer_channel.role, ChannelModerationRole::Viewer);
        assert_eq!(
            store.detailed_moderation_eligibility(ProviderId::TWITCH, "300"),
            DetailedModerationAuthState::IneligibleRole
        );

        // Channel-level revocation disables detailed ingestion and actions without touching own channel.
        assert!(store.report_channel_permission_loss(
            ProviderId::TWITCH,
            "200",
            "authorization_revoked".to_owned(),
        ));
        assert_eq!(
            store.detailed_moderation_eligibility(ProviderId::TWITCH, "200"),
            DetailedModerationAuthState::PermissionRevoked {
                reason: "authorization_revoked".to_owned()
            }
        );
        assert_eq!(
            store.detailed_moderation_eligibility(ProviderId::TWITCH, "100"),
            DetailedModerationAuthState::Eligible
        );

        // Authoritative refresh confirming re-mod restores eligibility.
        store.replace_moderated_channels(ProviderId::TWITCH, HashSet::from(["200".to_owned()]));
        assert_eq!(
            store.detailed_moderation_eligibility(ProviderId::TWITCH, "200"),
            DetailedModerationAuthState::Eligible
        );

        // Authoritative refresh omitting channel transitions Moderator -> Viewer (role loss).
        store.replace_moderated_channels(ProviderId::TWITCH, HashSet::new());
        assert_eq!(
            store.capabilities_for(ProviderId::TWITCH, "200").role,
            ChannelModerationRole::Viewer
        );
        assert_eq!(
            store.detailed_moderation_eligibility(ProviderId::TWITCH, "200"),
            DetailedModerationAuthState::IneligibleRole
        );
    }

    #[test]
    fn switching_account_clears_previous_moderated_channels_and_revocations() {
        let mut store = ModerationCapabilityStore::default();
        store.configure_dynamic_provider(
            ProviderId::TWITCH,
            "100".to_owned(),
            ModerationScopeGrants::from_scopes(Some(&full_moderation_scopes())),
        );
        store.replace_moderated_channels(ProviderId::TWITCH, HashSet::from(["200".to_owned()]));
        store.report_channel_permission_loss(ProviderId::TWITCH, "300", "moderator_removed".into());

        store.configure_dynamic_provider(
            ProviderId::TWITCH,
            "999".to_owned(),
            ModerationScopeGrants::from_scopes(Some(&full_moderation_scopes())),
        );

        assert_eq!(
            store.capabilities_for(ProviderId::TWITCH, "200").role,
            ChannelModerationRole::Unknown
        );
        assert_eq!(
            store.capabilities_for(ProviderId::TWITCH, "300").role,
            ChannelModerationRole::Unknown
        );
        assert_eq!(
            store.capabilities_for(ProviderId::TWITCH, "999").role,
            ChannelModerationRole::Broadcaster
        );
    }
}
