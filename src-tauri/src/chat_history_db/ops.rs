use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use rusqlite::types::Value;
use rusqlite::{
    params, params_from_iter, Connection, OptionalExtension, Transaction, TransactionBehavior,
};
use tracing::{debug, warn};

use crate::badgemanager::Badge;
use crate::chat::store::{UserHistoryScope, UserHistoryTarget};
use crate::chat::timeline::{ChatTimelineEntry, SystemMessage, SystemMessageSegment};
use crate::emote::Emote;
use crate::intern::{intern_badge, intern_badge_ref, intern_emote};
use crate::message::Fragment;
use crate::types::{BadgeRef, ChannelMessage};

use super::schema::{self, CompactFragment, ENTRY_KIND_CHAT, ENTRY_KIND_SYSTEM};
use super::{
    append_suffix, ChannelHistoryStats, ChannelLookup, ChatHistoryDb, ChatHistoryError,
    ChatHistoryStats, ClearHistoryOutcome, HistoryEntryKind, HistoryPage, HistoryWriteOp,
    PersistedTimelineEntry, RoomHistoryBefore, UserHistoryBefore, UserHistorySnapshotPage,
    WriteBatchReport,
};

#[derive(Default)]
struct BatchLookupCache {
    badges: HashMap<(String, String, String, Arc<Badge>), i64>,
    emotes: HashMap<Arc<Emote>, i64>,
}

struct RawEntryRow {
    entry_id: i64,
    kind: i64,
    message_id: String,
    ts: String,
    broadcaster_id: String,
    broadcaster_login: String,
    broadcaster_name: String,
    chatter_user_id: Option<String>,
    chatter_user_login: Option<String>,
    chatter_user_name: Option<String>,
    chatter_color: Option<String>,
    message_type: Option<i64>,
    text: String,
    fragments_json: Option<String>,
    deleted: bool,
    system_icon: Option<i64>,
    system_segments_json: Option<String>,
}

impl ChatHistoryDb {
    pub fn write_batch(
        &self,
        ops: &[HistoryWriteOp],
    ) -> Result<WriteBatchReport, ChatHistoryError> {
        let Some(writer_mutex) = self.inner.writer.as_ref() else {
            return Err(ChatHistoryError::Unavailable);
        };
        if ops.is_empty() {
            return Ok(WriteBatchReport::default());
        }

        let mut conn = writer_mutex.lock().unwrap_or_else(|e| e.into_inner());
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut cache = BatchLookupCache::default();
        let mut report = WriteBatchReport::default();

        for op in ops {
            match op {
                HistoryWriteOp::InsertEntry { provider, entry } => {
                    if insert_entry_in_tx(&tx, &mut cache, provider, entry.as_ref())? {
                        report.inserted_entries += 1;
                    } else {
                        report.duplicate_entries += 1;
                    }
                }
                HistoryWriteOp::MarkMessageDeleted {
                    provider,
                    broadcaster_id,
                    login,
                    message_id,
                } => {
                    report.deleted_messages += mark_message_deleted_in_tx(
                        &tx,
                        provider,
                        ChannelLookup::new(broadcaster_id, login),
                        message_id,
                    )?;
                }
                HistoryWriteOp::MarkUserMessagesDeleted {
                    provider,
                    broadcaster_id,
                    login,
                    target_user_id,
                    target_login,
                    up_to_ts_ms,
                } => {
                    report.deleted_messages += mark_user_messages_deleted_in_tx(
                        &tx,
                        provider,
                        ChannelLookup::new(broadcaster_id, login),
                        target_user_id,
                        target_login,
                        *up_to_ts_ms,
                    )?;
                }
            }
        }

        tx.commit()?;
        Ok(report)
    }

    pub fn insert_entry(
        &self,
        provider: &str,
        entry: ChatTimelineEntry,
    ) -> Result<bool, ChatHistoryError> {
        let report = self.write_batch(&[HistoryWriteOp::InsertEntry {
            provider: provider.to_owned(),
            entry: Box::new(entry),
        }])?;
        Ok(report.inserted_entries > 0)
    }

    pub fn mark_message_deleted(
        &self,
        provider: &str,
        channel: ChannelLookup<'_>,
        message_id: &str,
    ) -> Result<bool, ChatHistoryError> {
        let report = self.write_batch(&[HistoryWriteOp::MarkMessageDeleted {
            provider: provider.to_owned(),
            broadcaster_id: channel.broadcaster_id.to_owned(),
            login: channel.login.to_owned(),
            message_id: message_id.to_owned(),
        }])?;
        Ok(report.deleted_messages > 0)
    }

    pub fn mark_user_messages_deleted(
        &self,
        provider: &str,
        channel: ChannelLookup<'_>,
        target_user_id: &str,
        target_login: &str,
        up_to_ts_ms: Option<i64>,
    ) -> Result<usize, ChatHistoryError> {
        let report = self.write_batch(&[HistoryWriteOp::MarkUserMessagesDeleted {
            provider: provider.to_owned(),
            broadcaster_id: channel.broadcaster_id.to_owned(),
            login: channel.login.to_owned(),
            target_user_id: target_user_id.to_owned(),
            target_login: target_login.to_owned(),
            up_to_ts_ms,
        }])?;
        Ok(report.deleted_messages)
    }

    pub fn read_room_history(
        &self,
        provider: &str,
        channel: ChannelLookup<'_>,
        before_cursor: Option<i64>,
        limit: usize,
    ) -> Result<HistoryPage, ChatHistoryError> {
        let reader = self.inner.readers.acquire()?;
        if limit == 0 {
            return Ok(HistoryPage::default());
        }
        let provider = normalize_provider(provider)?;
        let Some(channel_fk) = resolve_channel_fk(&reader, &provider, channel)? else {
            return Ok(HistoryPage::default());
        };

        let fetch_limit = i64::try_from(limit.saturating_add(1)).unwrap_or(i64::MAX);
        let mut rows = Vec::with_capacity(limit.saturating_add(1));

        if let Some(before) = before_cursor {
            let mut stmt = reader.prepare_cached(
                "SELECT \
                    t.entry_id, t.kind, t.message_id, t.ts, \
                    c.broadcaster_id, c.login, c.display_name, \
                    u.user_id, u.login, u.display_name, u.color, \
                    t.message_type, t.text, t.fragments_json, t.deleted, \
                    t.system_icon, t.system_segments_json \
                 FROM timeline_entries t \
                 JOIN channels c ON c.id = t.channel_fk \
                 LEFT JOIN users u ON u.id = t.author_fk \
                 WHERE t.channel_fk = ?1 AND t.entry_id < ?2 \
                 ORDER BY t.entry_id DESC \
                 LIMIT ?3",
            )?;
            let mapped =
                stmt.query_map(params![channel_fk, before, fetch_limit], map_raw_entry_row)?;
            for row in mapped {
                rows.push(row?);
            }
        } else {
            let mut stmt = reader.prepare_cached(
                "SELECT \
                    t.entry_id, t.kind, t.message_id, t.ts, \
                    c.broadcaster_id, c.login, c.display_name, \
                    u.user_id, u.login, u.display_name, u.color, \
                    t.message_type, t.text, t.fragments_json, t.deleted, \
                    t.system_icon, t.system_segments_json \
                 FROM timeline_entries t \
                 JOIN channels c ON c.id = t.channel_fk \
                 LEFT JOIN users u ON u.id = t.author_fk \
                 WHERE t.channel_fk = ?1 \
                 ORDER BY t.entry_id DESC \
                 LIMIT ?2",
            )?;
            let mapped = stmt.query_map(params![channel_fk, fetch_limit], map_raw_entry_row)?;
            for row in mapped {
                rows.push(row?);
            }
        }

        let has_more = rows.len() > limit;
        if has_more {
            rows.truncate(limit);
        }
        hydrate_page(&reader, rows, has_more)
    }

