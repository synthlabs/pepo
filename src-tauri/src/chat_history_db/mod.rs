mod ops;
mod schema;
#[cfg(test)]
mod tests;
mod writer;

pub use writer::{
    ChatHistoryWriter, ChatHistoryWriterConfig, ChatHistoryWriterMetrics,
    HistoryWriterHealthCallback, HistoryWriterHealthEvent, DEFAULT_BATCH_CAP,
    DEFAULT_FLUSH_TIMEOUT, DEFAULT_FLUSH_WINDOW, DEFAULT_QUEUE_CAPACITY,
};

use std::ffi::OsString;
use std::fmt;
use std::io::ErrorKind;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, ErrorCode, OpenFlags};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, Runtime};
use tracing::{error, warn};

use crate::chat::timeline::ChatTimelineEntry;

pub const DB_FILE: &str = "chat-history.db";
const MAX_IDLE_READERS: usize = 4;

#[derive(Debug)]
pub enum ChatHistoryError {
    Unavailable,
    UnsupportedSchemaVersion { found: u32, supported: u32 },
    InvalidInput(String),
    Sqlite(rusqlite::Error),
    Serialization(serde_json::Error),
    Io(std::io::Error),
}

impl fmt::Display for ChatHistoryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable => write!(f, "chat history database is unavailable"),
            Self::UnsupportedSchemaVersion { found, supported } => write!(
                f,
                "unsupported chat history schema version {found} (max supported: {supported})"
            ),
            Self::InvalidInput(msg) => write!(f, "invalid chat history input: {msg}"),
            Self::Sqlite(err) => write!(f, "chat history sqlite error: {err}"),
            Self::Serialization(err) => write!(f, "chat history serialization error: {err}"),
            Self::Io(err) => write!(f, "chat history I/O error: {err}"),
        }
    }
}

impl std::error::Error for ChatHistoryError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Sqlite(err) => Some(err),
            Self::Serialization(err) => Some(err),
            Self::Io(err) => Some(err),
            Self::Unavailable | Self::UnsupportedSchemaVersion { .. } | Self::InvalidInput(_) => {
                None
            }
        }
    }
}

impl From<rusqlite::Error> for ChatHistoryError {
    fn from(value: rusqlite::Error) -> Self {
        Self::Sqlite(value)
    }
}

impl From<serde_json::Error> for ChatHistoryError {
    fn from(value: serde_json::Error) -> Self {
        Self::Serialization(value)
    }
}

impl From<std::io::Error> for ChatHistoryError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChannelLookup<'a> {
    pub broadcaster_id: &'a str,
    pub login: &'a str,
}

impl<'a> ChannelLookup<'a> {
    pub const fn new(broadcaster_id: &'a str, login: &'a str) -> Self {
        Self {
            broadcaster_id,
            login,
        }
    }

    pub const fn by_id(broadcaster_id: &'a str) -> Self {
        Self {
            broadcaster_id,
            login: "",
        }
    }

