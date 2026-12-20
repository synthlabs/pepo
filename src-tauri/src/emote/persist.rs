#[cfg(test)]
use std::{collections::HashMap, sync::Mutex};
use std::{
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use tauri::AppHandle;
use tracing::{debug, error, warn};

use crate::{
    cache_db::MetadataCacheDb,
    emote::{cache::EmoteCache, providers::GLOBAL_SCOPE_KEY, Emote},
    types::{EmoteProviderId, ProviderSettings},
};

const SCHEMA_VERSION: u32 = 1;

pub(crate) type SharedEmoteMetadataStore = Arc<dyn EmoteMetadataStore>;

pub(crate) trait EmoteMetadataStore: Send + Sync {
    fn load_cache(
        &self,
        provider_id: EmoteProviderId,
        scope_key: &str,
        provider_name: &str,
        provider_settings: &ProviderSettings,
    ) -> Option<HydratedEmoteCache>;

    fn save_cache(
        &self,
        provider_id: EmoteProviderId,
        scope_key: &str,
        cache: &EmoteCache,
        provider_settings: &ProviderSettings,
    );
}

pub(crate) struct HydratedEmoteCache {
    pub cache: EmoteCache,
    pub saved_at_unix_secs: u64,
    pub loaded_at_unix_secs: u64,
}

impl HydratedEmoteCache {
    pub fn count(&self) -> usize {
        self.cache.len()
    }

    pub fn age_seconds(&self) -> u64 {
        self.loaded_at_unix_secs
            .saturating_sub(self.saved_at_unix_secs)
    }
}

#[derive(Clone)]
pub(crate) struct TauriEmoteMetadataStore {
    db: MetadataCacheDb,
}

impl TauriEmoteMetadataStore {
    pub fn new(app: AppHandle) -> Self {
        Self {
            db: MetadataCacheDb::from_app(&app),
        }
    }

    #[cfg(test)]
    pub(crate) fn with_db(db: MetadataCacheDb) -> Self {
        Self { db }
    }

    fn load_cache_at(
        &self,
        provider_id: EmoteProviderId,
        scope_key: &str,
        provider_name: &str,
        now: u64,
        provider_settings: &ProviderSettings,
    ) -> Option<HydratedEmoteCache> {
        let provider = provider_key(provider_id);
        let row = self.db.load_emote_row(provider, scope_key)?;
        match validate_row(
            row.schema_version,
            scope_key,
            row.saved_at_unix_secs,
            now,
            provider_settings,
        ) {
            Ok(()) => {}
            Err(LoadRejection::Expired) => {
                debug!(
                    provider,
                    scope_key, "deleting expired persisted emote metadata"
                );
                self.db.delete_emote_row(provider, scope_key);
                return None;
            }
            Err(reason) => {
                warn!(
                    provider,
                    scope_key,
                    ?reason,
                    "ignoring invalid persisted emote metadata"
                );
                return None;
            }
        }

        let emotes = match serde_json::from_slice::<Vec<Emote>>(&row.payload) {
            Ok(emotes) => emotes,
            Err(err) => {
                warn!(
                    provider,
                    scope_key, "failed to decode persisted emote metadata: {err}"
                );
                return None;
            }
        };

        Some(HydratedEmoteCache {
            cache: EmoteCache::from_emotes(
                scope_key.to_string(),
                provider_name.to_string(),
                emotes,
            ),
            saved_at_unix_secs: row.saved_at_unix_secs,
            loaded_at_unix_secs: now,
        })
    }

    fn save_cache_at(
        &self,
        provider_id: EmoteProviderId,
        scope_key: &str,
        cache: &EmoteCache,
        now: u64,
        provider_settings: &ProviderSettings,
    ) {
        let provider = provider_key(provider_id);
        let payload = match serde_json::to_vec(&cache.emotes()) {
            Ok(payload) => payload,
            Err(err) => {
                error!(
                    provider,
                    scope_key, "failed to encode persisted emote metadata: {err}"
                );
                return;
            }
        };

        self.db
            .save_emote_row(provider, scope_key, SCHEMA_VERSION, now, &payload);
        self.db.prune_expired_if_due(now, provider_settings);
    }
}

impl EmoteMetadataStore for TauriEmoteMetadataStore {
    fn load_cache(
        &self,
        provider_id: EmoteProviderId,
        scope_key: &str,
        provider_name: &str,
        provider_settings: &ProviderSettings,
    ) -> Option<HydratedEmoteCache> {
        self.load_cache_at(
            provider_id,
            scope_key,
            provider_name,
            unix_now(),
            provider_settings,
        )
    }

    fn save_cache(
        &self,
        provider_id: EmoteProviderId,
        scope_key: &str,
        cache: &EmoteCache,
        provider_settings: &ProviderSettings,
    ) {
        self.save_cache_at(provider_id, scope_key, cache, unix_now(), provider_settings);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LoadRejection {
    SchemaVersion,
    #[cfg(test)]
    Provider,
    #[cfg(test)]
    Scope,
    Expired,
}

fn validate_row(
    schema_version: u32,
    scope_key: &str,
    saved_at_unix_secs: u64,
    now_unix_secs: u64,
    provider_settings: &ProviderSettings,
) -> Result<(), LoadRejection> {
    if schema_version != SCHEMA_VERSION {
        return Err(LoadRejection::SchemaVersion);
    }
    if is_expired_channel_scope(
        scope_key,
        saved_at_unix_secs,
        now_unix_secs,
        provider_settings,
    ) {
        return Err(LoadRejection::Expired);
    }
    Ok(())
}

fn provider_key(provider_id: EmoteProviderId) -> &'static str {
    match provider_id {
        EmoteProviderId::Twitch => "twitch",
        EmoteProviderId::Bttv => "bttv",
        EmoteProviderId::Ffz => "ffz",
        EmoteProviderId::Seventv => "seventv",
    }
}

fn is_expired_channel_scope(
    scope_key: &str,
    saved_at_unix_secs: u64,
    now_unix_secs: u64,
    provider_settings: &ProviderSettings,
) -> bool {
    !provider_settings.stale_metadata_fallback
        && provider_settings.metadata_retention_enabled
        && scope_key != GLOBAL_SCOPE_KEY
        && now_unix_secs.saturating_sub(saved_at_unix_secs)
            > provider_settings.metadata_retention_secs
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or_default()
}

#[cfg(test)]
#[derive(Debug, Clone, PartialEq)]
struct StoredEmoteCache {
    schema_version: u32,
    provider: EmoteProviderId,
    scope_key: String,
    saved_at_unix_secs: u64,
    emotes: Vec<Emote>,
}

#[cfg(test)]
impl StoredEmoteCache {
    fn new(
        provider: EmoteProviderId,
        scope_key: String,
        emotes: Vec<Emote>,
        saved_at_unix_secs: u64,
    ) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            provider,
            scope_key,
            saved_at_unix_secs,
            emotes,
        }
    }

    fn validate_for(
        &self,
        provider: EmoteProviderId,
        scope_key: &str,
        now_unix_secs: u64,
        provider_settings: &ProviderSettings,
    ) -> Result<(), LoadRejection> {
        if self.schema_version != SCHEMA_VERSION {
            return Err(LoadRejection::SchemaVersion);
        }
        if self.provider != provider {
            return Err(LoadRejection::Provider);
        }
        if self.scope_key != scope_key {
            return Err(LoadRejection::Scope);
        }
        validate_row(
            self.schema_version,
            &self.scope_key,
            self.saved_at_unix_secs,
            now_unix_secs,
            provider_settings,
        )
    }

    fn into_hydrated(self, provider_name: String, loaded_at_unix_secs: u64) -> HydratedEmoteCache {
        HydratedEmoteCache {
            cache: EmoteCache::from_emotes(self.scope_key, provider_name, self.emotes),
            saved_at_unix_secs: self.saved_at_unix_secs,
            loaded_at_unix_secs,
        }
    }
}

