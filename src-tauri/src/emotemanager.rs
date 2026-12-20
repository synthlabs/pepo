use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
};

use tracing::{debug, error};

use crate::chat::ProviderId;
use crate::emote::{
    cache::{EmoteCacheTrait, MultiCache},
    persist::{SharedEmoteMetadataStore, TauriEmoteMetadataStore},
    providers::{
        bttv::BttvProvider, ffz::FfzProvider, http::provider_client, seventv::SeventvProvider,
        twitch::TwitchProvider, EmoteProvider, GLOBAL_SCOPE_KEY,
    },
    usage::EmoteUsageTracker,
    Emote,
};
use crate::token::TokenManager;
use crate::types::{EmoteProviderId, EmoteSearchSortOrder, EmoteSettings, ProviderSettings};

type ProviderRef = Arc<dyn EmoteProvider<MultiCache>>;
// TODO: switch to a RWLock instead of Mutex
type SharedProviders = Arc<Mutex<Vec<ProviderRef>>>;
type SharedMap<V> = Arc<Mutex<HashMap<String, V>>>;
type EphemeralEmotes = HashMap<ProviderId, HashMap<String, super::emote::cache::EmoteCache>>;

#[cfg(feature = "memory-diagnostics")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EmoteManagerDiagnostics {
    pub twitch: crate::emote::providers::EmoteProviderCacheStats,
    pub bttv: crate::emote::providers::EmoteProviderCacheStats,
    pub ffz: crate::emote::providers::EmoteProviderCacheStats,
    pub seventv: crate::emote::providers::EmoteProviderCacheStats,
    pub ephemeral_scopes: usize,
    pub ephemeral_emotes: usize,
    pub name_cache_entries: usize,
}

#[derive(Clone)]
pub struct EmoteManager {
    pub providers: SharedProviders,
    client: twitch_api::HelixClient<'static, reqwest::Client>,
    token_manager: Option<TokenManager>,
    persistence: SharedEmoteMetadataStore,
    usage: EmoteUsageTracker,
    name_cache: SharedMap<String>,
    ephemeral: Arc<Mutex<EphemeralEmotes>>,
    owner: String,
    account_key: String,
}

impl EmoteManager {
    pub fn empty(
        client: twitch_api::HelixClient<'static, reqwest::Client>,
        token_manager: TokenManager,
        app_handle: tauri::AppHandle,
        owner: String,
        account_key: String,
        usage: EmoteUsageTracker,
    ) -> EmoteManager {
        EmoteManager {
            providers: Arc::new(Mutex::new(Vec::new())),
            client,
            token_manager: Some(token_manager),
            persistence: Arc::new(TauriEmoteMetadataStore::new(app_handle)),
            usage,
            name_cache: Default::default(),
            ephemeral: Default::default(),
            owner,
            account_key,
        }
    }

    #[cfg(test)]
    fn with_persistence_for_test(persistence: SharedEmoteMetadataStore) -> EmoteManager {
        EmoteManager {
            providers: Arc::new(Mutex::new(Vec::new())),
            client: twitch_api::HelixClient::with_client(reqwest::Client::new()),
            token_manager: None,
            persistence,
            usage: EmoteUsageTracker::in_memory(),
            name_cache: Default::default(),
            ephemeral: Default::default(),
            owner: String::new(),
            account_key: EmoteUsageTracker::account_key(ProviderId::TWITCH, "test-user"),
        }
    }

    pub fn preload(
        &self,
        scope: &str,
        emote_settings: &EmoteSettings,
        provider_settings: &ProviderSettings,
    ) {
        let providers = self.ensure_providers(emote_settings);
        for p in &providers {
            let hydrated_global = p.hydrate_cache(GLOBAL_SCOPE_KEY, provider_settings);
            let hydrated_channel =
                scope != GLOBAL_SCOPE_KEY && p.hydrate_cache(scope, provider_settings);
            if hydrated_global || hydrated_channel {
                debug!(
                    provider = %p.get_name(),
                    scope,
                    hydrated_global,
                    hydrated_channel,
                    "preloaded persisted emote metadata"
                );
            }
        }
    }

