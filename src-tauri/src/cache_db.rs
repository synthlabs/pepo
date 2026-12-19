use std::{
    ffi::OsString,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{SystemTime, UNIX_EPOCH},
};

use rusqlite::{params, Connection, ErrorCode, OptionalExtension};
use tauri::{AppHandle, Manager, Runtime};
use tracing::{debug, error, info, warn};

use crate::{emote::providers::GLOBAL_SCOPE_KEY, types::ProviderSettings};

pub(crate) const DEFAULT_PRUNE_INTERVAL_SECS: u64 = 60 * 60;
const DB_FILE: &str = "metadata-cache.db";
const LEGACY_CACHE_FILES: &[&str] = &["emote-cache.json", "badge-cache.json"];
const NEVER_PRUNED: u64 = u64::MAX;

const INIT_SQL: &str = r#"
PRAGMA auto_vacuum = INCREMENTAL;
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA busy_timeout = 5000;
PRAGMA cache_size = -1024;
PRAGMA mmap_size = 0;
PRAGMA temp_store = FILE;

CREATE TABLE IF NOT EXISTS emote_cache (
    provider TEXT NOT NULL,
    scope_key TEXT NOT NULL,
    schema_version INTEGER NOT NULL,
    saved_at_unix_secs INTEGER NOT NULL,
    payload BLOB NOT NULL,
    PRIMARY KEY (provider, scope_key)
);

CREATE INDEX IF NOT EXISTS idx_emote_cache_provider_saved_at
    ON emote_cache (provider, saved_at_unix_secs);

CREATE TABLE IF NOT EXISTS badge_cache (
    scope_key TEXT NOT NULL PRIMARY KEY,
    schema_version INTEGER NOT NULL,
    saved_at_unix_secs INTEGER NOT NULL,
    payload BLOB NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_badge_cache_saved_at
    ON badge_cache (saved_at_unix_secs);

PRAGMA user_version = 1;
"#;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StoredCacheRow {
    pub schema_version: u32,
    pub saved_at_unix_secs: u64,
    pub payload: Vec<u8>,
}

#[derive(Clone)]
pub(crate) struct MetadataCacheDb {
    inner: Arc<CacheDbInner>,
}

struct CacheDbInner {
    conn: Option<Mutex<Connection>>,
    last_prune_unix_secs: AtomicU64,
    prune_interval_secs: u64,
}

impl MetadataCacheDb {
    pub(crate) fn open_for_app<R: Runtime>(
        app: &AppHandle<R>,
        provider_settings: &ProviderSettings,
    ) -> Self {
        match app.path().app_data_dir() {
            Ok(data_dir) => cleanup_legacy_cache_files(&data_dir),
            Err(err) => {
                warn!("failed to resolve app data dir for legacy cache cleanup: {err}");
            }
        }

        let db = match app.path().app_cache_dir() {
            Ok(cache_dir) => Self::open_at(&cache_dir.join(DB_FILE), DEFAULT_PRUNE_INTERVAL_SECS),
            Err(err) => {
                error!("failed to resolve app cache dir for metadata cache db: {err}");
                Self::unavailable(DEFAULT_PRUNE_INTERVAL_SECS)
            }
        };

        db.prune_expired_if_due(unix_now(), provider_settings);
        db
    }

    pub(crate) fn from_app<R: Runtime>(app: &AppHandle<R>) -> Self {
        if let Some(db) = app.try_state::<MetadataCacheDb>() {
            return db.inner().clone();
        }
        warn!("metadata cache db was not registered in app state; persistence disabled");
        Self::unavailable(DEFAULT_PRUNE_INTERVAL_SECS)
    }

