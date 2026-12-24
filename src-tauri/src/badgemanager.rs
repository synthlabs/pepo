use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
};
use tracing::debug;

use crate::{
    badgepersist::{SharedBadgeMetadataStore, TauriBadgeMetadataStore},
    chat::ProviderId,
    emote::providers::GLOBAL_SCOPE_KEY,
    token::TokenManager,
    types::ProviderSettings,
};
use twitch_api::helix::chat::{get_channel_chat_badges, get_global_chat_badges};

type SharedMap<V> = Arc<Mutex<HashMap<String, V>>>;
type Scope<T> = HashMap<String, T>;
type EphemeralBadges = HashMap<ProviderId, HashMap<String, Scope<BadgeSet>>>;

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
pub struct BadgeSet {
    /// An ID that identifies this set of chat badges. For example, Bits or Subscriber.
    pub set_id: String,
    /// Contains chat badge objects for the set.
    pub versions: Vec<Arc<Badge>>,
}

impl BadgeSet {
    pub fn version(&self, version: &str) -> Option<Arc<Badge>> {
        self.versions
            .iter()
            .find(|b| b.id == version)
            .map(Arc::clone)
    }

    fn intern(mut self) -> Self {
        for badge in &mut self.versions {
            *badge = crate::intern::intern_badge_arc(Arc::clone(badge));
        }
        self
    }
}

impl From<twitch_api::helix::chat::BadgeSet> for BadgeSet {
    fn from(value: twitch_api::helix::chat::BadgeSet) -> Self {
        BadgeSet {
            set_id: value.set_id.to_string(),
            versions: value
                .versions
                .iter()
                .map(|b| {
                    crate::intern::intern_badge(Badge {
                        set_id: value.set_id.to_string(),
                        id: b.id.to_string(),
                        image_url_1x: b.image_url_1x.clone(),
                        image_url_2x: b.image_url_2x.clone(),
                        image_url_4x: b.image_url_4x.clone(),
                        title: b.title.clone(),
                        description: b.description.clone(),
                    })
                })
                .collect(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, Default, PartialEq, Eq, Hash)]
pub struct Badge {
    /// An ID that identifies this set of chat badges. For example, Bits or Subscriber.
    pub set_id: String,
    /// An ID that identifies this version of the badge. The ID can be any value.
    /// For example, for Bits, the ID is the Bits tier level, but for World of Warcraft, it could be Alliance or Horde.
    pub id: String,
    /// URL to png of size 28x28
    pub image_url_1x: String,
    /// URL to png of size 56x56
    pub image_url_2x: String,
    /// URL to png of size 112x112
    pub image_url_4x: String,
    /// Title of the badge
    pub title: String,
    /// Descrition of the badge
    pub description: String,
}

#[cfg(feature = "memory-diagnostics")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BadgeManagerDiagnostics {
    pub global_sets: usize,
    pub global_versions: usize,
    pub scoped_channels: usize,
    pub scoped_sets: usize,
    pub scoped_versions: usize,
    pub ephemeral_scopes: usize,
    pub ephemeral_sets: usize,
    pub ephemeral_versions: usize,
}

#[derive(Clone)]
pub struct BadgeManager {
    token_manager: Option<TokenManager>,
    persistence: SharedBadgeMetadataStore,
    global_badges: SharedMap<BadgeSet>,
    scoped_badges: SharedMap<Scope<BadgeSet>>,
    ephemeral: Arc<Mutex<EphemeralBadges>>,
}

impl BadgeManager {
    pub fn empty(token_manager: TokenManager, app_handle: tauri::AppHandle) -> BadgeManager {
        BadgeManager {
            token_manager: Some(token_manager),
            persistence: Arc::new(TauriBadgeMetadataStore::new(app_handle)),
            global_badges: Arc::new(Mutex::new(HashMap::new())),
            scoped_badges: Default::default(),
            ephemeral: Default::default(),
        }
    }

    #[cfg(test)]
    pub(crate) fn with_persistence_for_test(persistence: SharedBadgeMetadataStore) -> BadgeManager {
        BadgeManager {
            token_manager: None,
            persistence,
            global_badges: Arc::new(Mutex::new(HashMap::new())),
            scoped_badges: Default::default(),
            ephemeral: Default::default(),
        }
    }