    pub fn read_room_history_before(
        &self,
        provider: &str,
        channel: ChannelLookup<'_>,
        before: RoomHistoryBefore<'_>,
        limit: usize,
    ) -> Result<HistoryPage, ChatHistoryError> {
        match before {
            RoomHistoryBefore::EntryId(entry_id) => {
                self.read_room_history(provider, channel, Some(entry_id), limit)
            }
            RoomHistoryBefore::Message {
                kind,
                message_id,
                ts,
            } => {
                let reader = self.inner.readers.acquire()?;
                if limit == 0 {
                    return Ok(HistoryPage::default());
                }
                let provider = normalize_provider(provider)?;
                let Some(channel_fk) = resolve_channel_fk(&reader, &provider, channel)? else {
                    return Ok(HistoryPage::default());
                };
                let fetch_limit = i64::try_from(limit.saturating_add(1)).unwrap_or(i64::MAX);
                let mut rows = Vec::with_capacity(limit.saturating_add(1));

                if let Some(entry_id) =
                    resolve_room_entry_id(&reader, channel_fk, kind, message_id)?
                {
                    let mut stmt = reader.prepare_cached(
                        "SELECT \
                            t.entry_id, t.kind, t.message_id, t.ts, \
                            c.broadcaster_id, c.login, c.display_name, \
                            u.user_id, u.login, u.display_name, u.color, \
                            t.message_type, t.text, t.fragments_json, t.deleted, \
                            t.system_icon, t.system_segments_json \
                         FROM timeline_entries t \
                         JOIN channels c ON c.id = t.channel_fk \
                         LEFT JOIN users u ON u.id = t.author_fk \
                         WHERE t.channel_fk = ?1 AND t.entry_id < ?2 \
                         ORDER BY t.entry_id DESC \
                         LIMIT ?3",
                    )?;
                    let mapped = stmt.query_map(
                        params![channel_fk, entry_id, fetch_limit],
                        map_raw_entry_row,
                    )?;
                    for row in mapped {
                        rows.push(row?);
                    }
                } else if let Some(ts_ms) = ts.and_then(|raw| schema::parse_ts_ms(raw).ok()) {
                    let mut stmt = reader.prepare_cached(
                        "SELECT \
                            t.entry_id, t.kind, t.message_id, t.ts, \
                            c.broadcaster_id, c.login, c.display_name, \
                            u.user_id, u.login, u.display_name, u.color, \
                            t.message_type, t.text, t.fragments_json, t.deleted, \
                            t.system_icon, t.system_segments_json \
                         FROM timeline_entries t \
                         JOIN channels c ON c.id = t.channel_fk \
                         LEFT JOIN users u ON u.id = t.author_fk \
                         WHERE t.channel_fk = ?1 AND t.ts_ms <= ?2 \
                         ORDER BY t.entry_id DESC \
                         LIMIT ?3",
                    )?;
                    let mapped =
                        stmt.query_map(params![channel_fk, ts_ms, fetch_limit], map_raw_entry_row)?;
                    for row in mapped {
                        rows.push(row?);
                    }
                } else {
                    return Ok(HistoryPage::default());
                }

                let has_more = rows.len() > limit;
                if has_more {
                    rows.truncate(limit);
                }
                hydrate_page(&reader, rows, has_more)
            }
        }
    }

    pub fn probe_room_history_before(
        &self,
        provider: &str,
        channel: ChannelLookup<'_>,
        before: RoomHistoryBefore<'_>,
    ) -> Result<(Option<i64>, bool), ChatHistoryError> {
        let reader = self.inner.readers.acquire()?;
        let provider = normalize_provider(provider)?;
        let Some(channel_fk) = resolve_channel_fk(&reader, &provider, channel)? else {
            return Ok((None, false));
        };

        match before {
            RoomHistoryBefore::EntryId(entry_id) => {
                let has_more = has_room_entry_before_id(&reader, channel_fk, entry_id)?;
                Ok((Some(entry_id), has_more))
            }
            RoomHistoryBefore::Message {
                kind,
                message_id,
                ts,
            } => {
                if let Some(entry_id) =
                    resolve_room_entry_id(&reader, channel_fk, kind, message_id)?
                {
                    let has_more = has_room_entry_before_id(&reader, channel_fk, entry_id)?;
                    return Ok((Some(entry_id), has_more));
                }
                if let Some(ts_ms) = ts.and_then(|raw| schema::parse_ts_ms(raw).ok()) {
                    let mut stmt = reader.prepare_cached(
                        "SELECT EXISTS(\
                            SELECT 1 FROM timeline_entries \
                            WHERE channel_fk = ?1 AND ts_ms <= ?2\
                         )",
                    )?;
                    let exists: i64 =
                        stmt.query_row(params![channel_fk, ts_ms], |row| row.get(0))?;
                    return Ok((None, exists != 0));
                }
                Ok((None, false))
            }
        }
    }

    pub fn read_user_history(
        &self,
        provider: &str,
        scope: &UserHistoryScope,
        target: &UserHistoryTarget,
        before_cursor: Option<i64>,
        limit: usize,
    ) -> Result<HistoryPage, ChatHistoryError> {
        let reader = self.inner.readers.acquire()?;
        if limit == 0 {
            return Ok(HistoryPage::default());
        }
        let provider = normalize_provider(provider)?;

        let channel_fk = match scope {
            UserHistoryScope::All => None,
            UserHistoryScope::Channel {
                channel_id,
                channel_login,
            } => {
                let Some(fk) = resolve_channel_fk(
                    &reader,
                    &provider,
                    ChannelLookup::new(channel_id, channel_login),
                )?
                else {
                    return Ok(HistoryPage::default());
                };
                Some(fk)
            }
        };

        let user_fks = resolve_user_fks(
            &reader,
            &provider,
            target.user_id.as_deref().unwrap_or(""),
            &target.login,
        )?;
        if user_fks.is_empty() {
            return Ok(HistoryPage::default());
        }

        let fetch_limit = i64::try_from(limit.saturating_add(1)).unwrap_or(i64::MAX);
        let mut entry_ids = query_user_history_entry_ids(
            &reader,
            channel_fk,
            &user_fks,
            before_cursor,
            fetch_limit,
        )?;

        let has_more = entry_ids.len() > limit;
        if has_more {
            entry_ids.truncate(limit);
        }
        if entry_ids.is_empty() {
            return Ok(HistoryPage::default());
        }

        let rows = load_raw_entries_by_ids(&reader, &entry_ids)?;
        hydrate_page(&reader, rows, has_more)
    }

    pub fn read_user_history_snapshot(
        &self,
        provider: &str,
        scope: &UserHistoryScope,
        target: &UserHistoryTarget,
        limit: usize,
    ) -> Result<UserHistorySnapshotPage, ChatHistoryError> {
        let reader = self.inner.readers.acquire()?;
        let provider = normalize_provider(provider)?;
        // A deferred read transaction pins one WAL snapshot across both count and page queries.
        let tx = reader.unchecked_transaction()?;

        let channel_fk = match scope {
            UserHistoryScope::All => None,
            UserHistoryScope::Channel {
                channel_id,
                channel_login,
            } => {
                let Some(fk) = resolve_channel_fk(
                    &tx,
                    &provider,
                    ChannelLookup::new(channel_id, channel_login),
                )?
                else {
                    tx.finish()?;
                    return Ok(UserHistorySnapshotPage::default());
                };
                Some(fk)
            }
        };

        let user_fks = resolve_user_fks(
            &tx,
            &provider,
            target.user_id.as_deref().unwrap_or(""),
            &target.login,
        )?;
        if user_fks.is_empty() {
            tx.finish()?;
            return Ok(UserHistorySnapshotPage::default());
        }

        let (total_count, deleted_count) = count_user_history(&tx, channel_fk, &user_fks)?;

        let page = if limit == 0 {
            HistoryPage {
                has_more: total_count > 0,
                ..HistoryPage::default()
            }
        } else {
            let fetch_limit = i64::try_from(limit.saturating_add(1)).unwrap_or(i64::MAX);
            let mut entry_ids =
                query_user_history_entry_ids(&tx, channel_fk, &user_fks, None, fetch_limit)?;
            let has_more = entry_ids.len() > limit;
            if has_more {
                entry_ids.truncate(limit);
            }
            if entry_ids.is_empty() {
                HistoryPage::default()
            } else {
                let rows = load_raw_entries_by_ids(&tx, &entry_ids)?;
                hydrate_page(&tx, rows, has_more)?
            }
        };

        tx.finish()?;
        Ok(UserHistorySnapshotPage {
            page,
            total_count,
            deleted_count,
        })
    }