    pub fn schedule(
        &self,
        app: &tauri::AppHandle,
        engine: &Arc<crate::chat::ChatEngine>,
        channel: Option<(String, String)>,
    ) {
        use tauri::Manager;
        let settings = crate::app_settings(app.state::<crate::StateSyncer>().inner());
        let scope = channel
            .as_ref()
            .map(|(_, id)| id.as_str())
            .unwrap_or(GLOBAL_SCOPE_KEY);
        self.preload(scope, &settings.emotes, &settings.providers);
        for provider in self.ensure_providers(&settings.emotes) {
            let name = provider.get_name();
            let key = format!("emotes:{name}:{scope}");
            let cached = !provider
                .get_emote_cache(scope.to_owned())
                .search_emotes("", 1)
                .is_empty();
            let job_app = app.clone();
            let scope = scope.to_owned();
            let run_provider = provider.clone();
            app.state::<crate::network::NetworkRuntime>()
                .enqueue(crate::network::MetadataJob {
                    key,
                    provider: if provider.get_id() == EmoteProviderId::Twitch {
                        "twitch".into()
                    } else {
                        name.clone()
                    },
                    feature: format!(
                        "{} emotes",
                        match provider.get_id() {
                            EmoteProviderId::Twitch => "Twitch",
                            EmoteProviderId::Bttv => "BTTV",
                            EmoteProviderId::Ffz => "FFZ",
                            EmoteProviderId::Seventv => "7TV",
                        }
                    ),
                    cached,
                    priority: crate::network::metadata_priority(
                        engine,
                        channel
                            .as_ref()
                            .map(|(login, _)| (crate::chat::ProviderId::TWITCH, login.clone())),
                    ),
                    run: Arc::new(move || {
                        let provider = run_provider.clone();
                        let app = job_app.clone();
                        let scope = scope.clone();
                        Box::pin(async move {
                            let settings =
                                crate::app_settings(app.state::<crate::StateSyncer>().inner());
                            if !settings.emotes.provider_enabled(provider.get_id()) {
                                return Ok(());
                            }
                            let client = provider_client(&settings.providers);
                            if scope == GLOBAL_SCOPE_KEY {
                                provider.refresh_global(&client, &settings.providers).await
                            } else {
                                provider
                                    .refresh_channel(scope, &client, &settings.providers)
                                    .await
                            }
                        })
                    }),
                });
            if channel.is_none() && provider.get_id() == EmoteProviderId::Twitch {
                let app_ref = app.clone();
                app.state::<crate::network::NetworkRuntime>().enqueue(
                    crate::network::MetadataJob {
                        key: "emotes:twitch:user".into(),
                        provider: "twitch".into(),
                        feature: "Twitch user emotes".into(),
                        cached,
                        priority: crate::network::metadata_priority(engine, None),
                        run: Arc::new(move || {
                            let provider = provider.clone();
                            let app = app_ref.clone();
                            Box::pin(async move {
                                let settings =
                                    crate::app_settings(app.state::<crate::StateSyncer>().inner());
                                provider.refresh_user(&settings.providers).await
                            })
                        }),
                    },
                );
            }
        }
    }

    #[allow(dead_code, reason = "available to additional chat provider adapters")]
    pub fn register_ephemeral_channel(
        &self,
        provider: ProviderId,
        channel: String,
        emotes: Vec<Emote>,
    ) {
        let cache = super::emote::cache::EmoteCache::from_emotes(
            channel.clone(),
            provider.as_str().into(),
            emotes,
        );
        self.ephemeral
            .lock()
            .unwrap()
            .entry(provider)
            .or_default()
            .insert(channel, cache);
    }

