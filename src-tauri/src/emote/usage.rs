use std::{
    collections::{HashMap, HashSet},
    io::ErrorKind,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, Runtime};
use tauri_plugin_store::StoreExt;
use tracing::{error, warn};

use crate::{chat::ProviderId, emote::cache::EmoteCacheTrait};

pub const STORE_FILE: &str = "emote-usage.json";
const SCHEMA_VERSION: u32 = 1;

pub(crate) type SharedEmoteUsageStore = Arc<dyn EmoteUsageStore>;

pub(crate) trait EmoteUsageStore: Send + Sync {
    fn load(&self, account_key: &str) -> AccountEmoteUsage;
    fn save(&self, account_key: &str, data: &AccountEmoteUsage) -> Result<(), String>;
    fn delete(&self, account_key: &str) -> Result<(), String>;
    fn clear_all(&self) -> Result<(), String>;
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct EmoteUsageEntry {
    pub count: u64,
    pub last_used_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AccountEmoteUsage {
    pub schema_version: u32,
    #[serde(default)]
    pub global: HashMap<String, EmoteUsageEntry>,
    #[serde(default)]
    pub channels: HashMap<String, HashMap<String, EmoteUsageEntry>>,
}

impl Default for AccountEmoteUsage {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            global: HashMap::new(),
            channels: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChannelEmoteUsage {
    pub channel: HashMap<String, EmoteUsageEntry>,
    pub global: HashMap<String, EmoteUsageEntry>,
}

impl ChannelEmoteUsage {
    /// Returns `(channel_count, global_count, channel_last_used_ms, global_last_used_ms)`.
    pub fn score_for(&self, name: &str) -> (u64, u64, u64, u64) {
        let ch = self.channel.get(name).copied().unwrap_or_default();
        let gl = self.global.get(name).copied().unwrap_or_default();
        (
            ch.count,
            gl.count,
            ch.last_used_unix_ms,
            gl.last_used_unix_ms,
        )
    }
}

#[derive(Clone)]
pub struct EmoteUsageTracker {
    accounts: Arc<Mutex<HashMap<String, AccountEmoteUsage>>>,
    store: SharedEmoteUsageStore,
}

impl EmoteUsageTracker {
    pub(crate) fn new(store: SharedEmoteUsageStore) -> Self {
        Self {
            accounts: Arc::new(Mutex::new(HashMap::new())),
            store,
        }
    }

    pub fn for_app<R: Runtime>(app: AppHandle<R>) -> Self {
        Self::new(Arc::new(TauriEmoteUsageStore::new(app)))
    }

    #[cfg(test)]
    pub(crate) fn in_memory() -> Self {
        Self::new(MemoryEmoteUsageStore::new())
    }

    pub fn account_key(provider: ProviderId, user_id: &str) -> String {
        format!("{}:{user_id}", provider.as_str())
    }

    /// Extracts distinct emote names matching whitespace-delimited tokens in `message`.
    pub fn extract_message_emotes(message: &str, cache: &dyn EmoteCacheTrait) -> Vec<String> {
        let mut seen = HashSet::new();
        let mut matched = Vec::new();
        for token in message.split_whitespace() {
            if let Some(emote) = cache.get_emote(token.to_owned()) {
                if seen.insert(emote.name.clone()) {
                    matched.push(emote.name);
                }
            }
        }
        matched
    }

    pub fn record_message_emotes(
        &self,
        account_key: &str,
        broadcaster_id: &str,
        emote_names: &[String],
    ) {
        self.record_message_emotes_at(account_key, broadcaster_id, emote_names, unix_now_ms());
    }

    pub fn record_message_emotes_at(
        &self,
        account_key: &str,
        broadcaster_id: &str,
        emote_names: &[String],
        now_ms: u64,
    ) {
        if account_key.is_empty() || emote_names.is_empty() {
            return;
        }

        let mut unique = HashSet::new();
        let names: Vec<&str> = emote_names
            .iter()
            .filter(|name| !name.is_empty() && unique.insert(name.as_str()))
            .map(String::as_str)
            .collect();
        if names.is_empty() {
            return;
        }

        let snapshot = {
            let mut accounts = self.accounts.lock().unwrap();
            let account = accounts
                .entry(account_key.to_owned())
                .or_insert_with(|| self.store.load(account_key));
            for name in names {
                let global_entry = account.global.entry(name.to_owned()).or_default();
                global_entry.count = global_entry.count.saturating_add(1);
                global_entry.last_used_unix_ms = global_entry.last_used_unix_ms.max(now_ms);

                if !broadcaster_id.is_empty() {
                    let channel_entry = account
                        .channels
                        .entry(broadcaster_id.to_owned())
                        .or_default()
                        .entry(name.to_owned())
                        .or_default();
                    channel_entry.count = channel_entry.count.saturating_add(1);
                    channel_entry.last_used_unix_ms = channel_entry.last_used_unix_ms.max(now_ms);
                }
            }
            account.clone()
        };

        if let Err(err) = self.store.save(account_key, &snapshot) {
            error!(account_key, error = %err, "failed to save emote usage data");
        }
    }

    pub fn channel_usage(&self, account_key: &str, broadcaster_id: &str) -> ChannelEmoteUsage {
        if account_key.is_empty() {
            return ChannelEmoteUsage::default();
        }
        let mut accounts = self.accounts.lock().unwrap();
        let account = accounts
            .entry(account_key.to_owned())
            .or_insert_with(|| self.store.load(account_key));
        ChannelEmoteUsage {
            channel: account
                .channels
                .get(broadcaster_id)
                .cloned()
                .unwrap_or_default(),
            global: account.global.clone(),
        }
    }

    pub fn reset_account(&self, account_key: &str) -> Result<(), String> {
        if account_key.is_empty() {
            return Err("Sign in to reset emote usage history.".to_owned());
        }
        self.accounts.lock().unwrap().remove(account_key);
        self.store.delete(account_key)
    }

    pub fn clear_all(&self) -> Result<(), String> {
        self.accounts.lock().unwrap().clear();
        self.store.clear_all()
    }
}

pub(crate) struct TauriEmoteUsageStore<R: Runtime = tauri::Wry> {
    app: AppHandle<R>,
    store_path: PathBuf,
}

impl<R: Runtime> TauriEmoteUsageStore<R> {
    pub fn new(app: AppHandle<R>) -> Self {
        Self {
            app,
            store_path: PathBuf::from(STORE_FILE),
        }
    }

    #[cfg(test)]
    pub fn with_path(app: AppHandle<R>, store_path: PathBuf) -> Self {
        Self { app, store_path }
    }

    fn resolved_path(&self) -> Option<PathBuf> {
        if self.store_path.is_absolute() {
            Some(self.store_path.clone())
        } else {
            self.app
                .path()
                .app_data_dir()
                .ok()
                .map(|dir| dir.join(&self.store_path))
        }
    }

    fn has_persisted_store(&self) -> bool {
        self.app.get_store(&self.store_path).is_some()
            || self.resolved_path().is_some_and(|path| path.exists())
    }

    fn remove_store_file(&self) -> Result<(), String> {
        if let Some(store) = self.app.get_store(&self.store_path) {
            store.clear();
            store.close_resource();
        }
        if let Some(path) = self.resolved_path() {
            match std::fs::remove_file(&path) {
                Ok(()) => {}
                Err(err) if err.kind() == ErrorKind::NotFound => {}
                Err(err) => {
                    return Err(format!("failed to remove emote usage store file: {err}"));
                }
            }
        }
        Ok(())
    }
}

impl<R: Runtime> EmoteUsageStore for TauriEmoteUsageStore<R> {
    fn load(&self, account_key: &str) -> AccountEmoteUsage {
        if !self.has_persisted_store() {
            return AccountEmoteUsage::default();
        }
        let key = usage_key(account_key);
        let store = match self.app.store(&self.store_path) {
            Ok(store) => store,
            Err(err) => {
                error!(%key, "failed to open emote usage store: {err}");
                return AccountEmoteUsage::default();
            }
        };
        let Some(value) = store.get(&key) else {
            return AccountEmoteUsage::default();
        };
        match serde_json::from_value::<AccountEmoteUsage>(value) {
            Ok(data) if data.schema_version == SCHEMA_VERSION => data,
            Ok(data) => {
                warn!(
                    %key,
                    schema_version = data.schema_version,
                    "ignoring emote usage data with unsupported schema version"
                );
                AccountEmoteUsage::default()
            }
            Err(err) => {
                warn!(%key, "failed to decode persisted emote usage data: {err}");
                AccountEmoteUsage::default()
            }
        }
    }

    fn save(&self, account_key: &str, data: &AccountEmoteUsage) -> Result<(), String> {
        let key = usage_key(account_key);
        let store = self
            .app
            .store(&self.store_path)
            .map_err(|err| format!("failed to open emote usage store: {err}"))?;
        store.set(&key, serde_json::json!(data));
        store
            .save()
            .map_err(|err| format!("failed to save emote usage store: {err}"))
    }

    fn delete(&self, account_key: &str) -> Result<(), String> {
        if !self.has_persisted_store() {
            return Ok(());
        }
        let key = usage_key(account_key);
        let store = self
            .app
            .store(&self.store_path)
            .map_err(|err| format!("failed to open emote usage store: {err}"))?;
        store.delete(&key);
        if store.is_empty() {
            drop(store);
            self.remove_store_file()
        } else {
            store
                .save()
                .map_err(|err| format!("failed to save emote usage store after delete: {err}"))
        }
    }

    fn clear_all(&self) -> Result<(), String> {
        self.remove_store_file()
    }
}

fn usage_key(account_key: &str) -> String {
    format!("emote_usage:v{SCHEMA_VERSION}:{account_key}")
}

fn unix_now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or_default()
}

#[cfg(test)]
pub(crate) struct MemoryEmoteUsageStore {
    entries: Mutex<HashMap<String, AccountEmoteUsage>>,
}

#[cfg(test)]
impl MemoryEmoteUsageStore {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            entries: Mutex::new(HashMap::new()),
        })
    }
}

