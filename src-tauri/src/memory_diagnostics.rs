use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Once};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager};

use crate::badgemanager::BadgeManagerDiagnostics;
use crate::chat::ChatEngine;
use crate::emotemanager::EmoteManagerDiagnostics;
use crate::usercard::UserCardRuntime;
use crate::{SharedBadgeManager, SharedEmoteManager};

const BYTES_PER_MIB: f64 = 1024.0 * 1024.0;
const HEARTBEAT_TICK_INTERVAL: Duration = Duration::from_secs(10);
const HEARTBEAT_POLL_INTERVAL: Duration = Duration::from_secs(5);
const HEARTBEAT_STALL_THRESHOLD_MS: u64 = 30_000;

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator::new();

static HEARTBEAT_STARTED: Once = Once::new();

pub struct CountingAllocator {
    live_bytes: AtomicUsize,
    live_allocs: AtomicUsize,
    peak_bytes: AtomicUsize,
    peak_allocs: AtomicUsize,
    total_allocs: AtomicU64,
    total_deallocs: AtomicU64,
    total_reallocs: AtomicU64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AllocatorSnapshot {
    pub live_bytes: usize,
    pub live_allocs: usize,
    pub peak_bytes: usize,
    pub peak_allocs: usize,
    pub total_allocs: u64,
    pub total_deallocs: u64,
    pub total_reallocs: u64,
}

impl CountingAllocator {
    pub const fn new() -> Self {
        Self {
            live_bytes: AtomicUsize::new(0),
            live_allocs: AtomicUsize::new(0),
            peak_bytes: AtomicUsize::new(0),
            peak_allocs: AtomicUsize::new(0),
            total_allocs: AtomicU64::new(0),
            total_deallocs: AtomicU64::new(0),
            total_reallocs: AtomicU64::new(0),
        }
    }

    #[inline]
    fn record_alloc(&self, size: usize) {
        let next_bytes = self
            .live_bytes
            .fetch_add(size, Ordering::Relaxed)
            .saturating_add(size);
        self.peak_bytes.fetch_max(next_bytes, Ordering::Relaxed);
        let next_allocs = self
            .live_allocs
            .fetch_add(1, Ordering::Relaxed)
            .saturating_add(1);
        self.peak_allocs.fetch_max(next_allocs, Ordering::Relaxed);
        self.total_allocs.fetch_add(1, Ordering::Relaxed);
    }

    #[inline]
    fn record_dealloc(&self, size: usize) {
        self.live_bytes.fetch_sub(size, Ordering::Relaxed);
        self.live_allocs.fetch_sub(1, Ordering::Relaxed);
        self.total_deallocs.fetch_add(1, Ordering::Relaxed);
    }

    #[inline]
    fn record_realloc(&self, old_size: usize, new_size: usize) {
        if new_size >= old_size {
            let delta = new_size - old_size;
            if delta > 0 {
                let next_bytes = self
                    .live_bytes
                    .fetch_add(delta, Ordering::Relaxed)
                    .saturating_add(delta);
                self.peak_bytes.fetch_max(next_bytes, Ordering::Relaxed);
            }
        } else {
            self.live_bytes
                .fetch_sub(old_size - new_size, Ordering::Relaxed);
        }
        self.total_reallocs.fetch_add(1, Ordering::Relaxed);
    }

    pub fn snapshot(&self) -> AllocatorSnapshot {
        AllocatorSnapshot {
            live_bytes: self.live_bytes.load(Ordering::Relaxed),
            live_allocs: self.live_allocs.load(Ordering::Relaxed),
            peak_bytes: self.peak_bytes.load(Ordering::Relaxed),
            peak_allocs: self.peak_allocs.load(Ordering::Relaxed),
            total_allocs: self.total_allocs.load(Ordering::Relaxed),
            total_deallocs: self.total_deallocs.load(Ordering::Relaxed),
            total_reallocs: self.total_reallocs.load(Ordering::Relaxed),
        }
    }
}

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = System.alloc(layout);
        if !ptr.is_null() {
            self.record_alloc(layout.size());
        }
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let ptr = System.alloc_zeroed(layout);
        if !ptr.is_null() {
            self.record_alloc(layout.size());
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout);
        self.record_dealloc(layout.size());
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let next = System.realloc(ptr, layout, new_size);
        if !next.is_null() {
            self.record_realloc(layout.size(), new_size);
        }
        next
    }
}

pub fn allocator_snapshot() -> AllocatorSnapshot {
    ALLOCATOR.snapshot()
}