    #[allow(dead_code, reason = "available to additional chat provider adapters")]
    pub fn get_ephemeral_cache(
        &self,
        provider: ProviderId,
        channel: &str,
    ) -> Option<super::emote::cache::EmoteCache> {
        self.ephemeral
            .lock()
            .unwrap()
            .get(&provider)?
            .get(channel)
            .cloned()
    }

    pub fn clear_ephemeral(&self) {
        self.ephemeral.lock().unwrap().clear();
    }

    pub fn channel_scopes(&self) -> HashSet<String> {
        let providers: Vec<ProviderRef> = self.providers.lock().unwrap().clone();
        let mut scopes = HashSet::new();
        for provider in providers {
            scopes.extend(provider.channel_scopes());
        }
        scopes
    }

    pub fn evict_channel_scope(&self, broadcaster_id: &str) -> bool {
        if broadcaster_id == GLOBAL_SCOPE_KEY {
            return false;
        }
        let providers: Vec<ProviderRef> = self.providers.lock().unwrap().clone();
        let mut evicted = false;
        for provider in providers {
            evicted |= provider.evict_channel_scope(broadcaster_id);
        }
        evicted
    }

    #[cfg(feature = "memory-diagnostics")]
    pub fn diagnostics(&self) -> EmoteManagerDiagnostics {
        let mut stats = EmoteManagerDiagnostics::default();
        let providers: Vec<ProviderRef> = self.providers.lock().unwrap().clone();
        for provider in providers {
            let cache_stats = provider.cache_stats();
            match provider.get_id() {
                EmoteProviderId::Twitch => stats.twitch = cache_stats,
                EmoteProviderId::Bttv => stats.bttv = cache_stats,
                EmoteProviderId::Ffz => stats.ffz = cache_stats,
                EmoteProviderId::Seventv => stats.seventv = cache_stats,
            }
        }
        {
            let ephemeral = self.ephemeral.lock().unwrap();
            for scopes in ephemeral.values() {
                stats.ephemeral_scopes += scopes.len();
                for cache in scopes.values() {
                    stats.ephemeral_emotes += cache.len();
                }
            }
        }
        stats.name_cache_entries = self.name_cache.lock().unwrap().len();
        stats
    }

    pub fn get_emote_cache(&self, scope: String, emote_settings: &EmoteSettings) -> MultiCache {
        let providers = self.providers.lock().unwrap();
        let provider_ids = emote_settings
            .clone()
            .normalized()
            .enabled_provider_ids_ordered();
        let caches: Vec<_> = provider_ids
            .iter()
            .flat_map(|id| providers.iter().find(|p| p.get_id() == *id))
            .flat_map(|p| p.get_emote_cache(scope.clone()).into_caches())
            .collect();

        let mc = MultiCache::new(caches);

        tracing::trace!(scope = scope, name = mc.name(), "get emote cache");
        mc
    }

    pub fn search_emotes(
        &self,
        query: &str,
        broadcaster_id: &str,
        limit: usize,
        emote_settings: &EmoteSettings,
    ) -> Vec<Emote> {
        let cache = self.get_emote_cache(broadcaster_id.to_owned(), emote_settings);
        if emote_settings.track_usage
            && emote_settings.search_sort_order == EmoteSearchSortOrder::MostUsed
        {
            let usage = self.usage.channel_usage(&self.account_key, broadcaster_id);
            cache.search_emotes_ranked(query, limit, &usage)
        } else {
            cache.search_emotes(query, limit)
        }
    }

    pub fn record_sent_message_emotes(
        &self,
        broadcaster_id: &str,
        message: &str,
        emote_settings: &EmoteSettings,
    ) {
        if !emote_settings.track_usage {
            return;
        }
        let cache = self.get_emote_cache(broadcaster_id.to_owned(), emote_settings);
        let emotes = EmoteUsageTracker::extract_message_emotes(message, &cache);
        if !emotes.is_empty() {
            self.usage
                .record_message_emotes(&self.account_key, broadcaster_id, &emotes);
        }
    }