#[cfg(test)]
impl EmoteUsageStore for MemoryEmoteUsageStore {
    fn load(&self, account_key: &str) -> AccountEmoteUsage {
        self.entries
            .lock()
            .unwrap()
            .get(&usage_key(account_key))
            .cloned()
            .unwrap_or_default()
    }

    fn save(&self, account_key: &str, data: &AccountEmoteUsage) -> Result<(), String> {
        self.entries
            .lock()
            .unwrap()
            .insert(usage_key(account_key), data.clone());
        Ok(())
    }

    fn delete(&self, account_key: &str) -> Result<(), String> {
        self.entries.lock().unwrap().remove(&usage_key(account_key));
        Ok(())
    }

    fn clear_all(&self) -> Result<(), String> {
        self.entries.lock().unwrap().clear();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emote::{cache::EmoteCache, Emote};

    fn emote(name: &str) -> Emote {
        Emote {
            id: format!("id-{name}"),
            name: name.to_owned(),
            provider: "Twitch".to_owned(),
            ..Default::default()
        }
    }

    fn temp_usage_store_path(name: &str) -> PathBuf {
        let unique = format!(
            "pepo-emote-usage-{name}-{}-{}",
            std::process::id(),
            unix_now_ms()
        );
        let dir = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&dir).expect("create temp usage dir");
        dir.join(STORE_FILE)
    }