#[cfg(test)]
fn cache_key(provider_id: EmoteProviderId, scope_key: &str) -> String {
    format!(
        "emote_cache:v{SCHEMA_VERSION}:{}:{scope_key}",
        provider_key(provider_id)
    )
}

#[cfg(test)]
pub(crate) struct MemoryEmoteMetadataStore {
    now_unix_secs: Mutex<u64>,
    entries: Mutex<HashMap<String, StoredEmoteCache>>,
}

#[cfg(test)]
impl MemoryEmoteMetadataStore {
    pub(crate) fn new(now_unix_secs: u64) -> Arc<Self> {
        Arc::new(Self {
            now_unix_secs: Mutex::new(now_unix_secs),
            entries: Mutex::new(HashMap::new()),
        })
    }

    pub(crate) fn insert(
        &self,
        provider_id: EmoteProviderId,
        scope_key: &str,
        emotes: Vec<Emote>,
        saved_at_unix_secs: u64,
    ) {
        self.entries.lock().unwrap().insert(
            cache_key(provider_id, scope_key),
            StoredEmoteCache::new(
                provider_id,
                scope_key.to_string(),
                emotes,
                saved_at_unix_secs,
            ),
        );
    }
}

#[cfg(test)]
impl EmoteMetadataStore for MemoryEmoteMetadataStore {
    fn load_cache(
        &self,
        provider_id: EmoteProviderId,
        scope_key: &str,
        provider_name: &str,
        provider_settings: &ProviderSettings,
    ) -> Option<HydratedEmoteCache> {
        let key = cache_key(provider_id, scope_key);
        let now = *self.now_unix_secs.lock().unwrap();
        let payload = self.entries.lock().unwrap().get(&key).cloned()?;
        match payload.validate_for(provider_id, scope_key, now, provider_settings) {
            Ok(()) => Some(payload.into_hydrated(provider_name.to_string(), now)),
            Err(LoadRejection::Expired) => {
                self.entries.lock().unwrap().remove(&key);
                None
            }
            Err(_) => None,
        }
    }