    pub fn read_user_history_before(
        &self,
        provider: &str,
        scope: &UserHistoryScope,
        target: &UserHistoryTarget,
        before: UserHistoryBefore<'_>,
        limit: usize,
    ) -> Result<HistoryPage, ChatHistoryError> {
        match before {
            UserHistoryBefore::EntryId(entry_id) => {
                self.read_user_history(provider, scope, target, Some(entry_id), limit)
            }
            UserHistoryBefore::Message {
                kind,
                message_id,
                ts,
                broadcaster_id,
            } => {
                let reader = self.inner.readers.acquire()?;
                if limit == 0 {
                    return Ok(HistoryPage::default());
                }
                let provider = normalize_provider(provider)?;

                let channel_fk = match scope {
                    UserHistoryScope::All => None,
                    UserHistoryScope::Channel {
                        channel_id,
                        channel_login,
                    } => {
                        let Some(fk) = resolve_channel_fk(
                            &reader,
                            &provider,
                            ChannelLookup::new(channel_id, channel_login),
                        )?
                        else {
                            return Ok(HistoryPage::default());
                        };
                        Some(fk)
                    }
                };

                let user_fks = resolve_user_fks(
                    &reader,
                    &provider,
                    target.user_id.as_deref().unwrap_or(""),
                    &target.login,
                )?;
                if user_fks.is_empty() {
                    return Ok(HistoryPage::default());
                }

                let fetch_limit = i64::try_from(limit.saturating_add(1)).unwrap_or(i64::MAX);
                let mut entry_ids = if let Some(entry_id) = resolve_user_entry_id(
                    &reader,
                    &provider,
                    channel_fk,
                    &user_fks,
                    kind,
                    message_id,
                    broadcaster_id,
                )? {
                    query_user_history_entry_ids(
                        &reader,
                        channel_fk,
                        &user_fks,
                        Some(entry_id),
                        fetch_limit,
                    )?
                } else if let Some(ts_ms) = ts.and_then(|raw| schema::parse_ts_ms(raw).ok()) {
                    query_user_history_entry_ids_before_ts(
                        &reader,
                        channel_fk,
                        &user_fks,
                        ts_ms,
                        fetch_limit,
                    )?
                } else {
                    return Ok(HistoryPage::default());
                };

                let has_more = entry_ids.len() > limit;
                if has_more {
                    entry_ids.truncate(limit);
                }
                if entry_ids.is_empty() {
                    return Ok(HistoryPage::default());
                }

                let rows = load_raw_entries_by_ids(&reader, &entry_ids)?;
                hydrate_page(&reader, rows, has_more)
            }
        }
    }