    #[test]
    fn extract_message_emotes_dedupes_and_handles_punctuation_and_mentions() {
        let cache = EmoteCache::new("c1".into(), "Twitch".into());
        for name in ["LUL", "Kappa", ":)", "D:", "pepe_hands", "cat-jam"] {
            cache.set_emote(name.into(), emote(name));
        }

        let extracted = EmoteUsageTracker::extract_message_emotes(
            "LUL LUL @Kappa Kappa :) D: pepe_hands cat-jam LUL! unknown",
            &cache,
        );
        assert_eq!(
            extracted,
            vec!["LUL", "Kappa", ":)", "D:", "pepe_hands", "cat-jam"]
        );
    }

    #[test]
    fn record_persists_per_account_and_channel_and_survives_reload() {
        let store = MemoryEmoteUsageStore::new();
        let tracker = EmoteUsageTracker::new(store.clone());
        let alice = EmoteUsageTracker::account_key(ProviderId::TWITCH, "alice");
        let bob = EmoteUsageTracker::account_key(ProviderId::TWITCH, "bob");

        tracker.record_message_emotes_at(&alice, "chan-a", &["LUL".into(), "LUL".into()], 1_000);
        tracker.record_message_emotes_at(&alice, "chan-b", &["LUL".into(), "Kappa".into()], 2_000);
        tracker.record_message_emotes_at(&bob, "chan-a", &["KEKW".into()], 3_000);

        let reloaded = EmoteUsageTracker::new(store);
        let alice_a = reloaded.channel_usage(&alice, "chan-a");
        assert_eq!(alice_a.score_for("LUL"), (1, 2, 1_000, 2_000));
        assert_eq!(alice_a.score_for("Kappa"), (0, 1, 0, 2_000));
        assert_eq!(alice_a.score_for("KEKW"), (0, 0, 0, 0));

        let bob_a = reloaded.channel_usage(&bob, "chan-a");
        assert_eq!(bob_a.score_for("KEKW"), (1, 1, 3_000, 3_000));
        assert_eq!(bob_a.score_for("LUL"), (0, 0, 0, 0));
    }