    pub const fn by_login(login: &'a str) -> Self {
        Self {
            broadcaster_id: "",
            login,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryEntryKind {
    Chat,
    System,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RoomHistoryBefore<'a> {
    EntryId(i64),
    Message {
        kind: HistoryEntryKind,
        message_id: &'a str,
        ts: Option<&'a str>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UserHistoryBefore<'a> {
    EntryId(i64),
    Message {
        kind: HistoryEntryKind,
        message_id: &'a str,
        ts: Option<&'a str>,
        broadcaster_id: Option<&'a str>,
    },
}

#[derive(Clone, Debug)]
pub enum HistoryWriteOp {
    InsertEntry {
        provider: String,
        entry: Box<ChatTimelineEntry>,
    },
    MarkMessageDeleted {
        provider: String,
        broadcaster_id: String,
        login: String,
        message_id: String,
    },
    MarkUserMessagesDeleted {
        provider: String,
        broadcaster_id: String,
        login: String,
        target_user_id: String,
        target_login: String,
        up_to_ts_ms: Option<i64>,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WriteBatchReport {
    pub inserted_entries: usize,
    pub duplicate_entries: usize,
    pub deleted_messages: usize,
}

#[derive(Clone, Debug)]
pub struct PersistedTimelineEntry {
    pub entry_id: i64,
    pub entry: ChatTimelineEntry,
}

#[derive(Clone, Debug, Default)]
pub struct HistoryPage {
    pub entries: Vec<PersistedTimelineEntry>,
    pub oldest_cursor: Option<i64>,
    pub newest_cursor: Option<i64>,
    pub has_more: bool,
}

#[derive(Clone, Debug, Default)]
pub struct UserHistorySnapshotPage {
    pub page: HistoryPage,
    pub total_count: u64,
    pub deleted_count: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ChannelHistoryStats {
    pub provider: String,
    pub broadcaster_id: String,
    pub login: String,
    pub display_name: String,
    pub entry_count: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ChatHistoryStats {
    pub db_bytes: u64,
    pub wal_bytes: u64,
    pub total_bytes: u64,
    pub total_entries: u64,
    pub channels: Vec<ChannelHistoryStats>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ClearHistoryOutcome {
    pub deleted_entries: usize,
    pub stats: ChatHistoryStats,
    #[serde(skip)]
    pub(crate) cleared_login: Option<String>,
}

#[derive(Clone)]
pub struct ChatHistoryDb {
    inner: Arc<ChatHistoryDbInner>,
}

struct ChatHistoryDbInner {
    path: Option<PathBuf>,
    writer: Option<Mutex<Connection>>,
    readers: ReaderPool,
}

struct ReaderPool {
    path: Option<PathBuf>,
    idle: Mutex<Vec<Connection>>,
}

impl ReaderPool {
    fn new(path: Option<PathBuf>) -> Self {
        Self {
            path,
            idle: Mutex::new(Vec::new()),
        }
    }

    fn acquire(&self) -> Result<ReaderGuard<'_>, ChatHistoryError> {
        let Some(path) = self.path.as_deref() else {
            return Err(ChatHistoryError::Unavailable);
        };
        if let Some(conn) = self.idle.lock().unwrap_or_else(|e| e.into_inner()).pop() {
            return Ok(ReaderGuard {
                pool: self,
                conn: Some(conn),
            });
        }
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        conn.execute_batch(schema::READER_PRAGMAS)?;
        Ok(ReaderGuard {
            pool: self,
            conn: Some(conn),
        })
    }

    fn drain_idle(&self) {
        self.idle.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

pub(crate) struct ReaderGuard<'a> {
    pool: &'a ReaderPool,
    conn: Option<Connection>,
}

impl Deref for ReaderGuard<'_> {
    type Target = Connection;

    fn deref(&self) -> &Self::Target {
        self.conn.as_ref().expect("reader connection active")
    }
}

impl Drop for ReaderGuard<'_> {
    fn drop(&mut self) {
        let Some(conn) = self.conn.take() else {
            return;
        };
        let mut idle = self.pool.idle.lock().unwrap_or_else(|e| e.into_inner());
        if idle.len() < MAX_IDLE_READERS {
            idle.push(conn);
        }
    }
}

impl ChatHistoryDb {
    pub fn open_for_app<R: Runtime>(app: &AppHandle<R>) -> Self {
        match app.path().app_data_dir() {
            Ok(data_dir) => Self::open_at(&data_dir.join(DB_FILE)),
            Err(err) => {
                error!("failed to resolve app data dir for chat history db: {err}");
                Self::unavailable()
            }
        }
    }

    pub fn from_app<R: Runtime>(app: &AppHandle<R>) -> Self {
        if let Some(db) = app.try_state::<ChatHistoryDb>() {
            return db.inner().clone();
        }
        warn!("chat history db was not registered in app state; persistence disabled");
        Self::unavailable()
    }

    pub fn open_at(path: &Path) -> Self {
        if let Some(parent) = path.parent() {
            if let Err(err) = std::fs::create_dir_all(parent) {
                error!(
                    path = %path.display(),
                    "failed to create chat history db directory: {err}"
                );
                return Self::unavailable();
            }
        }

        let writer = match open_and_init_writer(path) {
            Ok(conn) => Some(Mutex::new(conn)),
            Err(err) if is_corrupt_error(&err) => {
                match quarantine_db_files(path) {
                    Ok(quarantined) => {
                        warn!(
                            path = %path.display(),
                            quarantined = %quarantined.display(),
                            error = %err,
                            "chat history db is corrupt; quarantined before recreating"
                        );
                    }
                    Err(io_err) => {
                        error!(
                            path = %path.display(),
                            error = %io_err,
                            "failed to quarantine corrupt chat history db; leaving existing file untouched"
                        );
                        return Self::unavailable();
                    }
                }
                match open_and_init_writer(path) {
                    Ok(conn) => Some(Mutex::new(conn)),
                    Err(retry_err) => {
                        error!(
                            path = %path.display(),
                            "failed to recreate chat history db after quarantine: {retry_err}"
                        );
                        None
                    }
                }
            }
            Err(err) => {
                error!(
                    path = %path.display(),
                    "failed to open chat history db: {err}"
                );
                None
            }
        };

        let active_path = writer.as_ref().map(|_| path.to_path_buf());
        Self {
            inner: Arc::new(ChatHistoryDbInner {
                path: active_path.clone(),
                writer,
                readers: ReaderPool::new(active_path),
            }),
        }
    }

    pub fn unavailable() -> Self {
        Self {
            inner: Arc::new(ChatHistoryDbInner {
                path: None,
                writer: None,
                readers: ReaderPool::new(None),
            }),
        }
    }

    pub fn is_available(&self) -> bool {
        self.inner.writer.is_some()
    }

    pub fn path(&self) -> Option<&Path> {
        self.inner.path.as_deref()
    }
}

pub fn parse_timestamp_ms(ts: &str) -> Option<i64> {
    schema::parse_ts_ms(ts).ok()
}

fn open_and_init_writer(path: &Path) -> Result<Connection, ChatHistoryError> {
    let mut conn = Connection::open(path)?;
    schema::init_and_migrate(&mut conn)?;
    Ok(conn)
}

fn is_corrupt_error(err: &ChatHistoryError) -> bool {
    matches!(
        err,
        ChatHistoryError::Sqlite(sqlite_err)
            if matches!(
                sqlite_err.sqlite_error_code(),
                Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
            )
    )
}

fn quarantine_db_files(path: &Path) -> Result<PathBuf, std::io::Error> {
    let quarantined = next_quarantine_path(path, unix_now_secs());
    rename_if_exists(path, &quarantined)?;
    for suffix in ["-wal", "-shm"] {
        let src = append_suffix(path, suffix);
        let dst = append_suffix(&quarantined, suffix);
        if let Err(err) = rename_if_exists(&src, &dst) {
            warn!(
                src = %src.display(),
                dst = %dst.display(),
                "failed to move corrupt chat history sidecar file: {err}"
            );
        }
    }
    Ok(quarantined)
}

fn rename_if_exists(src: &Path, dst: &Path) -> Result<(), std::io::Error> {
    match std::fs::rename(src, dst) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

fn next_quarantine_path(path: &Path, unix_secs: u64) -> PathBuf {
    let base = append_suffix(path, &format!(".corrupt-{unix_secs}"));
    if !base.exists() {
        return base;
    }
    for attempt in 1..10_000u32 {
        let candidate = append_suffix(path, &format!(".corrupt-{unix_secs}-{attempt}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    base
}

pub(crate) fn append_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut os = OsString::from(path.as_os_str());
    os.push(suffix);
    PathBuf::from(os)
}

fn unix_now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or_default()
}