struct HeartbeatState {
    started_at: Instant,
    last_tick_mono_ms: AtomicU64,
    last_tick_epoch_ms: AtomicI64,
    ticks: AtomicU64,
}

impl HeartbeatState {
    fn new() -> Self {
        Self {
            started_at: Instant::now(),
            last_tick_mono_ms: AtomicU64::new(0),
            last_tick_epoch_ms: AtomicI64::new(now_epoch_ms()),
            ticks: AtomicU64::new(0),
        }
    }

    fn mono_ms(&self) -> u64 {
        self.started_at.elapsed().as_millis().min(u64::MAX as u128) as u64
    }

    fn record_tick(&self) {
        self.last_tick_mono_ms
            .store(self.mono_ms(), Ordering::Release);
        self.last_tick_epoch_ms
            .store(now_epoch_ms(), Ordering::Release);
        self.ticks.fetch_add(1, Ordering::Release);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ActiveStall {
    last_tick_mono_ms: u64,
    last_tick_epoch_ms: i64,
    ticks_at_stall: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HeartbeatEvent {
    StallDetected {
        last_tick_epoch_ms: i64,
        stalled_for_ms: u64,
        ticks: u64,
    },
    StallResumed {
        stall_started_epoch_ms: i64,
        resumed_epoch_ms: i64,
        stall_duration_ms: u64,
        ticks: u64,
    },
}

struct HeartbeatMonitor {
    threshold_ms: u64,
    stalled: Option<ActiveStall>,
}

impl HeartbeatMonitor {
    fn new(threshold_ms: u64) -> Self {
        Self {
            threshold_ms,
            stalled: None,
        }
    }

    fn poll(
        &mut self,
        now_mono_ms: u64,
        last_tick_mono_ms: u64,
        last_tick_epoch_ms: i64,
        ticks: u64,
    ) -> Option<HeartbeatEvent> {
        if let Some(stall) = self.stalled {
            if ticks > stall.ticks_at_stall {
                self.stalled = None;
                let stall_duration_ms = last_tick_mono_ms.saturating_sub(stall.last_tick_mono_ms);
                return Some(HeartbeatEvent::StallResumed {
                    stall_started_epoch_ms: stall.last_tick_epoch_ms,
                    resumed_epoch_ms: last_tick_epoch_ms,
                    stall_duration_ms,
                    ticks,
                });
            }
            // Stay silent while stalled so stall-watchdog.py's quiet-log detector triggers.
            return None;
        }

        let elapsed_ms = now_mono_ms.saturating_sub(last_tick_mono_ms);
        if elapsed_ms >= self.threshold_ms {
            self.stalled = Some(ActiveStall {
                last_tick_mono_ms,
                last_tick_epoch_ms,
                ticks_at_stall: ticks,
            });
            return Some(HeartbeatEvent::StallDetected {
                last_tick_epoch_ms,
                stalled_for_ms: elapsed_ms,
                ticks,
            });
        }

        None
    }
}

fn now_epoch_ms() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}

fn format_utc_ms(epoch_ms: i64) -> String {
    jiff::Timestamp::from_millisecond(epoch_ms)
        .map(|ts| ts.to_string())
        .unwrap_or_else(|_| epoch_ms.to_string())
}

pub fn start_runtime_heartbeat() {
    HEARTBEAT_STARTED.call_once(|| {
        let state = Arc::new(HeartbeatState::new());
        let ticker_state = state.clone();
        tauri::async_runtime::spawn(async move {
            let mut interval = tokio::time::interval(HEARTBEAT_TICK_INTERVAL);
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                interval.tick().await;
                ticker_state.record_tick();
            }
        });

        let spawned = std::thread::Builder::new()
            .name("pepo-rt-heartbeat".into())
            .spawn(move || {
                let mut monitor = HeartbeatMonitor::new(HEARTBEAT_STALL_THRESHOLD_MS);
                loop {
                    std::thread::sleep(HEARTBEAT_POLL_INTERVAL);
                    let ticks = state.ticks.load(Ordering::Acquire);
                    let last_tick_mono_ms = state.last_tick_mono_ms.load(Ordering::Acquire);
                    let last_tick_epoch_ms = state.last_tick_epoch_ms.load(Ordering::Acquire);
                    let now_mono_ms = state.mono_ms();
                    match monitor.poll(now_mono_ms, last_tick_mono_ms, last_tick_epoch_ms, ticks) {
                        Some(HeartbeatEvent::StallDetected {
                            last_tick_epoch_ms,
                            stalled_for_ms,
                            ticks,
                        }) => {
                            let alloc = allocator_snapshot();
                            tracing::warn!(
                                last_tick_utc = %format_utc_ms(last_tick_epoch_ms),
                                stalled_for_secs = %format_args!("{:.1}", stalled_for_ms as f64 / 1000.0),
                                ticks,
                                alloc_live_bytes = alloc.live_bytes,
                                alloc_live_allocs = alloc.live_allocs,
                                "tokio runtime stall detected"
                            );
                        }
                        Some(HeartbeatEvent::StallResumed {
                            stall_started_epoch_ms,
                            resumed_epoch_ms,
                            stall_duration_ms,
                            ticks,
                        }) => {
                            tracing::warn!(
                                stall_started_utc = %format_utc_ms(stall_started_epoch_ms),
                                resumed_utc = %format_utc_ms(resumed_epoch_ms),
                                stall_duration_secs = %format_args!("{:.1}", stall_duration_ms as f64 / 1000.0),
                                ticks,
                                "tokio runtime stall resumed"
                            );
                        }
                        None => {}
                    }
                }
            });

        if let Err(error) = spawned {
            tracing::warn!(%error, "failed to start runtime heartbeat watcher thread");
        }
    });
}

pub async fn log_memory_diagnostics(app: &AppHandle, engine: &ChatEngine) {
    let alloc = allocator_snapshot();
    tracing::info!(
        live_bytes = alloc.live_bytes,
        live_mb = %format_args!("{:.2}", alloc.live_bytes as f64 / BYTES_PER_MIB),
        live_allocs = alloc.live_allocs,
        peak_bytes = alloc.peak_bytes,
        peak_mb = %format_args!("{:.2}", alloc.peak_bytes as f64 / BYTES_PER_MIB),
        peak_allocs = alloc.peak_allocs,
        total_allocs = alloc.total_allocs,
        total_deallocs = alloc.total_deallocs,
        total_reallocs = alloc.total_reallocs,
        "memory diagnostics allocator"
    );

    let chat = engine.diagnostics();
    let user_cards = app
        .try_state::<UserCardRuntime>()
        .map(|cards| cards.diagnostics())
        .unwrap_or_default();
    let webviews = app.webview_windows();
    let webview_windows_total = webviews.len();
    let webview_user_card_windows = webviews
        .keys()
        .filter(|label| label.starts_with("user-card-"))
        .count();
    let total_badge_refs = chat.history.badge_refs + chat.users.badge_refs + user_cards.badge_refs;
    let total_badge_bytes =
        chat.history.badge_bytes + chat.users.badge_bytes + user_cards.badge_bytes;
    let user_dir_map = app
        .try_state::<crate::StateSyncer>()
        .and_then(|syncer| syncer.map_stats(crate::chat::users::USER_DIRECTORY_KEY))
        .unwrap_or_default();

    tracing::info!(
        joined_channels = chat.joined_channels,
        channels_with_history = chat.store.channels_with_history,
        unjoined_channels_with_history = chat.history.unjoined_channels,
        unjoined_retained_messages = chat.history.unjoined_messages,
        retained_messages = chat.store.retained_messages,
        history_badge_refs = chat.history.badge_refs,
        history_badge_bytes = chat.history.badge_bytes,
        history_estimated_bytes = chat.store.estimated_history_bytes,
        user_dir_entries = chat.users.entries,
        user_dir_logins = chat.users.logins,
        user_dir_recency = chat.users.recency,
        user_dir_channel_entries = chat.users.channel_entries,
        user_dir_badge_buckets = chat.users.badge_buckets,
        user_dir_badge_refs = chat.users.badge_refs,
        user_dir_badge_bytes = chat.users.badge_bytes,
        user_dir_estimated_bytes = chat.users.estimated_bytes,
        user_dir_sync_flushes = chat.user_sync.flushes,
        user_dir_sync_changes_upserted = chat.user_sync.changes_upserted,
        user_dir_sync_changes_removed = chat.user_sync.changes_removed,
        user_dir_sync_changes_aliases = chat.user_sync.changes_aliases,
        user_dir_sync_sent_frames = chat.user_sync.sent_frames,
        user_dir_sync_sent_upserts = chat.user_sync.sent_upserts,
        user_dir_sync_sent_removed = chat.user_sync.sent_removed,
        user_dir_sync_sent_aliases = chat.user_sync.sent_aliases,
        user_dir_sync_subscribers = user_dir_map.subscribers,
        user_dir_sync_watched_keys = user_dir_map.watched_keys,
        user_dir_sync_watched_aliases = user_dir_map.watched_aliases,
        user_cards_tracked = user_cards.tracked,
        user_cards_shown = user_cards.shown,
        user_cards_pinned = user_cards.pinned,
        user_cards_standby = usize::from(user_cards.standby),
        user_cards_standby_ready = usize::from(user_cards.standby_ready),
        user_cards_flights = user_cards.flights,
        user_cards_badge_refs = user_cards.badge_refs,
        user_cards_badge_bytes = user_cards.badge_bytes,
        webview_windows_total,
        webview_user_card_windows,
        total_badge_refs,
        total_badge_bytes,
        "memory diagnostics chat"
    );

    let emotes = if let Some(state) = app.try_state::<SharedEmoteManager>() {
        let manager = state.lock().await.clone();
        manager.diagnostics()
    } else {
        EmoteManagerDiagnostics::default()
    };
    let badges = if let Some(state) = app.try_state::<SharedBadgeManager>() {
        let manager = state.lock().await.clone();
        manager.diagnostics()
    } else {
        BadgeManagerDiagnostics::default()
    };
    let intern_badges = crate::intern::badge_stats();
    let intern_badge_refs = crate::intern::badge_ref_stats();
    let intern_emotes = crate::intern::emote_stats();

    tracing::info!(
        twitch_scopes = emotes.twitch.scopes,
        twitch_global_emotes = emotes.twitch.global_emotes,
        twitch_user_emotes = emotes.twitch.user_emotes,
        twitch_channel_scopes = emotes.twitch.channel_scopes,
        twitch_channel_emotes = emotes.twitch.channel_emotes,
        twitch_total_emotes = emotes.twitch.total_emotes,
        bttv_scopes = emotes.bttv.scopes,
        bttv_global_emotes = emotes.bttv.global_emotes,
        bttv_channel_scopes = emotes.bttv.channel_scopes,
        bttv_channel_emotes = emotes.bttv.channel_emotes,
        bttv_total_emotes = emotes.bttv.total_emotes,
        ffz_scopes = emotes.ffz.scopes,
        ffz_global_emotes = emotes.ffz.global_emotes,
        ffz_channel_scopes = emotes.ffz.channel_scopes,
        ffz_channel_emotes = emotes.ffz.channel_emotes,
        ffz_total_emotes = emotes.ffz.total_emotes,
        seventv_scopes = emotes.seventv.scopes,
        seventv_global_emotes = emotes.seventv.global_emotes,
        seventv_channel_scopes = emotes.seventv.channel_scopes,
        seventv_channel_emotes = emotes.seventv.channel_emotes,
        seventv_total_emotes = emotes.seventv.total_emotes,
        emote_ephemeral_scopes = emotes.ephemeral_scopes,
        emote_ephemeral_emotes = emotes.ephemeral_emotes,
        emote_name_cache_entries = emotes.name_cache_entries,
        badge_global_sets = badges.global_sets,
        badge_global_versions = badges.global_versions,
        badge_scoped_channels = badges.scoped_channels,
        badge_scoped_sets = badges.scoped_sets,
        badge_scoped_versions = badges.scoped_versions,
        badge_ephemeral_scopes = badges.ephemeral_scopes,
        badge_ephemeral_sets = badges.ephemeral_sets,
        badge_ephemeral_versions = badges.ephemeral_versions,
        intern_badges_live = intern_badges.live_entries,
        intern_badges_buckets = intern_badges.buckets,
        intern_badges_bytes = intern_badges.live_bytes,
        intern_badge_refs_live = intern_badge_refs.live_entries,
        intern_badge_refs_buckets = intern_badge_refs.buckets,
        intern_badge_refs_bytes = intern_badge_refs.live_bytes,
        intern_emotes_live = intern_emotes.live_entries,
        intern_emotes_buckets = intern_emotes.buckets,
        intern_emotes_bytes = intern_emotes.live_bytes,
        "memory diagnostics caches"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counting_allocator_tracks_alloc_zeroed_realloc_dealloc_and_peaks() {
        let alloc = CountingAllocator::new();
        let layout_a = Layout::from_size_align(64, 8).unwrap();
        let layout_b = Layout::from_size_align(128, 8).unwrap();

        unsafe {
            let ptr_a = alloc.alloc(layout_a);
            assert!(!ptr_a.is_null());
            assert_eq!(
                alloc.snapshot(),
                AllocatorSnapshot {
                    live_bytes: 64,
                    live_allocs: 1,
                    peak_bytes: 64,
                    peak_allocs: 1,
                    total_allocs: 1,
                    total_deallocs: 0,
                    total_reallocs: 0,
                }
            );

            let ptr_b = alloc.alloc_zeroed(layout_b);
            assert!(!ptr_b.is_null());
            assert_eq!(alloc.snapshot().live_bytes, 192);
            assert_eq!(alloc.snapshot().live_allocs, 2);
            assert_eq!(alloc.snapshot().peak_bytes, 192);
            assert_eq!(alloc.snapshot().peak_allocs, 2);

            // Grow ptr_a from 64 -> 256 bytes (total live 384).
            let ptr_a = alloc.realloc(ptr_a, layout_a, 256);
            assert!(!ptr_a.is_null());
            assert_eq!(alloc.snapshot().live_bytes, 384);
            assert_eq!(alloc.snapshot().live_allocs, 2);
            assert_eq!(alloc.snapshot().peak_bytes, 384);
            assert_eq!(alloc.snapshot().total_reallocs, 1);

            // Shrink ptr_a from 256 -> 32 bytes (total live 160, peak stays 384).
            let layout_a_grown = Layout::from_size_align(256, 8).unwrap();
            let ptr_a = alloc.realloc(ptr_a, layout_a_grown, 32);
            assert!(!ptr_a.is_null());
            assert_eq!(alloc.snapshot().live_bytes, 160);
            assert_eq!(alloc.snapshot().peak_bytes, 384);
            assert_eq!(alloc.snapshot().total_reallocs, 2);

            let layout_a_shrunk = Layout::from_size_align(32, 8).unwrap();
            alloc.dealloc(ptr_a, layout_a_shrunk);
            alloc.dealloc(ptr_b, layout_b);
        }

        assert_eq!(
            alloc.snapshot(),
            AllocatorSnapshot {
                live_bytes: 0,
                live_allocs: 0,
                peak_bytes: 384,
                peak_allocs: 2,
                total_allocs: 2,
                total_deallocs: 2,
                total_reallocs: 2,
            }
        );
    }

    #[test]
    fn global_allocator_snapshot_reports_live_allocations() {
        let buf: Vec<u8> = vec![1; 4096];
        let snap = allocator_snapshot();
        assert!(snap.live_bytes >= buf.capacity());
        assert!(snap.live_allocs >= 1);
        assert!(snap.peak_bytes >= snap.live_bytes);
        drop(buf);
    }

    #[test]
    fn heartbeat_monitor_emits_once_on_stall_stays_silent_and_emits_on_resume() {
        let mut monitor = HeartbeatMonitor::new(30_000);
        let base_epoch = 1_766_100_000_000;

        // Normal ticks under threshold emit nothing.
        assert_eq!(monitor.poll(10_000, 10_000, base_epoch, 1), None);
        assert_eq!(monitor.poll(39_999, 10_000, base_epoch, 1), None);

        // Crossing 30 s emits StallDetected once.
        assert_eq!(
            monitor.poll(40_000, 10_000, base_epoch, 1),
            Some(HeartbeatEvent::StallDetected {
                last_tick_epoch_ms: base_epoch,
                stalled_for_ms: 30_000,
                ticks: 1,
            })
        );

        // Continued polls while stalled stay silent so stall-watchdog.py can trigger.
        assert_eq!(monitor.poll(45_000, 10_000, base_epoch, 1), None);
        assert_eq!(monitor.poll(240_000, 10_000, base_epoch, 1), None);

        // Next tokio tick emits StallResumed once with total stall duration.
        let resumed_epoch = base_epoch + 290_000;
        assert_eq!(
            monitor.poll(305_000, 300_000, resumed_epoch, 2),
            Some(HeartbeatEvent::StallResumed {
                stall_started_epoch_ms: base_epoch,
                resumed_epoch_ms: resumed_epoch,
                stall_duration_ms: 290_000,
                ticks: 2,
            })
        );

        // Monitor is re-armed for a subsequent stall.
        assert_eq!(monitor.poll(320_000, 300_000, resumed_epoch, 2), None);
        assert_eq!(
            monitor.poll(330_000, 300_000, resumed_epoch, 2),
            Some(HeartbeatEvent::StallDetected {
                last_tick_epoch_ms: resumed_epoch,
                stalled_for_ms: 30_000,
                ticks: 2,
            })
        );
    }
}
