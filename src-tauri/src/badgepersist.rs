#[cfg(test)]
use std::{collections::HashMap, sync::Mutex};
use std::{
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use tauri::AppHandle;
use tracing::{debug, error, warn};

use crate::{
    badgemanager::BadgeSet, cache_db::MetadataCacheDb, emote::providers::GLOBAL_SCOPE_KEY,
    types::ProviderSettings,
};

const SCHEMA_VERSION: u32 = 1;

pub(crate) type SharedBadgeMetadataStore = Arc<dyn BadgeMetadataStore>;

pub(crate) trait BadgeMetadataStore: Send + Sync {
    fn load_scope(
        &self,
        scope_key: &str,
        provider_settings: &ProviderSettings,
    ) -> Option<HydratedBadgeScope>;

    fn save_scope(
        &self,
        scope_key: &str,
        badge_sets: Vec<BadgeSet>,
        provider_settings: &ProviderSettings,
    );
}

pub(crate) struct HydratedBadgeScope {
    pub badge_sets: Vec<BadgeSet>,
    pub saved_at_unix_secs: u64,
    pub loaded_at_unix_secs: u64,
}

impl HydratedBadgeScope {
    pub fn count(&self) -> usize {
        self.badge_sets.len()
    }

    pub fn age_seconds(&self) -> u64 {
        self.loaded_at_unix_secs
            .saturating_sub(self.saved_at_unix_secs)
    }
}

#[derive(Clone)]
pub(crate) struct TauriBadgeMetadataStore {
    db: MetadataCacheDb,
}

impl TauriBadgeMetadataStore {
    pub fn new(app: AppHandle) -> Self {
        Self {
            db: MetadataCacheDb::from_app(&app),
        }
    }

    #[cfg(test)]
    pub(crate) fn with_db(db: MetadataCacheDb) -> Self {
        Self { db }
    }

    fn load_scope_at(
        &self,
        scope_key: &str,
        now: u64,
        provider_settings: &ProviderSettings,
    ) -> Option<HydratedBadgeScope> {
        let row = self.db.load_badge_row(scope_key)?;
        match validate_row(
            row.schema_version,
            scope_key,
            row.saved_at_unix_secs,
            now,
            provider_settings,
        ) {
            Ok(()) => {}
            Err(LoadRejection::Expired) => {
                debug!(scope_key, "deleting expired persisted badge metadata");
                self.db.delete_badge_row(scope_key);
                return None;
            }
            Err(reason) => {
                warn!(
                    scope_key,
                    ?reason,
                    "ignoring invalid persisted badge metadata"
                );
                return None;
            }
        }

        let badge_sets = match serde_json::from_slice::<Vec<BadgeSet>>(&row.payload) {
            Ok(badge_sets) => badge_sets,
            Err(err) => {
                warn!(
                    scope_key,
                    "failed to decode persisted badge metadata: {err}"
                );
                return None;
            }
        };

        Some(HydratedBadgeScope {
            badge_sets,
            saved_at_unix_secs: row.saved_at_unix_secs,
            loaded_at_unix_secs: now,
        })
    }

    fn save_scope_at(
        &self,
        scope_key: &str,
        badge_sets: Vec<BadgeSet>,
        now: u64,
        provider_settings: &ProviderSettings,
    ) {
        let payload = match serde_json::to_vec(&badge_sets) {
            Ok(payload) => payload,
            Err(err) => {
                error!(
                    scope_key,
                    "failed to encode persisted badge metadata: {err}"
                );
                return;
            }
        };

        self.db
            .save_badge_row(scope_key, SCHEMA_VERSION, now, &payload);
        self.db.prune_expired_if_due(now, provider_settings);
    }
}

impl BadgeMetadataStore for TauriBadgeMetadataStore {
    fn load_scope(
        &self,
        scope_key: &str,
        provider_settings: &ProviderSettings,
    ) -> Option<HydratedBadgeScope> {
        self.load_scope_at(scope_key, unix_now(), provider_settings)
    }

    fn save_scope(
        &self,
        scope_key: &str,
        badge_sets: Vec<BadgeSet>,
        provider_settings: &ProviderSettings,
    ) {
        self.save_scope_at(scope_key, badge_sets, unix_now(), provider_settings);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LoadRejection {
    SchemaVersion,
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
struct StoredBadgeScope {
    schema_version: u32,
    scope_key: String,
    saved_at_unix_secs: u64,
    badge_sets: Vec<BadgeSet>,
}

#[cfg(test)]
impl StoredBadgeScope {
    fn new(scope_key: String, badge_sets: Vec<BadgeSet>, saved_at_unix_secs: u64) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            scope_key,
            saved_at_unix_secs,
            badge_sets,
        }
    }

    fn validate_for(
        &self,
        scope_key: &str,
        now_unix_secs: u64,
        provider_settings: &ProviderSettings,
    ) -> Result<(), LoadRejection> {
        if self.schema_version != SCHEMA_VERSION {
            return Err(LoadRejection::SchemaVersion);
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

    fn into_hydrated(self, loaded_at_unix_secs: u64) -> HydratedBadgeScope {
        HydratedBadgeScope {
            badge_sets: self.badge_sets,
            saved_at_unix_secs: self.saved_at_unix_secs,
            loaded_at_unix_secs,
        }
    }
}

#[cfg(test)]
fn cache_key(scope_key: &str) -> String {
    format!("badge_cache:v{SCHEMA_VERSION}:{scope_key}")
}

#[cfg(test)]
pub(crate) struct MemoryBadgeMetadataStore {
    now_unix_secs: Mutex<u64>,
    entries: Mutex<HashMap<String, StoredBadgeScope>>,
}

#[cfg(test)]
impl MemoryBadgeMetadataStore {
    pub(crate) fn new(now_unix_secs: u64) -> Arc<Self> {
        Arc::new(Self {
            now_unix_secs: Mutex::new(now_unix_secs),
            entries: Mutex::new(HashMap::new()),
        })
    }

    pub(crate) fn insert(
        &self,
        scope_key: &str,
        badge_sets: Vec<BadgeSet>,
        saved_at_unix_secs: u64,
    ) {
        self.entries.lock().unwrap().insert(
            cache_key(scope_key),
            StoredBadgeScope::new(scope_key.to_string(), badge_sets, saved_at_unix_secs),
        );
    }

    pub(crate) fn has_scope(&self, scope_key: &str) -> bool {
        self.entries
            .lock()
            .unwrap()
            .contains_key(&cache_key(scope_key))
    }
}

#[cfg(test)]
impl BadgeMetadataStore for MemoryBadgeMetadataStore {
    fn load_scope(
        &self,
        scope_key: &str,
        provider_settings: &ProviderSettings,
    ) -> Option<HydratedBadgeScope> {
        let key = cache_key(scope_key);
        let now = *self.now_unix_secs.lock().unwrap();
        let payload = self.entries.lock().unwrap().get(&key).cloned()?;
        match payload.validate_for(scope_key, now, provider_settings) {
            Ok(()) => Some(payload.into_hydrated(now)),
            Err(LoadRejection::Expired) => {
                self.entries.lock().unwrap().remove(&key);
                None
            }
            Err(_) => None,
        }
    }

    fn save_scope(
        &self,
        scope_key: &str,
        badge_sets: Vec<BadgeSet>,
        provider_settings: &ProviderSettings,
    ) {
        let now = *self.now_unix_secs.lock().unwrap();
        self.insert(scope_key, badge_sets, now);

        let keys = self
            .entries
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(key, payload)| {
                is_expired_channel_scope(
                    &payload.scope_key,
                    payload.saved_at_unix_secs,
                    now,
                    provider_settings,
                )
                .then_some(key.clone())
            })
            .collect::<Vec<_>>();

        let mut entries = self.entries.lock().unwrap();
        for key in keys {
            entries.remove(&key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        path::PathBuf,
        sync::atomic::{AtomicUsize, Ordering},
    };

    use crate::{badgemanager::Badge, cache_db::DEFAULT_PRUNE_INTERVAL_SECS};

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
            "pepo-badge-persist-test-{name}-{}-{id}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = MetadataCacheDb::open_at(&dir.join("metadata-cache.db"), prune_interval_secs);
        (TempDirGuard(dir), db)
    }

    fn badge_set(set_id: &str, version_id: &str) -> BadgeSet {
        BadgeSet {
            set_id: set_id.to_string(),
            versions: vec![Arc::new(Badge {
                set_id: set_id.to_string(),
                id: version_id.to_string(),
                image_url_4x: format!("https://example.com/{set_id}-{version_id}.png"),
                title: set_id.to_string(),
                ..Default::default()
            })],
        }
    }

    #[test]
    fn sqlite_store_round_trips_global_and_channel_scopes() {
        let (_dir, db) = temp_db("round-trip", DEFAULT_PRUNE_INTERVAL_SECS);
        let store = TauriBadgeMetadataStore::with_db(db);
        let settings = ProviderSettings::default();

        let global_sets = vec![badge_set("moderator", "1")];
        let channel_sets = vec![badge_set("subscriber", "12")];
        store.save_scope_at(GLOBAL_SCOPE_KEY, global_sets.clone(), NOW, &settings);
        store.save_scope_at("1234", channel_sets.clone(), NOW, &settings);

        let loaded_global = store
            .load_scope_at(GLOBAL_SCOPE_KEY, NOW + 30, &settings)
            .unwrap();
        assert_eq!(loaded_global.badge_sets, global_sets);
        assert_eq!(loaded_global.age_seconds(), 30);

        let loaded_channel = store.load_scope_at("1234", NOW + 45, &settings).unwrap();
        assert_eq!(loaded_channel.badge_sets, channel_sets);
        assert_eq!(loaded_channel.age_seconds(), 45);
    }

    #[test]
    fn sqlite_store_overwrites_scope_with_empty_badge_sets() {
        let (_dir, db) = temp_db("overwrite", DEFAULT_PRUNE_INTERVAL_SECS);
        let store = TauriBadgeMetadataStore::with_db(db);
        let settings = ProviderSettings::default();

        store.save_scope_at("1234", vec![badge_set("subscriber", "12")], NOW, &settings);
        store.save_scope_at("1234", Vec::new(), NOW + 5, &settings);

        let loaded = store.load_scope_at("1234", NOW + 15, &settings).unwrap();
        assert_eq!(loaded.count(), 0);
        assert_eq!(loaded.age_seconds(), 10);
    }

    #[test]
    fn sqlite_store_deletes_expired_row_on_load_without_decoding_payload() {
        let (_dir, db) = temp_db("expired-load", DEFAULT_PRUNE_INTERVAL_SECS);
        let retention = ProviderSettings::default().metadata_retention_secs;
        db.save_badge_row("1234", SCHEMA_VERSION, NOW, b"corrupt-json-bytes");
        let store = TauriBadgeMetadataStore::with_db(db.clone());

        let loaded = store.load_scope_at(
            "1234",
            NOW + retention + 1,
            &ProviderSettings {
                stale_metadata_fallback: false,
                ..Default::default()
            },
        );
        assert!(loaded.is_none());
        assert!(db.load_badge_row("1234").is_none());
    }

    #[test]
    fn sqlite_store_rejects_schema_mismatch_without_decoding_payload() {
        let (_dir, db) = temp_db("schema-mismatch", DEFAULT_PRUNE_INTERVAL_SECS);
        db.save_badge_row(GLOBAL_SCOPE_KEY, SCHEMA_VERSION + 1, NOW, b"not-json");
        let store = TauriBadgeMetadataStore::with_db(db);

        assert!(store
            .load_scope_at(GLOBAL_SCOPE_KEY, NOW, &ProviderSettings::default())
            .is_none());
    }

    #[test]
    fn sqlite_store_prunes_expired_channel_entries_on_save_when_due() {
        let (_dir, db) = temp_db("save-prune", 3600);
        let retention = ProviderSettings::default().metadata_retention_secs;
        db.save_badge_row(
            "old-channel",
            SCHEMA_VERSION,
            NOW - retention - 1,
            b"invalid-json-never-parsed",
        );
        db.save_badge_row(GLOBAL_SCOPE_KEY, SCHEMA_VERSION, NOW - retention - 1, b"[]");

        let store = TauriBadgeMetadataStore::with_db(db.clone());
        store.save_scope_at(
            "fresh-channel",
            vec![badge_set("subscriber", "24")],
            NOW,
            &ProviderSettings {
                stale_metadata_fallback: false,
                ..Default::default()
            },
        );

        assert!(db.load_badge_row("old-channel").is_none());
        assert!(db.load_badge_row(GLOBAL_SCOPE_KEY).is_some());
        assert!(db.load_badge_row("fresh-channel").is_some());
    }

    #[test]
    fn channel_metadata_expires_after_retention() {
        let payload =
            StoredBadgeScope::new("1234".to_string(), vec![badge_set("subscriber", "12")], NOW);

        assert_eq!(
            payload.validate_for(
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
    fn channel_metadata_does_not_expire_when_retention_is_disabled() {
        let payload =
            StoredBadgeScope::new("1234".to_string(), vec![badge_set("subscriber", "12")], NOW);
        let settings = ProviderSettings {
            metadata_retention_enabled: false,
            ..Default::default()
        };

        payload
            .validate_for(
                "1234",
                NOW + ProviderSettings::default().metadata_retention_secs + 1,
                &settings,
            )
            .unwrap();
    }

    #[test]
    fn global_metadata_does_not_expire() {
        let payload = StoredBadgeScope::new(
            GLOBAL_SCOPE_KEY.to_string(),
            vec![badge_set("subscriber", "12")],
            NOW,
        );

        payload
            .validate_for(
                GLOBAL_SCOPE_KEY,
                NOW + ProviderSettings::default().metadata_retention_secs + 1,
                &ProviderSettings::default(),
            )
            .unwrap();
    }

    #[test]
    fn schema_mismatch_is_rejected() {
        let mut payload = StoredBadgeScope::new(
            GLOBAL_SCOPE_KEY.to_string(),
            vec![badge_set("subscriber", "12")],
            NOW,
        );
        payload.schema_version = SCHEMA_VERSION + 1;

        assert_eq!(
            payload.validate_for(GLOBAL_SCOPE_KEY, NOW, &ProviderSettings::default()),
            Err(LoadRejection::SchemaVersion)
        );
    }

    #[test]
    fn memory_store_prunes_expired_channel_entries_on_save() {
        let persistence = MemoryBadgeMetadataStore::new(NOW);
        persistence.insert(
            "old-channel",
            vec![badge_set("subscriber", "12")],
            NOW - ProviderSettings::default().metadata_retention_secs - 1,
        );
        persistence.insert(GLOBAL_SCOPE_KEY, vec![badge_set("global", "1")], NOW);

        persistence.save_scope(
            "fresh-channel",
            vec![badge_set("subscriber", "24")],
            &ProviderSettings {
                stale_metadata_fallback: false,
                ..Default::default()
            },
        );

        assert!(!persistence.has_scope("old-channel"));
        assert!(persistence.has_scope(GLOBAL_SCOPE_KEY));
        assert!(persistence.has_scope("fresh-channel"));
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