    pub fn hydrate_global(&self, provider_settings: &ProviderSettings) {
        if !self.global_badges.lock().unwrap().is_empty() {
            return;
        }

        let Some(hydrated) = self
            .persistence
            .load_scope(GLOBAL_SCOPE_KEY, provider_settings)
        else {
            return;
        };
        let count = hydrated.count();
        let age_seconds = hydrated.age_seconds();
        *self.global_badges.lock().unwrap() = badge_sets_to_scope(hydrated.badge_sets);
        debug!(
            count,
            age_seconds, "hydrated persisted global badge metadata"
        );
    }

    pub fn hydrate_channel(&self, broadcaster_id: &str, provider_settings: &ProviderSettings) {
        {
            let scoped_badges = self.scoped_badges.lock().unwrap();
            if scoped_badges.contains_key(broadcaster_id) {
                return;
            }
        }

        let Some(hydrated) = self
            .persistence
            .load_scope(broadcaster_id, provider_settings)
        else {
            return;
        };
        let count = hydrated.count();
        let age_seconds = hydrated.age_seconds();
        self.scoped_badges.lock().unwrap().insert(
            broadcaster_id.to_string(),
            badge_sets_to_scope(hydrated.badge_sets),
        );
        debug!(
            broadcaster_id,
            count, age_seconds, "hydrated persisted channel badge metadata"
        );
    }

    pub async fn refresh(
        &self,
        scope: &str,
        client: &twitch_api::HelixClient<'static, reqwest::Client>,
        settings: &ProviderSettings,
    ) -> Result<(), crate::network::Failure> {
        use crate::network::Failure;
        if scope == GLOBAL_SCOPE_KEY {
            self.hydrate_global(settings);
        } else {
            self.hydrate_channel(scope, settings);
        }
        let manager = self.token_manager.as_ref().ok_or_else(|| {
            Failure::new("authentication", "Waiting for Twitch authentication.", true)
        })?;
        let token = manager.active_twitch_token().await.ok_or_else(|| {
            Failure::new("authentication", "Waiting for Twitch authentication.", true)
        })?;
        let response: Vec<twitch_api::helix::chat::BadgeSet> = if scope == GLOBAL_SCOPE_KEY {
            client
                .req_get(
                    get_global_chat_badges::GetGlobalChatBadgesRequest::new(),
                    &token,
                )
                .await
                .map_err(Failure::helix)?
                .data
        } else {
            client
                .req_get(
                    get_channel_chat_badges::GetChannelChatBadgesRequest::broadcaster_id(
                        scope.to_owned(),
                    ),
                    &token,
                )
                .await
                .map_err(Failure::helix)?
                .data
        };
        let badges = response.into_iter().map(BadgeSet::from).collect();
        if scope == GLOBAL_SCOPE_KEY {
            self.store_global_badges(badges, settings);
        } else {
            self.store_channel_badges(scope.into(), badges, settings);
        }
        Ok(())
    }

    pub fn schedule(
        &self,
        app: &tauri::AppHandle,
        engine: &std::sync::Arc<crate::chat::ChatEngine>,
        channel: Option<(String, String)>,
    ) {
        use tauri::Manager;
        let scope = channel
            .as_ref()
            .map(|(_, id)| id.as_str())
            .unwrap_or(GLOBAL_SCOPE_KEY)
            .to_owned();
        let settings = crate::app_settings(app.state::<crate::StateSyncer>().inner());
        if channel.is_none() {
            self.hydrate_global(&settings.providers);
        } else {
            self.hydrate_channel(&scope, &settings.providers);
        }
        let cached = if channel.is_none() {
            !self.global_badges.lock().unwrap().is_empty()
        } else {
            self.scoped_badges.lock().unwrap().contains_key(&scope)
        };
        let manager = self.clone();
        let app_ref = app.clone();
        app.state::<crate::network::NetworkRuntime>()
            .enqueue(crate::network::MetadataJob {
                key: format!("badges:{scope}"),
                provider: "twitch".into(),
                feature: "Twitch badges".into(),
                cached,
                priority: crate::network::metadata_priority(
                    engine,
                    channel.map(|(login, _)| (ProviderId::TWITCH, login)),
                ),
                run: std::sync::Arc::new(move || {
                    let manager = manager.clone();
                    let app = app_ref.clone();
                    let scope = scope.clone();
                    Box::pin(async move {
                        let settings =
                            crate::app_settings(app.state::<crate::StateSyncer>().inner());
                        let client = app
                            .state::<twitch_api::HelixClient<'static, reqwest::Client>>()
                            .inner()
                            .clone();
                        manager.refresh(&scope, &client, &settings.providers).await
                    })
                }),
            });
    }