    pub fn insert_twitch_fragment_emote(
        &self,
        scope: String,
        name: String,
        emote: Emote,
        emote_settings: &EmoteSettings,
    ) {
        let emote_settings = emote_settings.clone().normalized();
        if !emote_settings.provider_enabled(EmoteProviderId::Twitch) {
            return;
        }

        let providers = self.providers.lock().unwrap();
        if let Some(provider) = providers
            .iter()
            .find(|p| p.get_id() == EmoteProviderId::Twitch)
        {
            provider.insert_emote(scope, name, emote);
        }
    }

    fn provider(&self, id: EmoteProviderId) -> ProviderRef {
        match id {
            EmoteProviderId::Twitch => Arc::new(TwitchProvider::new(
                self.client.clone(),
                self.token_manager
                    .as_ref()
                    .expect("twitch provider requires token manager")
                    .clone(),
                self.persistence.clone(),
                self.owner.clone(),
            )),
            EmoteProviderId::Bttv => Arc::new(BttvProvider::new(self.persistence.clone())),
            EmoteProviderId::Ffz => Arc::new(FfzProvider::new(self.persistence.clone())),
            EmoteProviderId::Seventv => Arc::new(SeventvProvider::new(self.persistence.clone())),
        }
    }

    fn ensure_providers(&self, emote_settings: &EmoteSettings) -> Vec<ProviderRef> {
        let provider_ids = emote_settings
            .clone()
            .normalized()
            .enabled_provider_ids_ordered();
        let mut store = self.providers.lock().unwrap();
        let providers = provider_ids
            .into_iter()
            .map(|id| {
                store
                    .iter()
                    .find(|provider| provider.get_id() == id)
                    .cloned()
                    .unwrap_or_else(|| self.provider(id))
            })
            .collect::<Vec<_>>();
        *store = providers.clone();
        providers
    }