    pub fn stats(&self) -> Result<ChatHistoryStats, ChatHistoryError> {
        let reader = self.inner.readers.acquire()?;
        let Some(path) = self.inner.path.as_deref() else {
            return Err(ChatHistoryError::Unavailable);
        };

        let mut stmt = reader.prepare_cached(
            "SELECT c.provider, c.broadcaster_id, c.login, c.display_name, COUNT(t.entry_id) AS entry_count \
             FROM channels c \
             JOIN timeline_entries t ON t.channel_fk = c.id \
             GROUP BY c.id \
             ORDER BY entry_count DESC, c.provider ASC, c.login ASC",
        )?;
        let channels: Vec<ChannelHistoryStats> = stmt
            .query_map([], |row| {
                let count: i64 = row.get(4)?;
                Ok(ChannelHistoryStats {
                    provider: row.get(0)?,
                    broadcaster_id: row.get(1)?,
                    login: row.get(2)?,
                    display_name: row.get(3)?,
                    entry_count: u64::try_from(count).unwrap_or(0),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        let total_entries = channels.iter().map(|c| c.entry_count).sum();
        let (db_bytes, wal_bytes) = disk_usage_bytes(path);
        Ok(ChatHistoryStats {
            db_bytes,
            wal_bytes,
            total_bytes: db_bytes.saturating_add(wal_bytes),
            total_entries,
            channels,
        })
    }

    pub fn clear_channel(
        &self,
        provider: &str,
        broadcaster_id: &str,
    ) -> Result<ClearHistoryOutcome, ChatHistoryError> {
        let Some(writer_mutex) = self.inner.writer.as_ref() else {
            return Err(ChatHistoryError::Unavailable);
        };
        let provider = normalize_provider(provider)?;
        let broadcaster_id = broadcaster_id.trim();
        if broadcaster_id.is_empty() {
            return Err(ChatHistoryError::InvalidInput(
                "broadcaster_id must not be empty".to_owned(),
            ));
        }

        let (deleted_entries, cleared_login) = {
            let mut conn = writer_mutex.lock().unwrap_or_else(|e| e.into_inner());
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let channel_row: Option<(i64, String)> = tx
                .query_row(
                    "SELECT id, login FROM channels WHERE provider = ?1 AND broadcaster_id = ?2",
                    params![provider, broadcaster_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;

            let (deleted, cleared_login) = if let Some((channel_fk, login)) = channel_row {
                let count: i64 = tx.query_row(
                    "SELECT COUNT(*) FROM timeline_entries WHERE channel_fk = ?1",
                    params![channel_fk],
                    |row| row.get(0),
                )?;
                tx.execute("DELETE FROM channels WHERE id = ?1", params![channel_fk])?;
                let login = (!login.trim().is_empty()).then_some(login);
                (usize::try_from(count).unwrap_or(0), login)
            } else {
                (0, None)
            };
            tx.commit()?;

            if deleted > 0 {
                reclaim_space(&conn, &self.inner.readers);
            }
            (deleted, cleared_login)
        };

        let stats = self.stats()?;
        Ok(ClearHistoryOutcome {
            deleted_entries,
            stats,
            cleared_login,
        })
    }

    pub fn clear_all(&self) -> Result<ClearHistoryOutcome, ChatHistoryError> {
        let Some(writer_mutex) = self.inner.writer.as_ref() else {
            return Err(ChatHistoryError::Unavailable);
        };

        let deleted_entries = {
            let mut conn = writer_mutex.lock().unwrap_or_else(|e| e.into_inner());
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let count: i64 = tx.query_row("SELECT COUNT(*) FROM timeline_entries", [], |row| {
                row.get(0)
            })?;
            tx.execute("DELETE FROM timeline_entries", [])?;
            tx.execute("DELETE FROM channels", [])?;
            tx.execute("DELETE FROM users", [])?;
            tx.execute("DELETE FROM badges", [])?;
            tx.execute("DELETE FROM emotes", [])?;
            tx.commit()?;

            reclaim_space(&conn, &self.inner.readers);
            usize::try_from(count).unwrap_or(0)
        };

        let stats = self.stats()?;
        Ok(ClearHistoryOutcome {
            deleted_entries,
            stats,
            cleared_login: None,
        })
    }
}

fn reclaim_space(conn: &Connection, readers: &super::ReaderPool) {
    if let Err(err) = conn.execute_batch("PRAGMA incremental_vacuum;") {
        warn!("incremental vacuum after chat history clear failed: {err}");
    }
    readers.drain_idle();
    match conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, i64>(2)?,
        ))
    }) {
        Ok((busy, log_frames, checkpointed_frames)) => {
            if busy != 0 {
                debug!(
                    busy,
                    log_frames,
                    checkpointed_frames,
                    "wal checkpoint after chat history clear was busy"
                );
            }
        }
        Err(err) => {
            warn!("wal checkpoint after chat history clear failed: {err}");
        }
    }
}

fn disk_usage_bytes(path: &Path) -> (u64, u64) {
    let db_bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let wal_bytes = std::fs::metadata(append_suffix(path, "-wal"))
        .map(|m| m.len())
        .unwrap_or(0);
    (db_bytes, wal_bytes)
}

fn normalize_provider(provider: &str) -> Result<String, ChatHistoryError> {
    let normalized = provider.trim().to_ascii_lowercase();
    if normalized.is_empty() {
        return Err(ChatHistoryError::InvalidInput(
            "provider must not be empty".to_owned(),
        ));
    }
    Ok(normalized)
}

fn normalize_login(login: &str) -> String {
    login.trim().to_ascii_lowercase()
}

fn insert_entry_in_tx(
    tx: &Transaction<'_>,
    cache: &mut BatchLookupCache,
    provider: &str,
    entry: &ChatTimelineEntry,
) -> Result<bool, ChatHistoryError> {
    let provider = normalize_provider(provider)?;
    match entry {
        ChatTimelineEntry::Chat(msg) => insert_chat_entry_in_tx(tx, cache, &provider, msg),
        ChatTimelineEntry::System(msg) => insert_system_entry_in_tx(tx, &provider, msg),
    }
}

fn insert_chat_entry_in_tx(
    tx: &Transaction<'_>,
    cache: &mut BatchLookupCache,
    provider: &str,
    msg: &ChannelMessage,
) -> Result<bool, ChatHistoryError> {
    let broadcaster_id = msg.broadcaster_user_id.trim();
    if broadcaster_id.is_empty() {
        return Err(ChatHistoryError::InvalidInput(
            "chat message requires broadcaster_user_id".to_owned(),
        ));
    }
    let message_id = msg.message_id.trim();
    if message_id.is_empty() {
        return Err(ChatHistoryError::InvalidInput(
            "chat message requires message_id".to_owned(),
        ));
    }
    let chatter_user_id = msg.chatter_user_id.trim();
    if chatter_user_id.is_empty() {
        return Err(ChatHistoryError::InvalidInput(
            "chat message requires chatter_user_id".to_owned(),
        ));
    }

    let ts_ms = schema::parse_ts_ms(&msg.ts)?;
    let channel_fk = upsert_channel(
        tx,
        provider,
        broadcaster_id,
        &normalize_login(&msg.broadcaster_user_login),
        msg.broadcaster_user_name.trim(),
    )?;
    let author_fk = upsert_user(
        tx,
        provider,
        chatter_user_id,
        &normalize_login(&msg.chatter_user_login),
        msg.chatter_user_name.trim(),
        msg.color.trim(),
    )?;
    let fragments_json = encode_fragments_json(tx, cache, msg)?;
    let message_type = schema::encode_message_type(&msg.message_type);
    let deleted = i64::from(msg.deleted);

    let inserted = {
        let mut stmt = tx.prepare_cached(
            "INSERT OR IGNORE INTO timeline_entries (\
                channel_fk, kind, message_id, ts, ts_ms, author_fk, \
                message_type, text, fragments_json, deleted, system_icon, system_segments_json\
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, NULL, NULL)",
        )?;
        stmt.execute(params![
            channel_fk,
            ENTRY_KIND_CHAT,
            message_id,
            &msg.ts,
            ts_ms,
            author_fk,
            message_type,
            &msg.text,
            fragments_json.as_deref(),
            deleted,
        ])?
    };

    if inserted == 0 {
        return Ok(false);
    }

    let entry_id = tx.last_insert_rowid();
    if !msg.badges.is_empty() {
        let mut badge_stmt = tx.prepare_cached(
            "INSERT INTO entry_badges (entry_id, position, badge_fk, info) \
             VALUES (?1, ?2, ?3, ?4)",
        )?;
        for (position, badge_ref) in msg.badges.iter().enumerate() {
            let badge_fk = upsert_badge(tx, cache, provider, badge_ref)?;
            badge_stmt.execute(params![
                entry_id,
                i64::try_from(position).unwrap_or(i64::MAX),
                badge_fk,
                &badge_ref.info,
            ])?;
        }
    }

    Ok(true)
}

fn insert_system_entry_in_tx(
    tx: &Transaction<'_>,
    provider: &str,
    msg: &SystemMessage,
) -> Result<bool, ChatHistoryError> {
    let broadcaster_id = msg.broadcaster_user_id.trim();
    if broadcaster_id.is_empty() {
        return Err(ChatHistoryError::InvalidInput(
            "system message requires broadcaster_user_id".to_owned(),
        ));
    }
    let message_id = msg.message_id.trim();
    if message_id.is_empty() {
        return Err(ChatHistoryError::InvalidInput(
            "system message requires message_id".to_owned(),
        ));
    }

    let ts_ms = schema::parse_ts_ms(&msg.ts)?;
    let channel_fk = upsert_channel(
        tx,
        provider,
        broadcaster_id,
        &normalize_login(&msg.broadcaster_user_login),
        msg.broadcaster_user_name.trim(),
    )?;
    let text = schema::flatten_system_segments(&msg.segments);
    let system_icon = schema::encode_system_icon(msg.icon);
    let system_segments_json = serde_json::to_string(&msg.segments)?;

    let inserted = {
        let mut stmt = tx.prepare_cached(
            "INSERT OR IGNORE INTO timeline_entries (\
                channel_fk, kind, message_id, ts, ts_ms, author_fk, \
                message_type, text, fragments_json, deleted, system_icon, system_segments_json\
             ) VALUES (?1, ?2, ?3, ?4, ?5, NULL, NULL, ?6, NULL, 0, ?7, ?8)",
        )?;
        stmt.execute(params![
            channel_fk,
            ENTRY_KIND_SYSTEM,
            message_id,
            &msg.ts,
            ts_ms,
            &text,
            system_icon,
            &system_segments_json,
        ])?
    };

    if inserted == 0 {
        return Ok(false);
    }

    let entry_id = tx.last_insert_rowid();
    for segment in &msg.segments {
        if let SystemMessageSegment::User {
            user_id,
            login,
            display_name,
        } = segment
        {
            let user_id = user_id.trim();
            if user_id.is_empty() {
                continue;
            }
            // System notices have no chat color; pass empty so existing user color is preserved.
            let user_fk = upsert_user(
                tx,
                provider,
                user_id,
                &normalize_login(login),
                display_name.trim(),
                "",
            )?;
            let mut join_stmt = tx.prepare_cached(
                "INSERT OR IGNORE INTO system_message_users (entry_id, channel_fk, user_fk) \
                 VALUES (?1, ?2, ?3)",
            )?;
            join_stmt.execute(params![entry_id, channel_fk, user_fk])?;
        }
    }

    Ok(true)
}

fn mark_message_deleted_in_tx(
    tx: &Transaction<'_>,
    provider: &str,
    channel: ChannelLookup<'_>,
    message_id: &str,
) -> Result<usize, ChatHistoryError> {
    let provider = normalize_provider(provider)?;
    let message_id = message_id.trim();
    if message_id.is_empty() {
        return Ok(0);
    }
    let Some(channel_fk) = resolve_channel_fk(tx, &provider, channel)? else {
        return Ok(0);
    };
    let mut stmt = tx.prepare_cached(
        "UPDATE timeline_entries \
         SET deleted = 1 \
         WHERE channel_fk = ?1 AND kind = ?2 AND message_id = ?3 AND deleted = 0",
    )?;
    let updated = stmt.execute(params![channel_fk, ENTRY_KIND_CHAT, message_id])?;
    Ok(updated)
}

fn mark_user_messages_deleted_in_tx(
    tx: &Transaction<'_>,
    provider: &str,
    channel: ChannelLookup<'_>,
    target_user_id: &str,
    target_login: &str,
    up_to_ts_ms: Option<i64>,
) -> Result<usize, ChatHistoryError> {
    let provider = normalize_provider(provider)?;
    let Some(channel_fk) = resolve_channel_fk(tx, &provider, channel)? else {
        return Ok(0);
    };
    let user_fks = resolve_user_fks(tx, &provider, target_user_id, target_login)?;
    if user_fks.is_empty() {
        return Ok(0);
    }

    let mut total_updated = 0;
    for user_fk in user_fks {
        let updated = if let Some(cutoff) = up_to_ts_ms {
            let mut stmt = tx.prepare_cached(
                "UPDATE timeline_entries \
                 SET deleted = 1 \
                 WHERE channel_fk = ?1 AND author_fk = ?2 AND kind = ?3 AND deleted = 0 AND ts_ms <= ?4",
            )?;
            stmt.execute(params![channel_fk, user_fk, ENTRY_KIND_CHAT, cutoff])?
        } else {
            let mut stmt = tx.prepare_cached(
                "UPDATE timeline_entries \
                 SET deleted = 1 \
                 WHERE channel_fk = ?1 AND author_fk = ?2 AND kind = ?3 AND deleted = 0",
            )?;
            stmt.execute(params![channel_fk, user_fk, ENTRY_KIND_CHAT])?
        };
        total_updated += updated;
    }

    Ok(total_updated)
}

fn upsert_channel(
    tx: &Transaction<'_>,
    provider: &str,
    broadcaster_id: &str,
    login: &str,
    display_name: &str,
) -> Result<i64, ChatHistoryError> {
    let existing: Option<(i64, String, String)> = {
        let mut stmt = tx.prepare_cached(
            "SELECT id, login, display_name FROM channels WHERE provider = ?1 AND broadcaster_id = ?2",
        )?;
        stmt.query_row(params![provider, broadcaster_id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .optional()?
    };

    if let Some((id, current_login, current_display)) = existing {
        let next_login = if !login.is_empty() {
            login
        } else {
            current_login.as_str()
        };
        let next_display = if !display_name.is_empty() {
            display_name
        } else {
            current_display.as_str()
        };
        if next_login != current_login || next_display != current_display {
            let mut stmt = tx.prepare_cached(
                "UPDATE channels SET login = ?1, display_name = ?2 WHERE id = ?3",
            )?;
            stmt.execute(params![next_login, next_display, id])?;
        }
        return Ok(id);
    }

    let mut stmt = tx.prepare_cached(
        "INSERT INTO channels (provider, broadcaster_id, login, display_name) \
         VALUES (?1, ?2, ?3, ?4) \
         RETURNING id",
    )?;
    let id: i64 = stmt.query_row(
        params![provider, broadcaster_id, login, display_name],
        |row| row.get(0),
    )?;
    Ok(id)
}

fn upsert_user(
    tx: &Transaction<'_>,
    provider: &str,
    user_id: &str,
    login: &str,
    display_name: &str,
    color: &str,
) -> Result<i64, ChatHistoryError> {
    let existing: Option<(i64, String, String, String)> = {
        let mut stmt = tx.prepare_cached(
            "SELECT id, login, display_name, color FROM users WHERE provider = ?1 AND user_id = ?2",
        )?;
        stmt.query_row(params![provider, user_id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .optional()?
    };

    if let Some((id, current_login, current_display, current_color)) = existing {
        let next_login = if !login.is_empty() {
            login
        } else {
            current_login.as_str()
        };
        let next_display = if !display_name.is_empty() {
            display_name
        } else {
            current_display.as_str()
        };
        let next_color = if !color.is_empty() {
            color
        } else {
            current_color.as_str()
        };
        if next_login != current_login
            || next_display != current_display
            || next_color != current_color
        {
            let mut stmt = tx.prepare_cached(
                "UPDATE users SET login = ?1, display_name = ?2, color = ?3 WHERE id = ?4",
            )?;
            stmt.execute(params![next_login, next_display, next_color, id])?;
        }
        return Ok(id);
    }

    let mut stmt = tx.prepare_cached(
        "INSERT INTO users (provider, user_id, login, display_name, color) \
         VALUES (?1, ?2, ?3, ?4, ?5) \
         RETURNING id",
    )?;
    let id: i64 = stmt.query_row(
        params![provider, user_id, login, display_name, color],
        |row| row.get(0),
    )?;
    Ok(id)
}

fn upsert_badge(
    tx: &Transaction<'_>,
    cache: &mut BatchLookupCache,
    provider: &str,
    badge_ref: &BadgeRef,
) -> Result<i64, ChatHistoryError> {
    let key = (
        provider.to_owned(),
        badge_ref.set_id.clone(),
        badge_ref.id.clone(),
        Arc::clone(&badge_ref.badge),
    );
    if let Some(&id) = cache.badges.get(&key) {
        return Ok(id);
    }

    let badge = badge_ref.badge.as_ref();
    let existing: Option<i64> = {
        let mut stmt = tx.prepare_cached(
            "SELECT id FROM badges \
             WHERE provider = ?1 AND ref_set_id = ?2 AND ref_version_id = ?3 \
               AND badge_set_id = ?4 AND badge_version_id = ?5 \
               AND image_url_1x = ?6 AND image_url_2x = ?7 AND image_url_4x = ?8 \
               AND title = ?9 AND description = ?10",
        )?;
        stmt.query_row(
            params![
                provider,
                &badge_ref.set_id,
                &badge_ref.id,
                &badge.set_id,
                &badge.id,
                &badge.image_url_1x,
                &badge.image_url_2x,
                &badge.image_url_4x,
                &badge.title,
                &badge.description,
            ],
            |row| row.get(0),
        )
        .optional()?
    };

    let id = if let Some(id) = existing {
        id
    } else {
        let mut stmt = tx.prepare_cached(
            "INSERT INTO badges (\
                provider, ref_set_id, ref_version_id, badge_set_id, badge_version_id, \
                image_url_1x, image_url_2x, image_url_4x, title, description\
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10) \
             RETURNING id",
        )?;
        stmt.query_row(
            params![
                provider,
                &badge_ref.set_id,
                &badge_ref.id,
                &badge.set_id,
                &badge.id,
                &badge.image_url_1x,
                &badge.image_url_2x,
                &badge.image_url_4x,
                &badge.title,
                &badge.description,
            ],
            |row| row.get(0),
        )?
    };

    cache.badges.insert(key, id);
    Ok(id)
}

fn upsert_emote(
    tx: &Transaction<'_>,
    cache: &mut BatchLookupCache,
    emote: &Arc<Emote>,
) -> Result<i64, ChatHistoryError> {
    if let Some(&id) = cache.emotes.get(emote) {
        return Ok(id);
    }

    let format_json = serde_json::to_string(&emote.format)?;
    let scale_json = serde_json::to_string(&emote.scale)?;
    let theme_mode_json = serde_json::to_string(&emote.theme_mode)?;

    let existing: Option<i64> = {
        let mut stmt = tx.prepare_cached(
            "SELECT id FROM emotes \
             WHERE provider = ?1 AND emote_id = ?2 AND name = ?3 AND tier = ?4 \
               AND emote_type = ?5 AND emote_set_id = ?6 \
               AND format_json = ?7 AND scale_json = ?8 AND theme_mode_json = ?9 \
               AND url = ?10 AND scope = ?11",
        )?;
        stmt.query_row(
            params![
                &emote.provider,
                &emote.id,
                &emote.name,
                &emote.tier,
                &emote.emote_type,
                &emote.emote_set_id,
                &format_json,
                &scale_json,
                &theme_mode_json,
                &emote.url,
                &emote.scope,
            ],
            |row| row.get(0),
        )
        .optional()?
    };

    let id = if let Some(id) = existing {
        id
    } else {
        let mut stmt = tx.prepare_cached(
            "INSERT INTO emotes (\
                provider, emote_id, name, tier, emote_type, emote_set_id, \
                format_json, scale_json, theme_mode_json, url, scope\
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11) \
             RETURNING id",
        )?;
        stmt.query_row(
            params![
                &emote.provider,
                &emote.id,
                &emote.name,
                &emote.tier,
                &emote.emote_type,
                &emote.emote_set_id,
                &format_json,
                &scale_json,
                &theme_mode_json,
                &emote.url,
                &emote.scope,
            ],
            |row| row.get(0),
        )?
    };

    cache.emotes.insert(Arc::clone(emote), id);
    Ok(id)
}

fn encode_fragments_json(
    tx: &Transaction<'_>,
    cache: &mut BatchLookupCache,
    msg: &ChannelMessage,
) -> Result<Option<String>, ChatHistoryError> {
    if schema::is_plain_text_fragments(&msg.text, &msg.fragments) {
        return Ok(None);
    }

    let mut compact = Vec::with_capacity(msg.fragments.len());
    for fragment in &msg.fragments {
        match fragment {
            Fragment::Text(f) => compact.push(CompactFragment::Text { v: f.text.clone() }),
            Fragment::Emote(f) => {
                let id = upsert_emote(tx, cache, &f.emote)?;
                compact.push(CompactFragment::Emote { id });
            }
            Fragment::Cheer(f) => compact.push(CompactFragment::Cheer { v: f.text.clone() }),
            Fragment::Mention(f) => compact.push(CompactFragment::Mention {
                v: f.text.clone(),
                l: f.login.clone(),
                u: f.user_id.clone(),
                d: f.display_name.clone(),
            }),
        }
    }
    Ok(Some(serde_json::to_string(&compact)?))
}

fn resolve_room_entry_id(
    conn: &Connection,
    channel_fk: i64,
    kind: HistoryEntryKind,
    message_id: &str,
) -> Result<Option<i64>, ChatHistoryError> {
    let message_id = message_id.trim();
    if message_id.is_empty() {
        return Ok(None);
    }
    let kind_code = match kind {
        HistoryEntryKind::Chat => ENTRY_KIND_CHAT,
        HistoryEntryKind::System => ENTRY_KIND_SYSTEM,
    };
    let mut stmt = conn.prepare_cached(
        "SELECT entry_id FROM timeline_entries \
         WHERE channel_fk = ?1 AND kind = ?2 AND message_id = ?3",
    )?;
    Ok(stmt
        .query_row(params![channel_fk, kind_code, message_id], |row| row.get(0))
        .optional()?)
}

fn has_room_entry_before_id(
    conn: &Connection,
    channel_fk: i64,
    entry_id: i64,
) -> Result<bool, ChatHistoryError> {
    let mut stmt = conn.prepare_cached(
        "SELECT EXISTS(\
            SELECT 1 FROM timeline_entries \
            WHERE channel_fk = ?1 AND entry_id < ?2\
         )",
    )?;
    let exists: i64 = stmt.query_row(params![channel_fk, entry_id], |row| row.get(0))?;
    Ok(exists != 0)
}

fn resolve_channel_fk(
    conn: &Connection,
    provider: &str,
    channel: ChannelLookup<'_>,
) -> Result<Option<i64>, ChatHistoryError> {
    let broadcaster_id = channel.broadcaster_id.trim();
    if !broadcaster_id.is_empty() {
        let mut stmt = conn.prepare_cached(
            "SELECT id FROM channels WHERE provider = ?1 AND broadcaster_id = ?2",
        )?;
        return Ok(stmt
            .query_row(params![provider, broadcaster_id], |row| row.get(0))
            .optional()?);
    }
    let login = channel.login.trim();
    if !login.is_empty() {
        let mut stmt = conn.prepare_cached(
            "SELECT id FROM channels WHERE provider = ?1 AND login = ?2 COLLATE NOCASE",
        )?;
        return Ok(stmt
            .query_row(params![provider, login], |row| row.get(0))
            .optional()?);
    }
    Ok(None)
}

fn resolve_user_fks(
    conn: &Connection,
    provider: &str,
    user_id: &str,
    login: &str,
) -> Result<Vec<i64>, ChatHistoryError> {
    let user_id = user_id.trim();
    if !user_id.is_empty() {
        let mut stmt =
            conn.prepare_cached("SELECT id FROM users WHERE provider = ?1 AND user_id = ?2")?;
        return Ok(stmt
            .query_row(params![provider, user_id], |row| row.get(0))
            .optional()?
            .into_iter()
            .collect());
    }
    let login = login.trim();
    if !login.is_empty() {
        let mut stmt = conn.prepare_cached(
            "SELECT id FROM users WHERE provider = ?1 AND login = ?2 COLLATE NOCASE",
        )?;
        let rows = stmt
            .query_map(params![provider, login], |row| row.get(0))?
            .collect::<rusqlite::Result<Vec<i64>>>()?;
        return Ok(rows);
    }
    Ok(Vec::new())
}

fn query_user_history_entry_ids(
    conn: &Connection,
    channel_fk: Option<i64>,
    user_fks: &[i64],
    before_cursor: Option<i64>,
    fetch_limit: i64,
) -> Result<Vec<i64>, ChatHistoryError> {
    let mut values: Vec<Value> = Vec::new();
    let channel_param = channel_fk.map(|fk| {
        values.push(Value::Integer(fk));
        values.len()
    });
    let user_start = values.len() + 1;
    for &user_fk in user_fks {
        values.push(Value::Integer(user_fk));
    }
    let user_placeholders = sql_placeholders(user_start, user_fks.len());
    let before_param = before_cursor.map(|cursor| {
        values.push(Value::Integer(cursor));
        values.len()
    });
    values.push(Value::Integer(fetch_limit));
    let limit_param = values.len();

    let mut chat_where = Vec::new();
    let mut sys_where = Vec::new();
    if let Some(ch) = channel_param {
        chat_where.push(format!("channel_fk = ?{ch}"));
        sys_where.push(format!("channel_fk = ?{ch}"));
    }
    chat_where.push(format!("author_fk IN ({user_placeholders})"));
    chat_where.push("author_fk IS NOT NULL".to_owned());
    sys_where.push(format!("user_fk IN ({user_placeholders})"));
    if let Some(before) = before_param {
        chat_where.push(format!("entry_id < ?{before}"));
        sys_where.push(format!("entry_id < ?{before}"));
    }

    let sql = format!(
        "SELECT entry_id FROM timeline_entries WHERE {} \
         UNION \
         SELECT entry_id FROM system_message_users WHERE {} \
         ORDER BY 1 DESC \
         LIMIT ?{limit_param}",
        chat_where.join(" AND "),
        sys_where.join(" AND "),
    );

    let mut stmt = conn.prepare(&sql)?;
    let ids = stmt
        .query_map(params_from_iter(values), |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<i64>>>()?;
    Ok(ids)
}

fn count_user_history(
    conn: &Connection,
    channel_fk: Option<i64>,
    user_fks: &[i64],
) -> Result<(u64, u64), ChatHistoryError> {
    let mut values: Vec<Value> = Vec::new();
    let channel_param = channel_fk.map(|fk| {
        values.push(Value::Integer(fk));
        values.len()
    });
    let user_start = values.len() + 1;
    for &user_fk in user_fks {
        values.push(Value::Integer(user_fk));
    }
    let user_placeholders = sql_placeholders(user_start, user_fks.len());

    let mut chat_where = Vec::new();
    let mut sys_where = Vec::new();
    if let Some(ch) = channel_param {
        chat_where.push(format!("channel_fk = ?{ch}"));
        sys_where.push(format!("channel_fk = ?{ch}"));
    }
    chat_where.push(format!("author_fk IN ({user_placeholders})"));
    chat_where.push("author_fk IS NOT NULL".to_owned());
    sys_where.push(format!("user_fk IN ({user_placeholders})"));

    let chat_sql = format!(
        "SELECT COUNT(*), COALESCE(SUM(deleted), 0) FROM timeline_entries WHERE {}",
        chat_where.join(" AND ")
    );
    let (chat_count, deleted_count): (i64, i64) = {
        let mut stmt = conn.prepare(&chat_sql)?;
        stmt.query_row(params_from_iter(values.iter().cloned()), |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?
    };

    let sys_sql = format!(
        "SELECT COUNT(DISTINCT entry_id) FROM system_message_users WHERE {}",
        sys_where.join(" AND ")
    );
    let sys_count: i64 = {
        let mut stmt = conn.prepare(&sys_sql)?;
        stmt.query_row(params_from_iter(values), |row| row.get(0))?
    };

    let total = u64::try_from(chat_count)
        .unwrap_or(0)
        .saturating_add(u64::try_from(sys_count).unwrap_or(0));
    let deleted = u64::try_from(deleted_count).unwrap_or(0);
    Ok((total, deleted))
}

fn resolve_user_entry_id(
    conn: &Connection,
    provider: &str,
    channel_fk: Option<i64>,
    user_fks: &[i64],
    kind: HistoryEntryKind,
    message_id: &str,
    broadcaster_id: Option<&str>,
) -> Result<Option<i64>, ChatHistoryError> {
    let message_id = message_id.trim();
    if message_id.is_empty() {
        return Ok(None);
    }
    if let Some(ch) = channel_fk {
        return resolve_room_entry_id(conn, ch, kind, message_id);
    }
    if let Some(bid) = broadcaster_id.map(str::trim).filter(|bid| !bid.is_empty()) {
        if let Some(ch) = resolve_channel_fk(conn, provider, ChannelLookup::by_id(bid))? {
            return resolve_room_entry_id(conn, ch, kind, message_id);
        }
    }

    let mut values: Vec<Value> = Vec::with_capacity(user_fks.len() + 2);
    let user_placeholders = sql_placeholders(1, user_fks.len());
    for &user_fk in user_fks {
        values.push(Value::Integer(user_fk));
    }
    let kind_param = values.len() + 1;
    let kind_code = match kind {
        HistoryEntryKind::Chat => ENTRY_KIND_CHAT,
        HistoryEntryKind::System => ENTRY_KIND_SYSTEM,
    };
    values.push(Value::Integer(kind_code));
    let msg_param = values.len() + 1;
    values.push(Value::Text(message_id.to_owned()));

    let sql = match kind {
        HistoryEntryKind::Chat => format!(
            "SELECT entry_id FROM timeline_entries \
             WHERE author_fk IN ({user_placeholders}) \
               AND author_fk IS NOT NULL \
               AND kind = ?{kind_param} \
               AND message_id = ?{msg_param} \
             ORDER BY entry_id DESC LIMIT 1"
        ),
        HistoryEntryKind::System => format!(
            "SELECT t.entry_id FROM system_message_users s \
             JOIN timeline_entries t ON t.entry_id = s.entry_id \
             WHERE s.user_fk IN ({user_placeholders}) \
               AND t.kind = ?{kind_param} \
               AND t.message_id = ?{msg_param} \
             ORDER BY t.entry_id DESC LIMIT 1"
        ),
    };
    let mut stmt = conn.prepare(&sql)?;
    Ok(stmt
        .query_row(params_from_iter(values), |row| row.get(0))
        .optional()?)
}

fn query_user_history_entry_ids_before_ts(
    conn: &Connection,
    channel_fk: Option<i64>,
    user_fks: &[i64],
    ts_ms: i64,
    fetch_limit: i64,
) -> Result<Vec<i64>, ChatHistoryError> {
    let mut values: Vec<Value> = Vec::new();
    let channel_param = channel_fk.map(|fk| {
        values.push(Value::Integer(fk));
        values.len()
    });
    let user_start = values.len() + 1;
    for &user_fk in user_fks {
        values.push(Value::Integer(user_fk));
    }
    let user_placeholders = sql_placeholders(user_start, user_fks.len());
    values.push(Value::Integer(ts_ms));
    let ts_param = values.len();
    values.push(Value::Integer(fetch_limit));
    let limit_param = values.len();

    let mut chat_where = Vec::new();
    let mut sys_where = Vec::new();
    if let Some(ch) = channel_param {
        chat_where.push(format!("channel_fk = ?{ch}"));
        sys_where.push(format!("s.channel_fk = ?{ch}"));
    }
    chat_where.push(format!("author_fk IN ({user_placeholders})"));
    chat_where.push("author_fk IS NOT NULL".to_owned());
    chat_where.push(format!("ts_ms <= ?{ts_param}"));
    sys_where.push(format!("s.user_fk IN ({user_placeholders})"));
    sys_where.push(format!("t.ts_ms <= ?{ts_param}"));

    let sql = format!(
        "SELECT entry_id FROM timeline_entries WHERE {} \
         UNION \
         SELECT s.entry_id FROM system_message_users s \
         JOIN timeline_entries t ON t.entry_id = s.entry_id \
         WHERE {} \
         ORDER BY 1 DESC \
         LIMIT ?{limit_param}",
        chat_where.join(" AND "),
        sys_where.join(" AND "),
    );

    let mut stmt = conn.prepare(&sql)?;
    let ids = stmt
        .query_map(params_from_iter(values), |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<i64>>>()?;
    Ok(ids)
}

fn load_raw_entries_by_ids(
    conn: &Connection,
    entry_ids: &[i64],
) -> Result<Vec<RawEntryRow>, ChatHistoryError> {
    let placeholders = sql_placeholders(1, entry_ids.len());
    let sql = format!(
        "SELECT \
            t.entry_id, t.kind, t.message_id, t.ts, \
            c.broadcaster_id, c.login, c.display_name, \
            u.user_id, u.login, u.display_name, u.color, \
            t.message_type, t.text, t.fragments_json, t.deleted, \
            t.system_icon, t.system_segments_json \
         FROM timeline_entries t \
         JOIN channels c ON c.id = t.channel_fk \
         LEFT JOIN users u ON u.id = t.author_fk \
         WHERE t.entry_id IN ({placeholders}) \
         ORDER BY t.entry_id DESC"
    );
    let mut stmt = conn.prepare(&sql)?;
    let values = entry_ids.iter().copied().map(Value::Integer);
    let rows = stmt
        .query_map(params_from_iter(values), map_raw_entry_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

fn map_raw_entry_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<RawEntryRow> {
    let deleted_int: i64 = row.get(14)?;
    Ok(RawEntryRow {
        entry_id: row.get(0)?,
        kind: row.get(1)?,
        message_id: row.get(2)?,
        ts: row.get(3)?,
        broadcaster_id: row.get(4)?,
        broadcaster_login: row.get(5)?,
        broadcaster_name: row.get(6)?,
        chatter_user_id: row.get(7)?,
        chatter_user_login: row.get(8)?,
        chatter_user_name: row.get(9)?,
        chatter_color: row.get(10)?,
        message_type: row.get(11)?,
        text: row.get(12)?,
        fragments_json: row.get(13)?,
        deleted: deleted_int != 0,
        system_icon: row.get(15)?,
        system_segments_json: row.get(16)?,
    })
}

fn hydrate_page(
    conn: &Connection,
    rows: Vec<RawEntryRow>,
    has_more: bool,
) -> Result<HistoryPage, ChatHistoryError> {
    if rows.is_empty() {
        return Ok(HistoryPage {
            entries: Vec::new(),
            oldest_cursor: None,
            newest_cursor: None,
            has_more: false,
        });
    }

    let chat_entry_ids: Vec<i64> = rows
        .iter()
        .filter(|row| row.kind == ENTRY_KIND_CHAT)
        .map(|row| row.entry_id)
        .collect();
    let mut badges_by_entry = load_badges_for_entries(conn, &chat_entry_ids)?;

    let mut parsed_fragments: HashMap<i64, Vec<CompactFragment>> = HashMap::new();
    let mut emote_ids: HashSet<i64> = HashSet::new();
    for row in &rows {
        if row.kind != ENTRY_KIND_CHAT {
            continue;
        }
        if let Some(raw) = row.fragments_json.as_deref() {
            let items: Vec<CompactFragment> = serde_json::from_str(raw)?;
            for item in &items {
                if let CompactFragment::Emote { id } = item {
                    emote_ids.insert(*id);
                }
            }
            parsed_fragments.insert(row.entry_id, items);
        }
    }

    let emotes_by_id = load_emotes_by_ids(conn, &emote_ids)?;

    let mut entries = Vec::with_capacity(rows.len());
    for row in rows.into_iter().rev() {
        let entry_id = row.entry_id;
        let entry = match row.kind {
            ENTRY_KIND_CHAT => {
                let fragments = match parsed_fragments.remove(&entry_id) {
                    Some(items) => schema::decode_compact_fragments(items, &emotes_by_id)?,
                    None => schema::decode_plain_fragments(&row.text),
                };
                let badges = badges_by_entry.remove(&entry_id).unwrap_or_default();
                ChatTimelineEntry::Chat(ChannelMessage {
                    ts: row.ts,
                    formatted_time: String::new(),
                    timestamp_generation: 0,
                    broadcaster_user_id: row.broadcaster_id,
                    broadcaster_user_name: row.broadcaster_name,
                    broadcaster_user_login: row.broadcaster_login,
                    chatter_user_id: row.chatter_user_id.unwrap_or_default(),
                    chatter_user_name: row.chatter_user_name.unwrap_or_default(),
                    chatter_user_login: row.chatter_user_login.unwrap_or_default(),
                    message_id: row.message_id,
                    text: row.text,
                    fragments,
                    message_type: schema::decode_message_type(row.message_type.unwrap_or(0)),
                    badges,
                    color: row.chatter_color.unwrap_or_default(),
                    translation: None,
                    index: 0,
                    channel_sequence: 0,
                    mentions_current_user: false,
                    deleted: row.deleted,
                })
            }
            ENTRY_KIND_SYSTEM => {
                let segments: Vec<SystemMessageSegment> = match row.system_segments_json.as_deref()
                {
                    Some(raw) => serde_json::from_str(raw)?,
                    None => Vec::new(),
                };
                ChatTimelineEntry::System(SystemMessage {
                    index: 0,
                    ts: row.ts,
                    formatted_time: String::new(),
                    timestamp_generation: 0,
                    message_id: row.message_id,
                    broadcaster_user_id: row.broadcaster_id,
                    broadcaster_user_login: row.broadcaster_login,
                    broadcaster_user_name: row.broadcaster_name,
                    segments,
                    icon: schema::decode_system_icon(row.system_icon),
                })
            }
            other => {
                return Err(ChatHistoryError::InvalidInput(format!(
                    "unknown timeline entry kind {other}"
                )));
            }
        };

        entries.push(PersistedTimelineEntry { entry_id, entry });
    }

    let oldest_cursor = entries.first().map(|item| item.entry_id);
    let newest_cursor = entries.last().map(|item| item.entry_id);
    Ok(HistoryPage {
        entries,
        oldest_cursor,
        newest_cursor,
        has_more,
    })
}

fn load_badges_for_entries(
    conn: &Connection,
    entry_ids: &[i64],
) -> Result<HashMap<i64, Vec<Arc<BadgeRef>>>, ChatHistoryError> {
    if entry_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let placeholders = sql_placeholders(1, entry_ids.len());
    let sql = format!(
        "SELECT \
            eb.entry_id, eb.info, \
            b.ref_set_id, b.ref_version_id, \
            b.badge_set_id, b.badge_version_id, \
            b.image_url_1x, b.image_url_2x, b.image_url_4x, b.title, b.description \
         FROM entry_badges eb \
         JOIN badges b ON b.id = eb.badge_fk \
         WHERE eb.entry_id IN ({placeholders}) \
         ORDER BY eb.entry_id ASC, eb.position ASC"
    );
    let mut stmt = conn.prepare(&sql)?;
    let values = entry_ids.iter().copied().map(Value::Integer);
    let mut map: HashMap<i64, Vec<Arc<BadgeRef>>> = HashMap::new();
    let rows = stmt.query_map(params_from_iter(values), |row| {
        let entry_id: i64 = row.get(0)?;
        let info: String = row.get(1)?;
        let ref_set_id: String = row.get(2)?;
        let ref_version_id: String = row.get(3)?;
        let badge = intern_badge(Badge {
            set_id: row.get(4)?,
            id: row.get(5)?,
            image_url_1x: row.get(6)?,
            image_url_2x: row.get(7)?,
            image_url_4x: row.get(8)?,
            title: row.get(9)?,
            description: row.get(10)?,
        });
        let badge_ref = intern_badge_ref(BadgeRef {
            set_id: ref_set_id,
            id: ref_version_id,
            info,
            badge,
        });
        Ok((entry_id, badge_ref))
    })?;

    for row in rows {
        let (entry_id, badge_ref) = row?;
        map.entry(entry_id).or_default().push(badge_ref);
    }
    Ok(map)
}

fn load_emotes_by_ids(
    conn: &Connection,
    emote_ids: &HashSet<i64>,
) -> Result<HashMap<i64, Arc<Emote>>, ChatHistoryError> {
    if emote_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let ids: Vec<i64> = emote_ids.iter().copied().collect();
    let placeholders = sql_placeholders(1, ids.len());
    let sql = format!(
        "SELECT \
            id, provider, emote_id, name, tier, emote_type, emote_set_id, \
            format_json, scale_json, theme_mode_json, url, scope \
         FROM emotes \
         WHERE id IN ({placeholders})"
    );
    let mut stmt = conn.prepare(&sql)?;
    let values = ids.into_iter().map(Value::Integer);
    let mut map = HashMap::with_capacity(emote_ids.len());
    let rows = stmt.query_map(params_from_iter(values), |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, String>(5)?,
            row.get::<_, String>(6)?,
            row.get::<_, String>(7)?,
            row.get::<_, String>(8)?,
            row.get::<_, String>(9)?,
            row.get::<_, String>(10)?,
            row.get::<_, String>(11)?,
        ))
    })?;

    for row in rows {
        let (
            id,
            provider,
            emote_id,
            name,
            tier,
            emote_type,
            emote_set_id,
            format_json,
            scale_json,
            theme_mode_json,
            url,
            scope,
        ) = row?;
        let emote = intern_emote(Emote {
            id: emote_id,
            name,
            tier,
            emote_type,
            emote_set_id,
            format: serde_json::from_str(&format_json)?,
            scale: serde_json::from_str(&scale_json)?,
            theme_mode: serde_json::from_str(&theme_mode_json)?,
            url,
            provider,
            scope,
        });
        map.insert(id, emote);
    }
    Ok(map)
}

fn sql_placeholders(start_idx: usize, count: usize) -> String {
    (start_idx..start_idx + count)
        .map(|idx| format!("?{idx}"))
        .collect::<Vec<_>>()
        .join(", ")
}