    pub fn resolve_version(
        &self,
        set_id: &str,
        version_id: &str,
        channel: &str,
    ) -> Option<Arc<Badge>> {
        if let Some(badge) = self
            .scoped_badges
            .lock()
            .unwrap()
            .get(channel)
            .and_then(|scope| scope.get(set_id))
            .and_then(|set| set.version(version_id))
        {
            return Some(badge);
        }
        self.global_badges
            .lock()
            .unwrap()
            .get(set_id)
            .and_then(|set| set.version(version_id))
    }

    #[cfg(test)]
    pub fn get_sync(&self, set_id: &str, channel: &str) -> Option<BadgeSet> {
        if let Some(badge_set) = self
            .scoped_badges
            .lock()
            .unwrap()
            .get(channel)
            .and_then(|scope| scope.get(set_id))
            .cloned()
        {
            return Some(badge_set);
        }
        self.global_badges.lock().unwrap().get(set_id).cloned()
    }

    #[allow(dead_code, reason = "available to additional chat provider adapters")]
    pub fn register_ephemeral_channel(
        &self,
        provider: ProviderId,
        channel: String,
        badge_sets: Vec<BadgeSet>,
    ) {
        self.ephemeral
            .lock()
            .unwrap()
            .entry(provider)
            .or_default()
            .insert(channel, badge_sets_to_scope(badge_sets));
    }

    #[allow(dead_code, reason = "available to additional chat provider adapters")]
    pub fn get_ephemeral_sync(
        &self,
        provider: ProviderId,
        set_id: &str,
        channel: &str,
    ) -> Option<BadgeSet> {
        self.ephemeral
            .lock()
            .unwrap()
            .get(&provider)?
            .get(channel)?
            .get(set_id)
            .cloned()
    }

    pub fn clear_ephemeral(&self) {
        self.ephemeral.lock().unwrap().clear();
    }

    pub fn channel_scopes(&self) -> HashSet<String> {
        self.scoped_badges.lock().unwrap().keys().cloned().collect()
    }

    pub fn evict_channel_scope(&self, broadcaster_id: &str) -> bool {
        if broadcaster_id == GLOBAL_SCOPE_KEY {
            return false;
        }
        self.scoped_badges
            .lock()
            .unwrap()
            .remove(broadcaster_id)
            .is_some()
    }

    #[cfg(feature = "memory-diagnostics")]
    pub fn diagnostics(&self) -> BadgeManagerDiagnostics {
        let mut stats = BadgeManagerDiagnostics::default();
        {
            let global = self.global_badges.lock().unwrap();
            stats.global_sets = global.len();
            stats.global_versions = global.values().map(|set| set.versions.len()).sum();
        }
        {
            let scoped = self.scoped_badges.lock().unwrap();
            stats.scoped_channels = scoped.len();
            for sets in scoped.values() {
                stats.scoped_sets += sets.len();
                stats.scoped_versions += sets.values().map(|set| set.versions.len()).sum::<usize>();
            }
        }
        {
            let ephemeral = self.ephemeral.lock().unwrap();
            for channels in ephemeral.values() {
                stats.ephemeral_scopes += channels.len();
                for sets in channels.values() {
                    stats.ephemeral_sets += sets.len();
                    stats.ephemeral_versions +=
                        sets.values().map(|set| set.versions.len()).sum::<usize>();
                }
            }
        }
        stats
    }

    fn store_global_badges(&self, badge_sets: Vec<BadgeSet>, provider_settings: &ProviderSettings) {
        self.persistence
            .save_scope(GLOBAL_SCOPE_KEY, badge_sets.clone(), provider_settings);
        *self.global_badges.lock().unwrap() = badge_sets_to_scope(badge_sets);
    }

