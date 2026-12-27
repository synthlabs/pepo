use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use tokio::sync::oneshot;
use tracing::warn;

use super::{ChatHistoryDb, ChatHistoryError, ClearHistoryOutcome, HistoryWriteOp};

pub const DEFAULT_QUEUE_CAPACITY: usize = 4096;
pub const DEFAULT_BATCH_CAP: usize = 128;
pub const DEFAULT_FLUSH_WINDOW: Duration = Duration::from_millis(250);
pub const DEFAULT_FLUSH_TIMEOUT: Duration = Duration::from_secs(5);
const DEFAULT_WARNING_THROTTLE: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChatHistoryWriterConfig {
    pub queue_capacity: usize,
    pub batch_cap: usize,
    pub flush_window: Duration,
    pub flush_timeout: Duration,
    pub warning_throttle: Duration,
}

impl Default for ChatHistoryWriterConfig {
    fn default() -> Self {
        Self {
            queue_capacity: DEFAULT_QUEUE_CAPACITY,
            batch_cap: DEFAULT_BATCH_CAP,
            flush_window: DEFAULT_FLUSH_WINDOW,
            flush_timeout: DEFAULT_FLUSH_TIMEOUT,
            warning_throttle: DEFAULT_WARNING_THROTTLE,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChatHistoryWriterMetrics {
    pub queue_depth: usize,
    pub enqueued_ops: u64,
    pub written_ops: u64,
    pub inserted_entries: u64,
    pub duplicate_entries: u64,
    pub deleted_messages: u64,
    pub batches_committed: u64,
    pub dropped_ops: u64,
    pub write_errors: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HistoryWriterHealthEvent {
    QueueOverflow { dropped_total: u64 },
    WriteError { message: String },
    Recovered,
}

pub type HistoryWriterHealthCallback = Arc<dyn Fn(HistoryWriterHealthEvent) + Send + Sync>;

#[derive(Default)]
struct WriterMetrics {
    queue_depth: AtomicUsize,
    enqueued_ops: AtomicU64,
    written_ops: AtomicU64,
    inserted_entries: AtomicU64,
    duplicate_entries: AtomicU64,
    deleted_messages: AtomicU64,
    batches_committed: AtomicU64,
    dropped_ops: AtomicU64,
    write_errors: AtomicU64,
}

impl WriterMetrics {
    fn snapshot(&self) -> ChatHistoryWriterMetrics {
        ChatHistoryWriterMetrics {
            queue_depth: self.queue_depth.load(Ordering::Relaxed),
            enqueued_ops: self.enqueued_ops.load(Ordering::Relaxed),
            written_ops: self.written_ops.load(Ordering::Relaxed),
            inserted_entries: self.inserted_entries.load(Ordering::Relaxed),
            duplicate_entries: self.duplicate_entries.load(Ordering::Relaxed),
            deleted_messages: self.deleted_messages.load(Ordering::Relaxed),
            batches_committed: self.batches_committed.load(Ordering::Relaxed),
            dropped_ops: self.dropped_ops.load(Ordering::Relaxed),
            write_errors: self.write_errors.load(Ordering::Relaxed),
        }
    }
}

enum BarrierReply<T> {
    Async(oneshot::Sender<T>),
    Sync(std::sync::mpsc::SyncSender<T>),
}

impl<T> BarrierReply<T> {
    fn send(self, value: T) {
        match self {
            Self::Async(tx) => {
                let _ = tx.send(value);
            }
            Self::Sync(tx) => {
                let _ = tx.send(value);
            }
        }
    }
}

enum BarrierKind {
    Flush(BarrierReply<()>),
    ClearChannel {
        provider: String,
        broadcaster_id: String,
        reply: BarrierReply<Result<ClearHistoryOutcome, ChatHistoryError>>,
    },
    ClearAll {
        reply: BarrierReply<Result<ClearHistoryOutcome, ChatHistoryError>>,
    },
}

struct BarrierRequest {
    target_generation: u64,
    kind: BarrierKind,
}

#[derive(Default)]
struct QueueState {
    ops: VecDeque<HistoryWriteOp>,
    first_op_at: Option<Instant>,
    ops_generation: u64,
    committed_generation: u64,
    in_flight_batch: bool,
    flush_now: bool,
    barriers: VecDeque<BarrierRequest>,
    shutting_down: bool,
    worker_exited: bool,
    unhealthy: bool,
    last_warning_at: Option<Instant>,
    drops_since_last_commit: u64,
}

struct ChatHistoryWriterInner {
    db: ChatHistoryDb,
    config: ChatHistoryWriterConfig,
    enabled: AtomicBool,
    queue: Mutex<QueueState>,
    wake: Condvar,
    worker: Mutex<Option<JoinHandle<()>>>,
    metrics: WriterMetrics,
    on_health: Option<HistoryWriterHealthCallback>,
}

#[derive(Clone)]
pub struct ChatHistoryWriter {
    inner: Arc<ChatHistoryWriterInner>,
}

impl ChatHistoryWriter {
    pub fn new(
        db: ChatHistoryDb,
        enabled: bool,
        on_health: Option<HistoryWriterHealthCallback>,
    ) -> Self {
        Self::with_config(db, enabled, ChatHistoryWriterConfig::default(), on_health)
    }

    pub fn with_config(
        db: ChatHistoryDb,
        enabled: bool,
        mut config: ChatHistoryWriterConfig,
        on_health: Option<HistoryWriterHealthCallback>,
    ) -> Self {
        config.queue_capacity = config.queue_capacity.max(1);
        config.batch_cap = config.batch_cap.max(1);
        let available = db.is_available();
        let inner = Arc::new(ChatHistoryWriterInner {
            db,
            config,
            enabled: AtomicBool::new(enabled),
            queue: Mutex::new(QueueState {
                worker_exited: !available,
                ..QueueState::default()
            }),
            wake: Condvar::new(),
            worker: Mutex::new(None),
            metrics: WriterMetrics::default(),
            on_health,
        });

        if available {
            let worker_inner = Arc::clone(&inner);
            match std::thread::Builder::new()
                .name("pepo-chat-history-writer".into())
                .spawn(move || run_worker(worker_inner))
            {
                Ok(handle) => {
                    *inner.worker.lock().unwrap_or_else(|e| e.into_inner()) = Some(handle);
                }
                Err(error) => {
                    warn!(%error, "failed to spawn chat history writer thread");
                    inner
                        .queue
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .worker_exited = true;
                }
            }
        }

        Self { inner }
    }

    #[cfg(test)]
    pub fn disabled() -> Self {
        Self::new(ChatHistoryDb::unavailable(), false, None)
    }

    pub fn db(&self) -> &ChatHistoryDb {
        &self.inner.db
    }

    pub fn is_available(&self) -> bool {
        self.inner.db.is_available()
            && !self
                .inner
                .queue
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .worker_exited
    }

    pub fn is_enabled(&self) -> bool {
        self.inner.enabled.load(Ordering::Acquire)
    }

    pub fn set_enabled(&self, enabled: bool) -> bool {
        let previous = self.inner.enabled.swap(enabled, Ordering::AcqRel);
        if !enabled {
            let emit_recovered = {
                let mut state = self.inner.queue.lock().unwrap_or_else(|e| e.into_inner());
                if !state.ops.is_empty() {
                    state.flush_now = true;
                    self.inner.wake.notify_one();
                }
                let recovered = state.unhealthy;
                state.unhealthy = false;
                state.drops_since_last_commit = 0;
                recovered
            };
            if emit_recovered {
                self.emit_health(HistoryWriterHealthEvent::Recovered);
            }
        }
        previous
    }

    pub fn metrics(&self) -> ChatHistoryWriterMetrics {
        self.inner.metrics.snapshot()
    }

    pub fn enqueue(&self, op: HistoryWriteOp) -> bool {
        if !self.inner.db.is_available() || !self.is_enabled() {
            return false;
        }
        let overflow_event = {
            let mut state = self.inner.queue.lock().unwrap_or_else(|e| e.into_inner());
            if state.shutting_down || state.worker_exited {
                return false;
            }
            if state.ops.len() >= self.inner.config.queue_capacity {
                let dropped_total = self
                    .inner
                    .metrics
                    .dropped_ops
                    .fetch_add(1, Ordering::Relaxed)
                    + 1;
                state.drops_since_last_commit += 1;
                let now = Instant::now();
                let should_warn = !state.unhealthy
                    || state.last_warning_at.is_none_or(|at| {
                        now.saturating_duration_since(at) >= self.inner.config.warning_throttle
                    });
                if should_warn {
                    state.unhealthy = true;
                    state.last_warning_at = Some(now);
                    Some(dropped_total)
                } else {
                    None
                }
            } else {
                if state.ops.is_empty() {
                    state.first_op_at = Some(Instant::now());
                }
                state.ops.push_back(op);
                state.ops_generation += 1;
                let depth = state.ops.len();
                self.inner
                    .metrics
                    .enqueued_ops
                    .fetch_add(1, Ordering::Relaxed);
                self.inner
                    .metrics
                    .queue_depth
                    .store(depth, Ordering::Relaxed);
                if depth == 1 || depth >= self.inner.config.batch_cap {
                    self.inner.wake.notify_one();
                }
                return true;
            }
        };

        if let Some(dropped_total) = overflow_event {
            warn!(
                dropped_total,
                queue_capacity = self.inner.config.queue_capacity,
                "chat history write queue overflowed; dropping newest write op"
            );
            self.emit_health(HistoryWriterHealthEvent::QueueOverflow { dropped_total });
        }
        false
    }

    pub async fn flush(&self) {
        let rx = {
            let mut state = self.inner.queue.lock().unwrap_or_else(|e| e.into_inner());
            if state.worker_exited
                || (state.ops.is_empty()
                    && !state.in_flight_batch
                    && state.committed_generation >= state.ops_generation)
            {
                return;
            }
            let (tx, rx) = oneshot::channel();
            let target_generation = state.ops_generation;
            state.barriers.push_back(BarrierRequest {
                target_generation,
                kind: BarrierKind::Flush(BarrierReply::Async(tx)),
            });
            self.inner.wake.notify_one();
            rx
        };
        let _ = rx.await;
    }

    pub fn flush_blocking(&self) {
        let rx = {
            let mut state = self.inner.queue.lock().unwrap_or_else(|e| e.into_inner());
            if state.worker_exited
                || (state.ops.is_empty()
                    && !state.in_flight_batch
                    && state.committed_generation >= state.ops_generation)
            {
                return;
            }
            let (tx, rx) = std::sync::mpsc::sync_channel(1);
            let target_generation = state.ops_generation;
            state.barriers.push_back(BarrierRequest {
                target_generation,
                kind: BarrierKind::Flush(BarrierReply::Sync(tx)),
            });
            self.inner.wake.notify_one();
            rx
        };
        if let Err(err) = rx.recv_timeout(self.inner.config.flush_timeout) {
            warn!(%err, "chat history flush barrier timed out or disconnected");
        }
    }

    pub async fn clear_channel(
        &self,
        provider: String,
        broadcaster_id: String,
    ) -> Result<ClearHistoryOutcome, ChatHistoryError> {
        let rx = {
            let mut state = self.inner.queue.lock().unwrap_or_else(|e| e.into_inner());
            if state.worker_exited {
                return Err(ChatHistoryError::Unavailable);
            }
            let (tx, rx) = oneshot::channel();
            let target_generation = state.ops_generation;
            state.barriers.push_back(BarrierRequest {
                target_generation,
                kind: BarrierKind::ClearChannel {
                    provider,
                    broadcaster_id,
                    reply: BarrierReply::Async(tx),
                },
            });
            self.inner.wake.notify_one();
            rx
        };
        rx.await.unwrap_or(Err(ChatHistoryError::Unavailable))
    }

    pub async fn clear_all(&self) -> Result<ClearHistoryOutcome, ChatHistoryError> {
        let rx = {
            let mut state = self.inner.queue.lock().unwrap_or_else(|e| e.into_inner());
            if state.worker_exited {
                return Err(ChatHistoryError::Unavailable);
            }
            let (tx, rx) = oneshot::channel();
            let target_generation = state.ops_generation;
            state.barriers.push_back(BarrierRequest {
                target_generation,
                kind: BarrierKind::ClearAll {
                    reply: BarrierReply::Async(tx),
                },
            });
            self.inner.wake.notify_one();
            rx
        };
        rx.await.unwrap_or(Err(ChatHistoryError::Unavailable))
    }

    pub fn shutdown_blocking(&self) {
        {
            let mut state = self.inner.queue.lock().unwrap_or_else(|e| e.into_inner());
            if state.shutting_down {
                return;
            }
            state.shutting_down = true;
            state.flush_now = true;
            self.inner.wake.notify_one();
        }
        let handle = self
            .inner
            .worker
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(handle) = handle {
            let _ = handle.join();
        }
    }

    fn emit_health(&self, event: HistoryWriterHealthEvent) {
        if let Some(callback) = &self.inner.on_health {
            callback(event);
        }
    }
}

enum WorkItem {
    Batch {
        ops: Vec<HistoryWriteOp>,
        end_generation: u64,
        had_drops_before_batch: bool,
    },
    Barrier(BarrierKind),
    Exit,
}

fn run_worker(inner: Arc<ChatHistoryWriterInner>) {
    loop {
        let work =
            {
                let mut state = inner.queue.lock().unwrap_or_else(|e| e.into_inner());
                loop {
                    if state.barriers.front().is_some_and(|barrier| {
                        state.committed_generation >= barrier.target_generation
                    }) {
                        let barrier = state.barriers.pop_front().unwrap();
                        break WorkItem::Barrier(barrier.kind);
                    }

                    if !state.ops.is_empty() {
                        let pending_barrier_target = state
                            .barriers
                            .front()
                            .map(|barrier| barrier.target_generation);
                        let elapsed = state
                            .first_op_at
                            .is_some_and(|at| at.elapsed() >= inner.config.flush_window);
                        let should_drain = state.ops.len() >= inner.config.batch_cap
                            || pending_barrier_target.is_some()
                            || state.flush_now
                            || state.shutting_down
                            || elapsed;

                        if should_drain {
                            // Never drain past the front barrier's generation so writes enqueued
                            // after a clear barrier do not commit before the clear executes.
                            let max_by_barrier = pending_barrier_target
                                .map(|target| {
                                    target.saturating_sub(state.committed_generation) as usize
                                })
                                .unwrap_or(usize::MAX);
                            let count = state
                                .ops
                                .len()
                                .min(inner.config.batch_cap)
                                .min(max_by_barrier);
                            if count > 0 {
                                let ops: Vec<HistoryWriteOp> = state.ops.drain(..count).collect();
                                let end_generation = state.committed_generation + ops.len() as u64;
                                state.in_flight_batch = true;
                                let had_drops_before_batch = state.drops_since_last_commit > 0;
                                state.drops_since_last_commit = 0;
                                if state.ops.is_empty() {
                                    state.first_op_at = None;
                                    state.flush_now = false;
                                } else {
                                    state.first_op_at = Some(Instant::now());
                                }
                                inner
                                    .metrics
                                    .queue_depth
                                    .store(state.ops.len(), Ordering::Relaxed);
                                break WorkItem::Batch {
                                    ops,
                                    end_generation,
                                    had_drops_before_batch,
                                };
                            }
                        }

                        let remaining = state
                            .first_op_at
                            .map(|at| inner.config.flush_window.saturating_sub(at.elapsed()))
                            .unwrap_or(inner.config.flush_window);
                        let (next_state, _) = inner
                            .wake
                            .wait_timeout(state, remaining)
                            .unwrap_or_else(|e| e.into_inner());
                        state = next_state;
                        continue;
                    }

                    if state.shutting_down && state.barriers.is_empty() {
                        state.worker_exited = true;
                        break WorkItem::Exit;
                    }

                    state = inner.wake.wait(state).unwrap_or_else(|e| e.into_inner());
                }
            };

        match work {
            WorkItem::Batch {
                ops,
                end_generation,
                had_drops_before_batch,
            } => {
                let ops_len = ops.len() as u64;
                let result = inner.db.write_batch(&ops);
                let health_event = match result {
                    Ok(report) => {
                        inner
                            .metrics
                            .written_ops
                            .fetch_add(ops_len, Ordering::Relaxed);
                        inner
                            .metrics
                            .inserted_entries
                            .fetch_add(report.inserted_entries as u64, Ordering::Relaxed);
                        inner
                            .metrics
                            .duplicate_entries
                            .fetch_add(report.duplicate_entries as u64, Ordering::Relaxed);
                        inner
                            .metrics
                            .deleted_messages
                            .fetch_add(report.deleted_messages as u64, Ordering::Relaxed);
                        inner
                            .metrics
                            .batches_committed
                            .fetch_add(1, Ordering::Relaxed);

                        let mut state = inner.queue.lock().unwrap_or_else(|e| e.into_inner());
                        state.committed_generation = end_generation;
                        state.in_flight_batch = false;
                        if state.unhealthy
                            && !had_drops_before_batch
                            && state.drops_since_last_commit == 0
                            && state.ops.len() <= inner.config.queue_capacity / 2
                        {
                            state.unhealthy = false;
                            Some(HistoryWriterHealthEvent::Recovered)
                        } else {
                            None
                        }
                    }
                    Err(error) => {
                        inner.metrics.write_errors.fetch_add(1, Ordering::Relaxed);
                        let message = error.to_string();
                        let mut state = inner.queue.lock().unwrap_or_else(|e| e.into_inner());
                        state.committed_generation = end_generation;
                        state.in_flight_batch = false;
                        let now = Instant::now();
                        let should_warn = !state.unhealthy
                            || state.last_warning_at.is_none_or(|at| {
                                now.saturating_duration_since(at) >= inner.config.warning_throttle
                            });
                        if should_warn {
                            state.unhealthy = true;
                            state.last_warning_at = Some(now);
                            warn!(error = %message, "chat history sqlite batch write failed");
                            Some(HistoryWriterHealthEvent::WriteError { message })
                        } else {
                            None
                        }
                    }
                };
                if let (Some(event), Some(callback)) = (health_event, &inner.on_health) {
                    callback(event);
                }
            }
            WorkItem::Barrier(kind) => match kind {
                BarrierKind::Flush(reply) => {
                    reply.send(());
                }
                BarrierKind::ClearChannel {
                    provider,
                    broadcaster_id,
                    reply,
                } => {
                    reply.send(inner.db.clear_channel(&provider, &broadcaster_id));
                }
                BarrierKind::ClearAll { reply } => {
                    reply.send(inner.db.clear_all());
                }
            },
            WorkItem::Exit => break,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::timeline::ChatTimelineEntry;
    use crate::chat_history_db::{ChannelLookup, DB_FILE};
    use crate::message::{Fragment, TextFragment};
    use crate::types::{ChannelMessage, ChannelMessageType};
    use std::path::PathBuf;

    static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

    struct TempDirGuard(PathBuf);

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn temp_db(tag: &str) -> (TempDirGuard, ChatHistoryDb) {
        let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "pepo-history-writer-{tag}-{}-{id}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = ChatHistoryDb::open_at(&dir.join(DB_FILE));
        assert!(db.is_available());
        (TempDirGuard(dir), db)
    }

    fn sample_chat(broadcaster_id: &str, login: &str, id: &str, ts: &str) -> ChatTimelineEntry {
        ChatTimelineEntry::Chat(ChannelMessage {
            ts: ts.to_owned(),
            formatted_time: String::new(),
            timestamp_generation: 0,
            broadcaster_user_id: broadcaster_id.to_owned(),
            broadcaster_user_name: login.to_owned(),
            broadcaster_user_login: login.to_owned(),
            chatter_user_id: "u1".to_owned(),
            chatter_user_name: "Chatter".to_owned(),
            chatter_user_login: "chatter".to_owned(),
            message_id: id.to_owned(),
            text: format!("msg {id}"),
            fragments: vec![Fragment::Text(TextFragment {
                index: 0,
                text: format!("msg {id}"),
            })],
            message_type: ChannelMessageType::Text,
            badges: Vec::new(),
            color: "#ffffff".to_owned(),
            translation: None,
            index: 0,
            channel_sequence: 0,
            mentions_current_user: false,
            deleted: false,
        })
    }

    #[tokio::test]
    async fn batches_commits_on_cap_flush_and_shutdown() {
        let (_dir, db) = temp_db("batch-flush");
        let writer = ChatHistoryWriter::with_config(
            db.clone(),
            true,
            ChatHistoryWriterConfig {
                queue_capacity: 64,
                batch_cap: 3,
                flush_window: Duration::from_secs(60),
                ..ChatHistoryWriterConfig::default()
            },
            None,
        );

        for idx in 1..=5 {
            assert!(writer.enqueue(HistoryWriteOp::InsertEntry {
                provider: "twitch".to_owned(),
                entry: Box::new(sample_chat(
                    "b1",
                    "alpha",
                    &format!("m{idx}"),
                    &format!("2026-12-27T10:00:0{idx}Z"),
                )),
            }));
        }

        writer.flush().await;
        let metrics = writer.metrics();
        assert_eq!(metrics.enqueued_ops, 5);
        assert_eq!(metrics.written_ops, 5);
        assert_eq!(metrics.inserted_entries, 5);
        assert_eq!(metrics.batches_committed, 2);
        assert_eq!(metrics.queue_depth, 0);

        // Final op flushed by shutdown_blocking without explicit flush.
        assert!(writer.enqueue(HistoryWriteOp::InsertEntry {
            provider: "twitch".to_owned(),
            entry: Box::new(sample_chat("b1", "alpha", "m6", "2026-12-27T10:00:06Z",)),
        }));
        writer.shutdown_blocking();
        assert!(!writer.is_available());

        let page = db
            .read_room_history("twitch", ChannelLookup::by_id("b1"), None, 10)
            .unwrap();
        assert_eq!(page.entries.len(), 6);
        assert_eq!(page.entries.last().unwrap().entry.message_id(), "m6");
    }

    #[tokio::test]
    async fn clear_barrier_drains_prior_writes_without_wiping_post_clear_writes() {
        let (_dir, db) = temp_db("clear-barrier");
        let writer = ChatHistoryWriter::with_config(
            db.clone(),
            true,
            ChatHistoryWriterConfig {
                queue_capacity: 64,
                batch_cap: 32,
                flush_window: Duration::from_secs(60),
                ..ChatHistoryWriterConfig::default()
            },
            None,
        );

        writer.enqueue(HistoryWriteOp::InsertEntry {
            provider: "twitch".to_owned(),
            entry: Box::new(sample_chat(
                "b1",
                "alpha",
                "before-1",
                "2026-12-27T10:00:01Z",
            )),
        });
        writer.enqueue(HistoryWriteOp::InsertEntry {
            provider: "twitch".to_owned(),
            entry: Box::new(sample_chat(
                "b1",
                "alpha",
                "before-2",
                "2026-12-27T10:00:02Z",
            )),
        });

        let clear_fut = writer.clear_channel("twitch".to_owned(), "b1".to_owned());
        let outcome = clear_fut.await.unwrap();
        assert_eq!(outcome.deleted_entries, 2);

        writer.enqueue(HistoryWriteOp::InsertEntry {
            provider: "twitch".to_owned(),
            entry: Box::new(sample_chat(
                "b1",
                "alpha",
                "after-1",
                "2026-12-27T10:00:03Z",
            )),
        });
        writer.flush().await;

        let page = db
            .read_room_history("twitch", ChannelLookup::by_id("b1"), None, 10)
            .unwrap();
        let ids: Vec<_> = page.entries.iter().map(|e| e.entry.message_id()).collect();
        assert_eq!(ids, vec!["after-1"]);
        writer.shutdown_blocking();
    }

    #[tokio::test]
    async fn overflow_drops_newest_ops_emits_health_and_recovers_after_drain() {
        let (_dir, db) = temp_db("overflow");
        let events = Arc::new(Mutex::new(Vec::<HistoryWriterHealthEvent>::new()));
        let sink = Arc::clone(&events);
        let writer = ChatHistoryWriter::with_config(
            db.clone(),
            true,
            ChatHistoryWriterConfig {
                queue_capacity: 2,
                batch_cap: 2,
                flush_window: Duration::from_secs(60),
                warning_throttle: Duration::from_secs(60),
                ..ChatHistoryWriterConfig::default()
            },
            Some(Arc::new(move |event| {
                sink.lock().unwrap().push(event);
            })),
        );

        // Hold the SQLite writer lock briefly so the background worker cannot drain
        // while we deterministically fill and overflow the bounded queue.
        let writer_guard = db.inner.writer.as_ref().unwrap().lock().unwrap();
        // Enqueue 2 ops to trigger batch drain (which blocks on writer_guard),
        // then wait until the worker claims that batch so the next ops stay queued.
        for idx in 1..=2 {
            assert!(writer.enqueue(HistoryWriteOp::InsertEntry {
                provider: "twitch".to_owned(),
                entry: Box::new(sample_chat(
                    "b1",
                    "alpha",
                    &format!("b{idx}"),
                    &format!("2026-12-27T10:00:0{idx}Z"),
                )),
            }));
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if writer.inner.queue.lock().unwrap().in_flight_batch {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(writer.inner.queue.lock().unwrap().in_flight_batch);

        // Now queue_capacity = 2 fills with q1, q2 and q3 overflows.
        assert!(writer.enqueue(HistoryWriteOp::InsertEntry {
            provider: "twitch".to_owned(),
            entry: Box::new(sample_chat("b1", "alpha", "q1", "2026-12-27T10:00:03Z")),
        }));
        assert!(writer.enqueue(HistoryWriteOp::InsertEntry {
            provider: "twitch".to_owned(),
            entry: Box::new(sample_chat("b1", "alpha", "q2", "2026-12-27T10:00:04Z")),
        }));
        assert!(!writer.enqueue(HistoryWriteOp::InsertEntry {
            provider: "twitch".to_owned(),
            entry: Box::new(sample_chat("b1", "alpha", "q3", "2026-12-27T10:00:05Z")),
        }));
        assert_eq!(writer.metrics().dropped_ops, 1);

        drop(writer_guard);
        writer.flush().await;
        // One clean commit with no drops triggers recovery.
        assert!(writer.enqueue(HistoryWriteOp::InsertEntry {
            provider: "twitch".to_owned(),
            entry: Box::new(sample_chat("b1", "alpha", "r1", "2026-12-27T10:00:06Z")),
        }));
        writer.flush().await;

        let recorded = events.lock().unwrap().clone();
        assert_eq!(
            recorded,
            vec![
                HistoryWriterHealthEvent::QueueOverflow { dropped_total: 1 },
                HistoryWriterHealthEvent::Recovered,
            ]
        );
        writer.shutdown_blocking();
    }

    #[tokio::test]
    async fn disabling_immediately_stops_new_enqueues_and_flushes_in_flight() {
        let (_dir, db) = temp_db("disable-toggle");
        let writer = ChatHistoryWriter::with_config(
            db.clone(),
            true,
            ChatHistoryWriterConfig {
                queue_capacity: 16,
                batch_cap: 16,
                flush_window: Duration::from_secs(60),
                ..ChatHistoryWriterConfig::default()
            },
            None,
        );

        assert!(writer.enqueue(HistoryWriteOp::InsertEntry {
            provider: "twitch".to_owned(),
            entry: Box::new(sample_chat("b1", "alpha", "m1", "2026-12-27T10:00:01Z")),
        }));
        assert!(writer.set_enabled(false));
        assert!(!writer.enqueue(HistoryWriteOp::InsertEntry {
            provider: "twitch".to_owned(),
            entry: Box::new(sample_chat("b1", "alpha", "m2", "2026-12-27T10:00:02Z")),
        }));
        writer.flush().await;

        let page = db
            .read_room_history("twitch", ChannelLookup::by_id("b1"), None, 10)
            .unwrap();
        let ids: Vec<_> = page.entries.iter().map(|e| e.entry.message_id()).collect();
        assert_eq!(ids, vec!["m1"]);

        assert!(!writer.set_enabled(true));
        assert!(writer.enqueue(HistoryWriteOp::InsertEntry {
            provider: "twitch".to_owned(),
            entry: Box::new(sample_chat("b1", "alpha", "m3", "2026-12-27T10:00:03Z")),
        }));
        writer.flush().await;

        let page = db
            .read_room_history("twitch", ChannelLookup::by_id("b1"), None, 10)
            .unwrap();
        let ids: Vec<_> = page.entries.iter().map(|e| e.entry.message_id()).collect();
        assert_eq!(ids, vec!["m1", "m3"]);
        writer.shutdown_blocking();
    }
}