    pub fn resolve_user_name(&self, user_id: &str) -> Option<String> {
        // Check cache first
        {
            let cache = self.name_cache.lock().unwrap();
            if let Some(name) = cache.get(user_id) {
                return Some(name.clone());
            }
        }

        // Resolve via Helix API
        let result = tauri::async_runtime::block_on(async {
            let Some(token_manager) = &self.token_manager else {
                return Err("no active token".to_owned());
            };
            let Some(token) = token_manager.active_twitch_token().await else {
                return Err("no active token".to_owned());
            };
            self.client
                .get_user_from_id(user_id, &token)
                .await
                .map_err(|err| err.to_string())
        });

        match result {
            Ok(Some(user)) => {
                let name = user.display_name.to_string();
                debug!(user_id, name, "resolved user name for emote owner");
                let mut cache = self.name_cache.lock().unwrap();
                cache.insert(user_id.to_string(), name.clone());
                Some(name)
            }
            Ok(None) => {
                debug!(user_id, "no user found for emote owner id");
                None
            }
            Err(err) => {
                error!(user_id, "failed to resolve emote owner name: {}", err);
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emote::{
        cache::EmoteCacheTrait, persist::MemoryEmoteMetadataStore, providers::GLOBAL_SCOPE_KEY,
    };

    const NOW: u64 = 1_800_000_000;

    fn emote(name: &str) -> Emote {
        Emote {
            id: format!("id-{name}"),
            name: name.to_string(),
            provider: "BTTV".to_string(),
            scope: "Channel".to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn ephemeral_emotes_are_scoped_until_session_cleanup() {
        let manager = EmoteManager::with_persistence_for_test(MemoryEmoteMetadataStore::new(NOW));
        let first = ProviderId::new("first");
        let second = ProviderId::new("second");
        manager.register_ephemeral_channel(first, "1234".into(), vec![emote("First")]);
        manager.register_ephemeral_channel(second, "1234".into(), vec![emote("Second")]);
        let cache = manager.get_ephemeral_cache(first, "1234").unwrap();
        assert!(cache.has_emote("First".into()));
        assert!(!cache.has_emote("Second".into()));
        assert!(!manager
            .get_emote_cache("1234".into(), &EmoteSettings::default())
            .has_emote("First".into()));
        manager.clear_ephemeral();
        assert!(manager.get_ephemeral_cache(first, "1234").is_none());
        assert!(manager.get_ephemeral_cache(second, "1234").is_none());
    }

    fn bttv_only_settings() -> EmoteSettings {
        EmoteSettings {
            providers: vec![
                crate::types::EmoteProviderPreference {
                    id: EmoteProviderId::Bttv,
                    enabled: true,
                },
                crate::types::EmoteProviderPreference {
                    id: EmoteProviderId::Twitch,
                    enabled: false,
                },
                crate::types::EmoteProviderPreference {
                    id: EmoteProviderId::Ffz,
                    enabled: false,
                },
                crate::types::EmoteProviderPreference {
                    id: EmoteProviderId::Seventv,
                    enabled: false,
                },
            ],
            ..Default::default()
        }
    }

    #[test]
    fn ensure_providers_preserves_preloaded_channel_cache() {
        let persistence = MemoryEmoteMetadataStore::new(NOW);
        persistence.insert(
            EmoteProviderId::Bttv,
            "1234",
            vec![emote("CachedBTTV")],
            NOW,
        );
        let manager = EmoteManager::with_persistence_for_test(persistence);
        let settings = bttv_only_settings();

        manager.preload("1234", &settings, &ProviderSettings::default());
        manager.ensure_providers(&settings);

        let cache = manager.get_emote_cache("1234".to_string(), &settings);
        assert!(cache.has_emote("CachedBTTV".to_string()));
    }

    #[test]
    fn preload_reads_global_and_channel_scopes() {
        let persistence = MemoryEmoteMetadataStore::new(NOW);
        persistence.insert(
            EmoteProviderId::Bttv,
            GLOBAL_SCOPE_KEY,
            vec![emote("CachedGlobalBTTV")],
            NOW,
        );
        persistence.insert(
            EmoteProviderId::Bttv,
            "1234",
            vec![emote("CachedChannelBTTV")],
            NOW,
        );
        let manager = EmoteManager::with_persistence_for_test(persistence);
        let settings = bttv_only_settings();

        manager.preload("1234", &settings, &ProviderSettings::default());

        let cache = manager.get_emote_cache("1234".to_string(), &settings);
        assert!(cache.has_emote("CachedGlobalBTTV".to_string()));
        assert!(cache.has_emote("CachedChannelBTTV".to_string()));
    }

    #[test]
    fn record_sent_message_emotes_ranks_search_results_and_respects_settings() {
        let persistence = MemoryEmoteMetadataStore::new(NOW);
        persistence.insert(
            EmoteProviderId::Bttv,
            GLOBAL_SCOPE_KEY,
            vec![emote("Alpha"), emote("Beta"), emote("Gamma")],
            NOW,
        );
        let manager = EmoteManager::with_persistence_for_test(persistence);
        let mut settings = bttv_only_settings();
        manager.preload("chan-a", &settings, &ProviderSettings::default());

        // Sending Gamma in chan-a promotes Gamma to the top in chan-a and globally in chan-b.
        manager.record_sent_message_emotes("chan-a", "Gamma Gamma hello", &settings);
        let chan_a_results: Vec<String> = manager
            .search_emotes("", "chan-a", 10, &settings)
            .into_iter()
            .map(|e| e.name)
            .collect();
        assert_eq!(chan_a_results, vec!["Gamma", "Alpha", "Beta"]);

        let chan_b_before: Vec<String> = manager
            .search_emotes("", "chan-b", 10, &settings)
            .into_iter()
            .map(|e| e.name)
            .collect();
        assert_eq!(chan_b_before, vec!["Gamma", "Alpha", "Beta"]);

        // Sending Beta once in chan-b makes Beta outrank global-only Gamma in chan-b.
        manager.record_sent_message_emotes("chan-b", "Beta", &settings);
        let chan_b_after: Vec<String> = manager
            .search_emotes("", "chan-b", 10, &settings)
            .into_iter()
            .map(|e| e.name)
            .collect();
        assert_eq!(chan_b_after, vec!["Beta", "Gamma", "Alpha"]);

        // Turning off tracking ignores new sends and falls back to default order.
        settings.track_usage = false;
        manager.record_sent_message_emotes("chan-b", "Alpha", &settings);
        assert_eq!(
            manager
                .usage
                .channel_usage(&manager.account_key, "chan-b")
                .score_for("Alpha"),
            (0, 0, 0, 0)
        );
    }

    #[cfg(feature = "memory-diagnostics")]
    #[test]
    fn emote_manager_diagnostics_aggregates_provider_and_ephemeral_caches() {
        let persistence = MemoryEmoteMetadataStore::new(NOW);
        persistence.insert(
            EmoteProviderId::Bttv,
            GLOBAL_SCOPE_KEY,
            vec![emote("GlobalOne")],
            NOW,
        );
        persistence.insert(
            EmoteProviderId::Bttv,
            "chan-a",
            vec![emote("ChanOne"), emote("ChanTwo")],
            NOW,
        );
        let manager = EmoteManager::with_persistence_for_test(persistence);
        manager.preload(
            "chan-a",
            &bttv_only_settings(),
            &ProviderSettings::default(),
        );
        manager.register_ephemeral_channel(
            ProviderId::new("custom"),
            "room-1".into(),
            vec![emote("EphOne")],
        );

        let stats = manager.diagnostics();
        assert_eq!(stats.bttv.scopes, 2);
        assert_eq!(stats.bttv.global_emotes, 1);
        assert_eq!(stats.bttv.channel_scopes, 1);
        assert_eq!(stats.bttv.channel_emotes, 2);
        assert_eq!(stats.bttv.total_emotes, 3);
        assert_eq!(stats.ephemeral_scopes, 1);
        assert_eq!(stats.ephemeral_emotes, 1);
    }

    #[test]
    fn evict_channel_scope_clears_memory_only_and_rehydrates_from_persistence() {
        use crate::emote::persist::EmoteMetadataStore;

        let persistence = MemoryEmoteMetadataStore::new(NOW);
        persistence.insert(
            EmoteProviderId::Bttv,
            GLOBAL_SCOPE_KEY,
            vec![emote("GlobalOne")],
            NOW,
        );
        persistence.insert(EmoteProviderId::Bttv, "chan-a", vec![emote("ChanOne")], NOW);
        let manager = EmoteManager::with_persistence_for_test(persistence.clone());
        let emote_settings = bttv_only_settings();
        let provider_settings = ProviderSettings::default();
        manager.preload("chan-a", &emote_settings, &provider_settings);

        assert_eq!(manager.channel_scopes(), HashSet::from(["chan-a".into()]));
        assert!(!manager.evict_channel_scope(GLOBAL_SCOPE_KEY));
        assert!(manager.evict_channel_scope("chan-a"));
        assert!(!manager.evict_channel_scope("chan-a"));
        assert!(manager.channel_scopes().is_empty());

        // Global scope remains while evicted channel emotes are absent from memory.
        let after_evict = manager.get_emote_cache("chan-a".into(), &emote_settings);
        assert!(after_evict.has_emote("GlobalOne".into()));
        assert!(!after_evict.has_emote("ChanOne".into()));

        // Persisted scope stays intact and re-hydrates on preload.
        assert!(persistence
            .load_cache(EmoteProviderId::Bttv, "chan-a", "bttv", &provider_settings)
            .is_some());
        manager.preload("chan-a", &emote_settings, &provider_settings);
        let rehydrated = manager.get_emote_cache("chan-a".into(), &emote_settings);
        assert!(rehydrated.has_emote("ChanOne".into()));
    }
}