    fn store_channel_badges(
        &self,
        broadcaster_id: String,
        badge_sets: Vec<BadgeSet>,
        provider_settings: &ProviderSettings,
    ) {
        self.persistence
            .save_scope(&broadcaster_id, badge_sets.clone(), provider_settings);
        self.scoped_badges
            .lock()
            .unwrap()
            .insert(broadcaster_id, badge_sets_to_scope(badge_sets));
    }
}

fn badge_sets_to_scope(badge_sets: Vec<BadgeSet>) -> Scope<BadgeSet> {
    badge_sets
        .into_iter()
        .map(|badge_set| {
            let badge_set = badge_set.intern();
            (badge_set.set_id.clone(), badge_set)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::badgepersist::{BadgeMetadataStore, MemoryBadgeMetadataStore};

    const NOW: u64 = 1_800_000_000;

    fn badge_set(set_id: &str, version_id: &str, url: &str) -> BadgeSet {
        BadgeSet {
            set_id: set_id.to_string(),
            versions: vec![Arc::new(Badge {
                set_id: set_id.to_string(),
                id: version_id.to_string(),
                image_url_4x: url.to_string(),
                title: set_id.to_string(),
                ..Default::default()
            })],
        }
    }

    #[tokio::test]
    async fn hydrate_global_uses_persisted_badges() {
        let persistence = MemoryBadgeMetadataStore::new(NOW);
        persistence.insert(
            GLOBAL_SCOPE_KEY,
            vec![badge_set("moderator", "1", "https://example.com/mod.png")],
            NOW,
        );
        let manager = BadgeManager::with_persistence_for_test(persistence);

        manager.hydrate_global(&ProviderSettings::default());

        let badge = manager.resolve_version("moderator", "1", "1234").unwrap();
        assert_eq!(badge.image_url_4x, "https://example.com/mod.png");
    }

    #[tokio::test]
    async fn hydrate_channel_uses_persisted_badges_before_refresh() {
        let persistence = MemoryBadgeMetadataStore::new(NOW);
        persistence.insert(
            "1234",
            vec![badge_set(
                "subscriber",
                "12",
                "https://example.com/sub-12.png",
            )],
            NOW,
        );
        let manager = BadgeManager::with_persistence_for_test(persistence);

        manager.hydrate_channel("1234", &ProviderSettings::default());

        let badge = manager.resolve_version("subscriber", "12", "1234").unwrap();
        assert_eq!(badge.image_url_4x, "https://example.com/sub-12.png");
    }

    #[tokio::test]
    async fn channel_load_without_token_keeps_hydrated_badges() {
        let persistence = MemoryBadgeMetadataStore::new(NOW);
        persistence.insert(
            "1234",
            vec![badge_set(
                "subscriber",
                "12",
                "https://example.com/cached-sub.png",
            )],
            NOW,
        );
        let manager = BadgeManager::with_persistence_for_test(persistence);
        let client = twitch_api::HelixClient::with_client(reqwest::Client::new());

        let error = manager
            .refresh("1234", &client, &ProviderSettings::default())
            .await
            .unwrap_err();
        assert_eq!(error.category, "authentication");

        let badge = manager.resolve_version("subscriber", "12", "1234").unwrap();
        assert_eq!(badge.image_url_4x, "https://example.com/cached-sub.png");
    }

    #[tokio::test]
    async fn successful_empty_channel_refresh_replaces_cached_badges() {
        let persistence = MemoryBadgeMetadataStore::new(NOW);
        persistence.insert(
            "1234",
            vec![badge_set(
                "subscriber",
                "12",
                "https://example.com/cached-sub.png",
            )],
            NOW,
        );
        let manager = BadgeManager::with_persistence_for_test(persistence.clone());
        manager.hydrate_channel("1234", &ProviderSettings::default());

        manager.store_channel_badges("1234".to_string(), Vec::new(), &ProviderSettings::default());

        assert!(manager.get_sync("subscriber", "1234").is_none());
        let persisted = persistence
            .load_scope("1234", &ProviderSettings::default())
            .unwrap();
        assert_eq!(persisted.count(), 0);
    }

    #[tokio::test]
    async fn ephemeral_badges_are_scoped_and_safe_to_read_in_tokio() {
        let persistence = MemoryBadgeMetadataStore::new(NOW);
        let manager = BadgeManager::with_persistence_for_test(persistence.clone());
        let first = ProviderId::new("first");
        let second = ProviderId::new("second");
        manager.register_ephemeral_channel(
            first,
            "1234".into(),
            vec![badge_set("same", "1", "first")],
        );
        manager.register_ephemeral_channel(
            second,
            "1234".into(),
            vec![badge_set("same", "1", "second")],
        );
        assert_eq!(
            manager
                .get_ephemeral_sync(second, "same", "1234")
                .unwrap()
                .version("1")
                .unwrap()
                .image_url_4x,
            "second"
        );
        assert!(manager.get_sync("same", "1234").is_none());
        assert!(persistence
            .load_scope("1234", &ProviderSettings::default())
            .is_none());
        manager.register_ephemeral_channel(first, "1234".into(), Vec::new());
        assert!(manager.get_ephemeral_sync(first, "same", "1234").is_none());
        assert!(manager.get_ephemeral_sync(second, "same", "1234").is_some());
    }

    #[cfg(feature = "memory-diagnostics")]
    #[test]
    fn badge_manager_diagnostics_counts_global_scoped_and_ephemeral_sets() {
        let persistence = MemoryBadgeMetadataStore::new(NOW);
        persistence.insert(
            GLOBAL_SCOPE_KEY,
            vec![badge_set("moderator", "1", "https://example.com/mod.png")],
            NOW,
        );
        persistence.insert(
            "chan-1",
            vec![BadgeSet {
                set_id: "subscriber".into(),
                versions: vec![
                    Arc::new(Badge {
                        set_id: "subscriber".into(),
                        id: "0".into(),
                        ..Default::default()
                    }),
                    Arc::new(Badge {
                        set_id: "subscriber".into(),
                        id: "12".into(),
                        ..Default::default()
                    }),
                ],
            }],
            NOW,
        );
        let manager = BadgeManager::with_persistence_for_test(persistence);
        manager.hydrate_global(&ProviderSettings::default());
        manager.hydrate_channel("chan-1", &ProviderSettings::default());
        manager.register_ephemeral_channel(
            ProviderId::new("custom"),
            "room-1".into(),
            vec![badge_set("vip", "1", "https://example.com/vip.png")],
        );

        let stats = manager.diagnostics();
        assert_eq!(stats.global_sets, 1);
        assert_eq!(stats.global_versions, 1);
        assert_eq!(stats.scoped_channels, 1);
        assert_eq!(stats.scoped_sets, 1);
        assert_eq!(stats.scoped_versions, 2);
        assert_eq!(stats.ephemeral_scopes, 1);
        assert_eq!(stats.ephemeral_sets, 1);
        assert_eq!(stats.ephemeral_versions, 1);
    }

    #[test]
    fn evict_channel_scope_clears_memory_only_and_rehydrates_from_persistence() {
        let persistence = MemoryBadgeMetadataStore::new(NOW);
        persistence.insert(
            GLOBAL_SCOPE_KEY,
            vec![badge_set("moderator", "1", "https://example.com/mod.png")],
            NOW,
        );
        persistence.insert(
            "chan-1",
            vec![badge_set(
                "subscriber",
                "12",
                "https://example.com/sub-12.png",
            )],
            NOW,
        );
        let manager = BadgeManager::with_persistence_for_test(persistence.clone());
        let settings = ProviderSettings::default();
        manager.hydrate_global(&settings);
        manager.hydrate_channel("chan-1", &settings);

        assert_eq!(manager.channel_scopes(), HashSet::from(["chan-1".into()]));
        assert!(!manager.evict_channel_scope(GLOBAL_SCOPE_KEY));
        assert!(manager.evict_channel_scope("chan-1"));
        assert!(!manager.evict_channel_scope("chan-1"));
        assert!(manager.channel_scopes().is_empty());

        // Global badges remain intact while channel scope is gone from memory.
        assert!(manager.get_sync("moderator", "chan-1").is_some());
        assert!(manager.get_sync("subscriber", "chan-1").is_none());

        // Persistence still holds the channel scope so re-hydration works without network.
        assert!(persistence.load_scope("chan-1", &settings).is_some());
        manager.hydrate_channel("chan-1", &settings);
        assert!(manager.get_sync("subscriber", "chan-1").is_some());
    }

    #[test]
    fn identical_badges_across_channels_share_one_arc() {
        let persistence = MemoryBadgeMetadataStore::new(NOW);
        persistence.insert(
            "chan-a",
            vec![badge_set(
                "subscriber",
                "0",
                "https://example.com/shared-sub.png",
            )],
            NOW,
        );
        persistence.insert(
            "chan-b",
            vec![badge_set(
                "subscriber",
                "0",
                "https://example.com/shared-sub.png",
            )],
            NOW,
        );
        let manager = BadgeManager::with_persistence_for_test(persistence);
        let settings = ProviderSettings::default();
        manager.hydrate_channel("chan-a", &settings);
        manager.hydrate_channel("chan-b", &settings);

        let a = manager
            .resolve_version("subscriber", "0", "chan-a")
            .unwrap();
        let b = manager
            .resolve_version("subscriber", "0", "chan-b")
            .unwrap();
        assert!(Arc::ptr_eq(&a, &b));
    }
}