    fn save_cache(
        &self,
        provider_id: EmoteProviderId,
        scope_key: &str,
        cache: &EmoteCache,
        _provider_settings: &ProviderSettings,
    ) {
        let now = *self.now_unix_secs.lock().unwrap();
        self.insert(
            provider_id,
            scope_key,
            cache.emotes().into_iter().map(|e| (*e).clone()).collect(),
            now,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        path::PathBuf,
        sync::atomic::{AtomicUsize, Ordering},
    };

    use crate::{
        cache_db::DEFAULT_PRUNE_INTERVAL_SECS,
        emote::{cache::EmoteCacheTrait, Emote},
    };

    const NOW: u64 = 1_800_000_000;
    static NEXT_TEST_DIR: AtomicUsize = AtomicUsize::new(0);

    struct TempDirGuard(PathBuf);

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn temp_db(name: &str, prune_interval_secs: u64) -> (TempDirGuard, MetadataCacheDb) {
        let id = NEXT_TEST_DIR.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "pepo-emote-persist-test-{name}-{}-{id}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = MetadataCacheDb::open_at(&dir.join("metadata-cache.db"), prune_interval_secs);
        (TempDirGuard(dir), db)
    }

    fn emote(name: &str) -> Emote {
        Emote {
            id: format!("id-{name}"),
            name: name.to_string(),
            provider: "7TV".to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn sqlite_store_round_trips_all_providers_and_special_scopes() {
        let (_dir, db) = temp_db("round-trip", DEFAULT_PRUNE_INTERVAL_SECS);
        let store = TauriEmoteMetadataStore::with_db(db);
        let settings = ProviderSettings::default();

        for (provider_id, provider_name, scope_key, emote_name) in [
            (EmoteProviderId::Twitch, "Twitch", GLOBAL_SCOPE_KEY, "Kappa"),
            (
                EmoteProviderId::Twitch,
                "Twitch",
                "_user_emotes:999",
                "SubEmote",
            ),
            (EmoteProviderId::Bttv, "BTTV", "1234", "CatJam"),
            (EmoteProviderId::Ffz, "FFZ", "1234", "KEKW"),
            (EmoteProviderId::Seventv, "7TV", "1234", "LULW"),
        ] {
            let cache = EmoteCache::from_emotes(
                scope_key.to_string(),
                provider_name.to_string(),
                vec![emote(emote_name)],
            );
            store.save_cache_at(provider_id, scope_key, &cache, NOW, &settings);

            let hydrated = store
                .load_cache_at(provider_id, scope_key, provider_name, NOW + 15, &settings)
                .unwrap();
            assert_eq!(hydrated.count(), 1);
            assert_eq!(hydrated.age_seconds(), 15);
            assert!(hydrated.cache.has_emote(emote_name));
        }
    }

    #[test]
    fn sqlite_store_overwrites_existing_scope_including_empty() {
        let (_dir, db) = temp_db("overwrite", DEFAULT_PRUNE_INTERVAL_SECS);
        let store = TauriEmoteMetadataStore::with_db(db);
        let settings = ProviderSettings::default();

        let populated = EmoteCache::from_emotes("1234".into(), "7TV".into(), vec![emote("LUL")]);
        store.save_cache_at(EmoteProviderId::Seventv, "1234", &populated, NOW, &settings);

        let empty = EmoteCache::from_emotes("1234".into(), "7TV".into(), Vec::new());
        store.save_cache_at(
            EmoteProviderId::Seventv,
            "1234",
            &empty,
            NOW + 10,
            &settings,
        );

        let hydrated = store
            .load_cache_at(EmoteProviderId::Seventv, "1234", "7TV", NOW + 20, &settings)
            .unwrap();
        assert_eq!(hydrated.count(), 0);
        assert_eq!(hydrated.age_seconds(), 10);
    }

    #[test]
    fn sqlite_store_deletes_expired_row_on_load_without_decoding_payload() {
        let (_dir, db) = temp_db("expired-load", DEFAULT_PRUNE_INTERVAL_SECS);
        let retention = ProviderSettings::default().metadata_retention_secs;
        db.save_emote_row("bttv", "1234", SCHEMA_VERSION, NOW, b"corrupt-json-bytes");
        let store = TauriEmoteMetadataStore::with_db(db.clone());

        let loaded = store.load_cache_at(
            EmoteProviderId::Bttv,
            "1234",
            "BTTV",
            NOW + retention + 1,
            &ProviderSettings {
                stale_metadata_fallback: false,
                ..Default::default()
            },
        );
        assert!(loaded.is_none());
        assert!(db.load_emote_row("bttv", "1234").is_none());
    }

    #[test]
    fn sqlite_store_rejects_schema_mismatch_without_deleting_or_decoding() {
        let (_dir, db) = temp_db("schema-mismatch", DEFAULT_PRUNE_INTERVAL_SECS);
        db.save_emote_row(
            "seventv",
            GLOBAL_SCOPE_KEY,
            SCHEMA_VERSION + 1,
            NOW,
            b"not-json",
        );
        let store = TauriEmoteMetadataStore::with_db(db);

        let loaded = store.load_cache_at(
            EmoteProviderId::Seventv,
            GLOBAL_SCOPE_KEY,
            "7TV",
            NOW,
            &ProviderSettings::default(),
        );
        assert!(loaded.is_none());
    }

    #[test]
    fn sqlite_store_prunes_expired_channel_entries_on_save_when_due() {
        let (_dir, db) = temp_db("save-prune", 3600);
        let retention = ProviderSettings::default().metadata_retention_secs;
        db.save_emote_row(
            "bttv",
            "old-channel",
            SCHEMA_VERSION,
            NOW - retention - 1,
            b"invalid-json-never-parsed",
        );
        db.save_emote_row(
            "bttv",
            GLOBAL_SCOPE_KEY,
            SCHEMA_VERSION,
            NOW - retention - 1,
            b"[]",
        );

        let store = TauriEmoteMetadataStore::with_db(db.clone());
        let fresh = EmoteCache::from_emotes("fresh".into(), "BTTV".into(), vec![emote("Pepo")]);
        store.save_cache_at(
            EmoteProviderId::Bttv,
            "fresh",
            &fresh,
            NOW,
            &ProviderSettings {
                stale_metadata_fallback: false,
                ..Default::default()
            },
        );

        assert!(db.load_emote_row("bttv", "old-channel").is_none());
        assert!(db.load_emote_row("bttv", GLOBAL_SCOPE_KEY).is_some());
        assert!(db.load_emote_row("bttv", "fresh").is_some());
    }

    #[test]
    fn channel_metadata_expires_after_retention() {
        let payload = StoredEmoteCache::new(
            EmoteProviderId::Bttv,
            "1234".to_string(),
            vec![emote("LUL")],
            NOW,
        );

        assert_eq!(
            payload.validate_for(
                EmoteProviderId::Bttv,
                "1234",
                NOW + ProviderSettings::default().metadata_retention_secs + 1,
                &ProviderSettings {
                    stale_metadata_fallback: false,
                    ..Default::default()
                },
            ),
            Err(LoadRejection::Expired)
        );
    }

    #[test]
    fn global_metadata_does_not_expire() {
        let payload = StoredEmoteCache::new(
            EmoteProviderId::Ffz,
            GLOBAL_SCOPE_KEY.to_string(),
            vec![emote("LUL")],
            NOW,
        );

        payload
            .validate_for(
                EmoteProviderId::Ffz,
                GLOBAL_SCOPE_KEY,
                NOW + ProviderSettings::default().metadata_retention_secs + 1,
                &ProviderSettings::default(),
            )
            .unwrap();
    }

    #[test]
    fn schema_mismatch_is_rejected() {
        let mut payload = StoredEmoteCache::new(
            EmoteProviderId::Seventv,
            GLOBAL_SCOPE_KEY.to_string(),
            vec![emote("LUL")],
            NOW,
        );
        payload.schema_version = SCHEMA_VERSION + 1;

        assert_eq!(
            payload.validate_for(
                EmoteProviderId::Seventv,
                GLOBAL_SCOPE_KEY,
                NOW,
                &ProviderSettings::default(),
            ),
            Err(LoadRejection::SchemaVersion)
        );
    }
}

#[cfg(test)]
mod slow_network_retention_tests {
    use super::*;
    #[test]
    fn retained_metadata_survives_expiry_during_network_failure() {
        assert!(!is_expired_channel_scope(
            "channel",
            1,
            4_000_000_000,
            &ProviderSettings::default()
        ));
        assert!(is_expired_channel_scope(
            "channel",
            1,
            4_000_000_000,
            &ProviderSettings {
                stale_metadata_fallback: false,
                ..Default::default()
            }
        ));
    }
}