    #[test]
    fn reset_account_only_clears_target_account() {
        let store = MemoryEmoteUsageStore::new();
        let tracker = EmoteUsageTracker::new(store.clone());
        let alice = EmoteUsageTracker::account_key(ProviderId::TWITCH, "alice");
        let bob = EmoteUsageTracker::account_key(ProviderId::TWITCH, "bob");

        tracker.record_message_emotes_at(&alice, "chan-a", &["LUL".into()], 1_000);
        tracker.record_message_emotes_at(&bob, "chan-a", &["KEKW".into()], 2_000);

        tracker.reset_account(&alice).unwrap();
        assert_eq!(
            tracker.channel_usage(&alice, "chan-a").score_for("LUL"),
            (0, 0, 0, 0)
        );
        assert_eq!(
            tracker.channel_usage(&bob, "chan-a").score_for("KEKW"),
            (1, 1, 2_000, 2_000)
        );

        let reloaded = EmoteUsageTracker::new(store);
        assert_eq!(
            reloaded.channel_usage(&alice, "chan-a").score_for("LUL"),
            (0, 0, 0, 0)
        );
        assert_eq!(
            reloaded.channel_usage(&bob, "chan-a").score_for("KEKW"),
            (1, 1, 2_000, 2_000)
        );
    }

    #[test]
    fn tauri_store_persists_resets_and_clears_disk_file_cleanly() {
        let store_path = temp_usage_store_path("disk-roundtrip");
        let app = tauri::test::mock_builder()
            .plugin(tauri_plugin_store::Builder::new().build())
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .expect("build mock tauri app");

        let store = Arc::new(TauriEmoteUsageStore::with_path(
            app.handle().clone(),
            store_path.clone(),
        ));
        let tracker = EmoteUsageTracker::new(store.clone());
        let alice = EmoteUsageTracker::account_key(ProviderId::TWITCH, "alice");

        // Reading when no usage has been recorded must not create the file on disk.
        assert_eq!(
            tracker.channel_usage(&alice, "chan-a").score_for("LUL"),
            (0, 0, 0, 0)
        );
        assert!(!store_path.exists());

        // Recording creates and persists the file on disk.
        tracker.record_message_emotes_at(&alice, "chan-a", &["LUL".into()], 10_000);
        assert!(store_path.exists());

        // Simulate app restart with a fresh tracker pointing at the same disk path.
        let restarted = EmoteUsageTracker::new(Arc::new(TauriEmoteUsageStore::with_path(
            app.handle().clone(),
            store_path.clone(),
        )));
        assert_eq!(
            restarted.channel_usage(&alice, "chan-a").score_for("LUL"),
            (1, 1, 10_000, 10_000)
        );

        // Clearing all (as when disabling tracking) removes the disk file cleanly.
        restarted.clear_all().unwrap();
        assert!(!store_path.exists());
        assert_eq!(
            restarted.channel_usage(&alice, "chan-a").score_for("LUL"),
            (0, 0, 0, 0)
        );

        // Re-enabling and recording recreates the store cleanly.
        restarted.record_message_emotes_at(&alice, "chan-a", &["Kappa".into()], 20_000);
        assert!(store_path.exists());
        assert_eq!(
            restarted.channel_usage(&alice, "chan-a").score_for("Kappa"),
            (1, 1, 20_000, 20_000)
        );

        // Resetting the sole account also removes the now-empty file.
        restarted.reset_account(&alice).unwrap();
        assert!(!store_path.exists());

        let _ = std::fs::remove_dir_all(store_path.parent().unwrap());
    }
}