    pub(crate) fn open_at(path: &Path, prune_interval_secs: u64) -> Self {
        if let Some(parent) = path.parent() {
            if let Err(err) = std::fs::create_dir_all(parent) {
                error!(
                    path = %path.display(),
                    "failed to create metadata cache directory: {err}"
                );
                return Self::unavailable(prune_interval_secs);
            }
        }

        let conn = match open_and_init(path) {
            Ok(conn) => Some(Mutex::new(conn)),
            Err(err) if is_corrupt_db_error(&err) => {
                warn!(
                    path = %path.display(),
                    "metadata cache db is corrupt ({err}); recreating cleanly"
                );
                remove_db_files(path);
                match open_and_init(path) {
                    Ok(conn) => Some(Mutex::new(conn)),
                    Err(retry_err) => {
                        error!(
                            path = %path.display(),
                            "failed to recreate metadata cache db after corruption: {retry_err}"
                        );
                        None
                    }
                }
            }
            Err(err) => {
                error!(
                    path = %path.display(),
                    "failed to open metadata cache db: {err}"
                );
                None
            }
        };

        Self {
            inner: Arc::new(CacheDbInner {
                conn,
                last_prune_unix_secs: AtomicU64::new(NEVER_PRUNED),
                prune_interval_secs,
            }),
        }
    }

    fn unavailable(prune_interval_secs: u64) -> Self {
        Self {
            inner: Arc::new(CacheDbInner {
                conn: None,
                last_prune_unix_secs: AtomicU64::new(NEVER_PRUNED),
                prune_interval_secs,
            }),
        }
    }

    pub(crate) fn load_emote_row(&self, provider: &str, scope_key: &str) -> Option<StoredCacheRow> {
        let conn = self.inner.conn.as_ref()?.lock().unwrap();
        let result = conn
            .query_row(
                "SELECT schema_version, saved_at_unix_secs, payload \
                 FROM emote_cache \
                 WHERE provider = ?1 AND scope_key = ?2",
                params![provider, scope_key],
                row_to_stored_cache_row,
            )
            .optional();

        match result {
            Ok(row) => row,
            Err(err) => {
                warn!(
                    provider,
                    scope_key, "failed to read persisted emote metadata: {err}"
                );
                None
            }
        }
    }

    pub(crate) fn save_emote_row(
        &self,
        provider: &str,
        scope_key: &str,
        schema_version: u32,
        saved_at_unix_secs: u64,
        payload: &[u8],
    ) {
        let Some(conn_mutex) = self.inner.conn.as_ref() else {
            return;
        };
        let conn = conn_mutex.lock().unwrap();
        if let Err(err) = conn.execute(
            "INSERT OR REPLACE INTO emote_cache \
             (provider, scope_key, schema_version, saved_at_unix_secs, payload) \
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                provider,
                scope_key,
                i64::from(schema_version),
                u64_to_i64(saved_at_unix_secs),
                payload,
            ],
        ) {
            error!(
                provider,
                scope_key, "failed to save persisted emote metadata: {err}"
            );
        }
    }

    pub(crate) fn delete_emote_row(&self, provider: &str, scope_key: &str) {
        let Some(conn_mutex) = self.inner.conn.as_ref() else {
            return;
        };
        let conn = conn_mutex.lock().unwrap();
        if let Err(err) = conn.execute(
            "DELETE FROM emote_cache WHERE provider = ?1 AND scope_key = ?2",
            params![provider, scope_key],
        ) {
            warn!(
                provider,
                scope_key, "failed to delete expired persisted emote metadata: {err}"
            );
        }
    }

    pub(crate) fn load_badge_row(&self, scope_key: &str) -> Option<StoredCacheRow> {
        let conn = self.inner.conn.as_ref()?.lock().unwrap();
        let result = conn
            .query_row(
                "SELECT schema_version, saved_at_unix_secs, payload \
                 FROM badge_cache \
                 WHERE scope_key = ?1",
                params![scope_key],
                row_to_stored_cache_row,
            )
            .optional();

        match result {
            Ok(row) => row,
            Err(err) => {
                warn!(scope_key, "failed to read persisted badge metadata: {err}");
                None
            }
        }
    }

    pub(crate) fn save_badge_row(
        &self,
        scope_key: &str,
        schema_version: u32,
        saved_at_unix_secs: u64,
        payload: &[u8],
    ) {
        let Some(conn_mutex) = self.inner.conn.as_ref() else {
            return;
        };
        let conn = conn_mutex.lock().unwrap();
        if let Err(err) = conn.execute(
            "INSERT OR REPLACE INTO badge_cache \
             (scope_key, schema_version, saved_at_unix_secs, payload) \
             VALUES (?1, ?2, ?3, ?4)",
            params![
                scope_key,
                i64::from(schema_version),
                u64_to_i64(saved_at_unix_secs),
                payload,
            ],
        ) {
            error!(scope_key, "failed to save persisted badge metadata: {err}");
        }
    }

    pub(crate) fn delete_badge_row(&self, scope_key: &str) {
        let Some(conn_mutex) = self.inner.conn.as_ref() else {
            return;
        };
        let conn = conn_mutex.lock().unwrap();
        if let Err(err) = conn.execute(
            "DELETE FROM badge_cache WHERE scope_key = ?1",
            params![scope_key],
        ) {
            warn!(
                scope_key,
                "failed to delete expired persisted badge metadata: {err}"
            );
        }
    }

    pub(crate) fn prune_expired_if_due(
        &self,
        now_unix_secs: u64,
        provider_settings: &ProviderSettings,
    ) -> bool {
        if provider_settings.stale_metadata_fallback
            || !provider_settings.metadata_retention_enabled
            || now_unix_secs <= provider_settings.metadata_retention_secs
        {
            return false;
        }

        if !self.is_prune_due(now_unix_secs) {
            return false;
        }

        let Some(conn_mutex) = self.inner.conn.as_ref() else {
            return false;
        };
        let conn = conn_mutex.lock().unwrap();
        if !self.is_prune_due(now_unix_secs) {
            return false;
        }

        let cutoff = u64_to_i64(now_unix_secs - provider_settings.metadata_retention_secs);
        let deleted_emotes = match conn.execute(
            "DELETE FROM emote_cache WHERE scope_key != ?1 AND saved_at_unix_secs < ?2",
            params![GLOBAL_SCOPE_KEY, cutoff],
        ) {
            Ok(deleted) => deleted,
            Err(err) => {
                warn!("failed to prune expired emote metadata: {err}");
                0
            }
        };
        let deleted_badges = match conn.execute(
            "DELETE FROM badge_cache WHERE scope_key != ?1 AND saved_at_unix_secs < ?2",
            params![GLOBAL_SCOPE_KEY, cutoff],
        ) {
            Ok(deleted) => deleted,
            Err(err) => {
                warn!("failed to prune expired badge metadata: {err}");
                0
            }
        };

        if deleted_emotes > 0 || deleted_badges > 0 {
            if let Err(err) = conn.execute_batch("PRAGMA incremental_vacuum(64);") {
                debug!("incremental vacuum after metadata cache prune failed: {err}");
            }
            debug!(
                deleted_emotes,
                deleted_badges, "pruned expired cached metadata"
            );
        }

        self.inner
            .last_prune_unix_secs
            .store(now_unix_secs, Ordering::Relaxed);
        true
    }

    fn is_prune_due(&self, now_unix_secs: u64) -> bool {
        let last = self.inner.last_prune_unix_secs.load(Ordering::Relaxed);
        last == NEVER_PRUNED || now_unix_secs.saturating_sub(last) >= self.inner.prune_interval_secs
    }
}

pub(crate) fn cleanup_legacy_cache_files(app_data_dir: &Path) {
    for filename in LEGACY_CACHE_FILES {
        let path = app_data_dir.join(filename);
        match std::fs::remove_file(&path) {
            Ok(()) => {
                info!(
                    path = %path.display(),
                    "removed legacy metadata cache store file"
                );
            }
            Err(err) if err.kind() == ErrorKind::NotFound => {}
            Err(err) => {
                warn!(
                    path = %path.display(),
                    "failed to remove legacy metadata cache store file: {err}"
                );
            }
        }
    }
}

fn open_and_init(path: &Path) -> rusqlite::Result<Connection> {
    let conn = Connection::open(path)?;
    conn.execute_batch(INIT_SQL)?;
    Ok(conn)
}

fn is_corrupt_db_error(err: &rusqlite::Error) -> bool {
    matches!(
        err.sqlite_error_code(),
        Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
    )
}

fn remove_db_files(path: &Path) {
    for candidate in [
        path.to_path_buf(),
        append_suffix(path, "-wal"),
        append_suffix(path, "-shm"),
    ] {
        match std::fs::remove_file(&candidate) {
            Ok(()) => {}
            Err(err) if err.kind() == ErrorKind::NotFound => {}
            Err(err) => {
                warn!(
                    path = %candidate.display(),
                    "failed to remove corrupt metadata cache file: {err}"
                );
            }
        }
    }
}

fn append_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut os = OsString::from(path.as_os_str());
    os.push(suffix);
    PathBuf::from(os)
}

fn row_to_stored_cache_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<StoredCacheRow> {
    let schema_version: i64 = row.get(0)?;
    let saved_at_unix_secs: i64 = row.get(1)?;
    let payload: Vec<u8> = row.get(2)?;
    Ok(StoredCacheRow {
        schema_version: u32::try_from(schema_version).unwrap_or(0),
        saved_at_unix_secs: u64::try_from(saved_at_unix_secs).unwrap_or(0),
        payload,
    })
}

fn u64_to_i64(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    static NEXT_TEST_DIR: AtomicUsize = AtomicUsize::new(0);

    fn temp_dir(name: &str) -> PathBuf {
        let id = NEXT_TEST_DIR.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "pepo-cache-db-test-{name}-{}-{id}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    struct TempDirGuard(PathBuf);

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn persists_emote_and_badge_rows_across_reopen() {
        let dir = TempDirGuard(temp_dir("reopen"));
        let db_path = dir.0.join(DB_FILE);

        {
            let db = MetadataCacheDb::open_at(&db_path, DEFAULT_PRUNE_INTERVAL_SECS);
            db.save_emote_row("seventv", "1234", 1, 1_800_000_000, b"[{\"id\":\"1\"}]");
            db.save_emote_row("twitch", "_user_emotes:owner-1", 1, 1_800_000_005, b"[]");
            db.save_badge_row("1234", 1, 1_800_000_010, b"[{\"set_id\":\"vip\"}]");
        }

        let reopened = MetadataCacheDb::open_at(&db_path, DEFAULT_PRUNE_INTERVAL_SECS);
        assert_eq!(
            reopened.load_emote_row("seventv", "1234"),
            Some(StoredCacheRow {
                schema_version: 1,
                saved_at_unix_secs: 1_800_000_000,
                payload: b"[{\"id\":\"1\"}]".to_vec(),
            })
        );
        assert_eq!(
            reopened.load_emote_row("twitch", "_user_emotes:owner-1"),
            Some(StoredCacheRow {
                schema_version: 1,
                saved_at_unix_secs: 1_800_000_005,
                payload: b"[]".to_vec(),
            })
        );
        assert_eq!(
            reopened.load_badge_row("1234"),
            Some(StoredCacheRow {
                schema_version: 1,
                saved_at_unix_secs: 1_800_000_010,
                payload: b"[{\"set_id\":\"vip\"}]".to_vec(),
            })
        );
    }

    #[test]
    fn prune_deletes_expired_channel_rows_without_parsing_payload_and_respects_throttle() {
        let dir = TempDirGuard(temp_dir("prune"));
        let db = MetadataCacheDb::open_at(&dir.0.join(DB_FILE), 600);
        let retention = ProviderSettings::default().metadata_retention_secs;
        let now = 2_000_000_000;

        // Deliberately store non-JSON bytes in expired rows to prove pruning never deserializes payloads.
        db.save_emote_row("bttv", "expired", 1, now - retention - 1, b"not-valid-json");
        db.save_emote_row("bttv", "boundary", 1, now - retention, b"[]");
        db.save_emote_row("bttv", GLOBAL_SCOPE_KEY, 1, 1, b"not-valid-json");
        db.save_badge_row("expired", 1, now - retention - 1, b"not-valid-json");
        db.save_badge_row("boundary", 1, now - retention, b"[]");
        db.save_badge_row(GLOBAL_SCOPE_KEY, 1, 1, b"not-valid-json");

        // Default settings (stale_metadata_fallback = true) never prune and do not consume the throttle slot.
        assert!(!db.prune_expired_if_due(now, &ProviderSettings::default()));
        assert!(db.load_emote_row("bttv", "expired").is_some());
        assert!(db.load_badge_row("expired").is_some());

        // Disabled retention never prunes either.
        let disabled_retention = ProviderSettings {
            stale_metadata_fallback: false,
            metadata_retention_enabled: false,
            ..Default::default()
        };
        assert!(!db.prune_expired_if_due(now, &disabled_retention));
        assert!(db.load_emote_row("bttv", "expired").is_some());

        // Enabling pruning runs immediately because previous skipped calls did not advance the throttle.
        let prune_enabled = ProviderSettings {
            stale_metadata_fallback: false,
            metadata_retention_enabled: true,
            ..Default::default()
        };
        assert!(db.prune_expired_if_due(now, &prune_enabled));
        assert!(db.load_emote_row("bttv", "expired").is_none());
        assert!(db.load_badge_row("expired").is_none());
        assert!(db.load_emote_row("bttv", "boundary").is_some());
        assert!(db.load_badge_row("boundary").is_some());
        assert!(db.load_emote_row("bttv", GLOBAL_SCOPE_KEY).is_some());
        assert!(db.load_badge_row(GLOBAL_SCOPE_KEY).is_some());

        // Within throttle window, a newly inserted expired row is not pruned yet.
        db.save_emote_row("bttv", "late-expired", 1, now - retention - 5, b"[]");
        assert!(!db.prune_expired_if_due(now + 599, &prune_enabled));
        assert!(db.load_emote_row("bttv", "late-expired").is_some());

        // Once the throttle window elapses, pruning runs again.
        assert!(db.prune_expired_if_due(now + 600, &prune_enabled));
        assert!(db.load_emote_row("bttv", "late-expired").is_none());
        assert!(db.load_emote_row("bttv", "boundary").is_none());
        assert!(db.load_badge_row("boundary").is_none());
    }

    #[test]
    fn cleanup_legacy_cache_files_removes_only_legacy_cache_json() {
        let dir = TempDirGuard(temp_dir("legacy-cleanup"));
        let emote_legacy = dir.0.join("emote-cache.json");
        let badge_legacy = dir.0.join("badge-cache.json");
        let unrelated = dir.0.join("emote-usage.json");

        std::fs::write(&emote_legacy, b"{}").unwrap();
        std::fs::write(&badge_legacy, b"{}").unwrap();
        std::fs::write(&unrelated, b"{}").unwrap();

        cleanup_legacy_cache_files(&dir.0);
        // Second call when files are already gone is a clean no-op.
        cleanup_legacy_cache_files(&dir.0);

        assert!(!emote_legacy.exists());
        assert!(!badge_legacy.exists());
        assert!(unrelated.exists());
    }

    #[test]
    fn corrupt_db_file_is_recreated_cleanly() {
        let dir = TempDirGuard(temp_dir("corrupt"));
        let db_path = dir.0.join(DB_FILE);
        std::fs::write(&db_path, b"this is definitely not a sqlite database").unwrap();

        let db = MetadataCacheDb::open_at(&db_path, DEFAULT_PRUNE_INTERVAL_SECS);
        db.save_badge_row("1234", 1, 1_800_000_000, b"[]");
        assert!(db.load_badge_row("1234").is_some());
    }

    #[test]
    fn concurrent_reads_and_writes_succeed() {
        let dir = TempDirGuard(temp_dir("concurrent"));
        let db = MetadataCacheDb::open_at(&dir.0.join(DB_FILE), DEFAULT_PRUNE_INTERVAL_SECS);

        std::thread::scope(|scope| {
            for worker in 0..8 {
                let db = db.clone();
                scope.spawn(move || {
                    for iter in 0..25 {
                        let scope_key = format!("chan-{worker}-{iter}");
                        db.save_emote_row("seventv", &scope_key, 1, 1_800_000_000, b"[]");
                        let loaded = db.load_emote_row("seventv", &scope_key);
                        assert!(loaded.is_some());
                    }
                });
            }
        });
    }
}
