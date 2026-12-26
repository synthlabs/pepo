use std::collections::HashMap;
use std::sync::Arc;

use rusqlite::{Connection, TransactionBehavior};
use serde::{Deserialize, Serialize};

use crate::chat::timeline::{SystemMessageIcon, SystemMessageSegment};
use crate::emote::Emote;
use crate::message::{CheerFragment, EmoteFragment, Fragment, MentionFragment, TextFragment};
use crate::types::ChannelMessageType;

use super::ChatHistoryError;

pub(crate) const CURRENT_SCHEMA_VERSION: u32 = 1;
pub(crate) const ENTRY_KIND_CHAT: i64 = 0;
pub(crate) const ENTRY_KIND_SYSTEM: i64 = 1;

pub(crate) const WRITER_PRAGMAS: &str = r#"
PRAGMA auto_vacuum = INCREMENTAL;
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA busy_timeout = 5000;
PRAGMA foreign_keys = ON;
PRAGMA cache_size = -2048;
PRAGMA temp_store = FILE;
"#;

pub(crate) const READER_PRAGMAS: &str = r#"
PRAGMA busy_timeout = 5000;
PRAGMA query_only = ON;
PRAGMA cache_size = -1024;
PRAGMA temp_store = FILE;
"#;

const MIGRATION_V1_SQL: &str = r#"
CREATE TABLE channels (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    provider TEXT NOT NULL,
    broadcaster_id TEXT NOT NULL,
    login TEXT NOT NULL,
    display_name TEXT NOT NULL,
    UNIQUE (provider, broadcaster_id)
);

CREATE INDEX idx_channels_provider_login
    ON channels (provider, login COLLATE NOCASE);

CREATE TABLE users (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    provider TEXT NOT NULL,
    user_id TEXT NOT NULL,
    login TEXT NOT NULL,
    display_name TEXT NOT NULL,
    color TEXT NOT NULL,
    UNIQUE (provider, user_id)
);

CREATE INDEX idx_users_provider_login
    ON users (provider, login COLLATE NOCASE);

CREATE TABLE badges (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    provider TEXT NOT NULL,
    ref_set_id TEXT NOT NULL,
    ref_version_id TEXT NOT NULL,
    badge_set_id TEXT NOT NULL,
    badge_version_id TEXT NOT NULL,
    image_url_1x TEXT NOT NULL,
    image_url_2x TEXT NOT NULL,
    image_url_4x TEXT NOT NULL,
    title TEXT NOT NULL,
    description TEXT NOT NULL,
    UNIQUE (
        provider,
        ref_set_id,
        ref_version_id,
        badge_set_id,
        badge_version_id,
        image_url_1x,
        image_url_2x,
        image_url_4x,
        title,
        description
    )
);

CREATE TABLE emotes (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    provider TEXT NOT NULL,
    emote_id TEXT NOT NULL,
    name TEXT NOT NULL,
    tier TEXT NOT NULL,
    emote_type TEXT NOT NULL,
    emote_set_id TEXT NOT NULL,
    format_json TEXT NOT NULL,
    scale_json TEXT NOT NULL,
    theme_mode_json TEXT NOT NULL,
    url TEXT NOT NULL,
    scope TEXT NOT NULL,
    UNIQUE (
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
        scope
    )
);

CREATE TABLE timeline_entries (
    entry_id INTEGER PRIMARY KEY AUTOINCREMENT,
    channel_fk INTEGER NOT NULL REFERENCES channels(id) ON DELETE CASCADE,
    kind INTEGER NOT NULL CHECK (kind IN (0, 1)),
    message_id TEXT NOT NULL,
    ts TEXT NOT NULL,
    ts_ms INTEGER NOT NULL,
    author_fk INTEGER REFERENCES users(id),
    message_type INTEGER,
    text TEXT NOT NULL,
    fragments_json TEXT,
    deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0, 1)),
    system_icon INTEGER,
    system_segments_json TEXT,
    UNIQUE (channel_fk, kind, message_id)
);

CREATE INDEX idx_timeline_channel_entry
    ON timeline_entries (channel_fk, entry_id DESC);

CREATE INDEX idx_timeline_channel_author_entry
    ON timeline_entries (channel_fk, author_fk, entry_id DESC)
    WHERE author_fk IS NOT NULL;

CREATE INDEX idx_timeline_author_entry
    ON timeline_entries (author_fk, entry_id DESC)
    WHERE author_fk IS NOT NULL;

CREATE TABLE entry_badges (
    entry_id INTEGER NOT NULL REFERENCES timeline_entries(entry_id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    badge_fk INTEGER NOT NULL REFERENCES badges(id),
    info TEXT NOT NULL,
    PRIMARY KEY (entry_id, position)
) WITHOUT ROWID;

CREATE TABLE system_message_users (
    entry_id INTEGER NOT NULL REFERENCES timeline_entries(entry_id) ON DELETE CASCADE,
    channel_fk INTEGER NOT NULL REFERENCES channels(id) ON DELETE CASCADE,
    user_fk INTEGER NOT NULL REFERENCES users(id),
    PRIMARY KEY (entry_id, user_fk)
) WITHOUT ROWID;

CREATE INDEX idx_sys_users_channel_user_entry
    ON system_message_users (channel_fk, user_fk, entry_id DESC);

CREATE INDEX idx_sys_users_user_entry
    ON system_message_users (user_fk, entry_id DESC);

PRAGMA user_version = 1;
"#;

pub(crate) fn init_and_migrate(conn: &mut Connection) -> Result<(), ChatHistoryError> {
    conn.execute_batch(WRITER_PRAGMAS)?;
    let version: u32 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    match version {
        0 => {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            tx.execute_batch(MIGRATION_V1_SQL)?;
            tx.commit()?;
            Ok(())
        }
        CURRENT_SCHEMA_VERSION => Ok(()),
        found => Err(ChatHistoryError::UnsupportedSchemaVersion {
            found,
            supported: CURRENT_SCHEMA_VERSION,
        }),
    }
}

pub(crate) fn encode_message_type(kind: &ChannelMessageType) -> i64 {
    match kind {
        ChannelMessageType::Unknown => 0,
        ChannelMessageType::Text => 1,
        ChannelMessageType::ChannelPointsHighlighted => 2,
        ChannelMessageType::ChannelPointsSubOnly => 3,
        ChannelMessageType::UserIntro => 4,
        ChannelMessageType::PowerUpsGigantifiedEmote => 5,
        ChannelMessageType::PowerUpsMessageEffect => 6,
    }
}

pub(crate) fn decode_message_type(code: i64) -> ChannelMessageType {
    match code {
        1 => ChannelMessageType::Text,
        2 => ChannelMessageType::ChannelPointsHighlighted,
        3 => ChannelMessageType::ChannelPointsSubOnly,
        4 => ChannelMessageType::UserIntro,
        5 => ChannelMessageType::PowerUpsGigantifiedEmote,
        6 => ChannelMessageType::PowerUpsMessageEffect,
        _ => ChannelMessageType::Unknown,
    }
}

pub(crate) fn encode_system_icon(icon: Option<SystemMessageIcon>) -> Option<i64> {
    icon.map(|icon| match icon {
        SystemMessageIcon::Info => 1,
        SystemMessageIcon::Shield => 2,
        SystemMessageIcon::Clock => 3,
        SystemMessageIcon::Success => 4,
        SystemMessageIcon::Warning => 5,
        SystemMessageIcon::Error => 6,
    })
}

pub(crate) fn decode_system_icon(code: Option<i64>) -> Option<SystemMessageIcon> {
    match code {
        Some(1) => Some(SystemMessageIcon::Info),
        Some(2) => Some(SystemMessageIcon::Shield),
        Some(3) => Some(SystemMessageIcon::Clock),
        Some(4) => Some(SystemMessageIcon::Success),
        Some(5) => Some(SystemMessageIcon::Warning),
        Some(6) => Some(SystemMessageIcon::Error),
        _ => None,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "k")]
pub(crate) enum CompactFragment {
    #[serde(rename = "t")]
    Text { v: String },
    #[serde(rename = "e")]
    Emote { id: i64 },
    #[serde(rename = "c")]
    Cheer { v: String },
    #[serde(rename = "m")]
    Mention {
        v: String,
        l: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        u: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        d: Option<String>,
    },
}

pub(crate) fn is_plain_text_fragments(text: &str, fragments: &[Fragment]) -> bool {
    match fragments {
        [] => text.is_empty(),
        [Fragment::Text(fragment)] => fragment.index == 0 && fragment.text == text,
        _ => false,
    }
}

pub(crate) fn decode_compact_fragments(
    compact: Vec<CompactFragment>,
    emotes: &HashMap<i64, Arc<Emote>>,
) -> Result<Vec<Fragment>, ChatHistoryError> {
    let mut out = Vec::with_capacity(compact.len());
    for (position, item) in compact.into_iter().enumerate() {
        let index = position as u64;
        match item {
            CompactFragment::Text { v } => {
                out.push(Fragment::Text(TextFragment { index, text: v }));
            }
            CompactFragment::Emote { id } => {
                let emote = emotes
                    .get(&id)
                    .map(Arc::clone)
                    .ok_or_else(|| ChatHistoryError::InvalidInput(format!("missing emote {id}")))?;
                out.push(Fragment::Emote(EmoteFragment { index, emote }));
            }
            CompactFragment::Cheer { v } => {
                out.push(Fragment::Cheer(CheerFragment { index, text: v }));
            }
            CompactFragment::Mention { v, l, u, d } => {
                out.push(Fragment::Mention(MentionFragment {
                    index,
                    text: v,
                    login: l,
                    user_id: u,
                    display_name: d,
                }));
            }
        }
    }
    Ok(out)
}

pub(crate) fn decode_plain_fragments(text: &str) -> Vec<Fragment> {
    if text.is_empty() {
        return Vec::new();
    }
    vec![Fragment::Text(TextFragment {
        index: 0,
        text: text.to_owned(),
    })]
}

pub(crate) fn flatten_system_segments(segments: &[SystemMessageSegment]) -> String {
    let mut out = String::new();
    for segment in segments {
        match segment {
            SystemMessageSegment::Text { text }
            | SystemMessageSegment::Emphasis { text }
            | SystemMessageSegment::Link { text, .. } => out.push_str(text),
            SystemMessageSegment::User {
                display_name,
                login,
                ..
            } => {
                if !display_name.is_empty() {
                    out.push_str(display_name);
                } else {
                    out.push_str(login);
                }
            }
        }
    }
    out
}

pub(crate) fn parse_ts_ms(ts: &str) -> Result<i64, ChatHistoryError> {
    let parsed: jiff::Timestamp = ts.parse().map_err(|err| {
        ChatHistoryError::InvalidInput(format!("invalid timestamp `{ts}`: {err}"))
    })?;
    Ok(parsed.as_millisecond())
}
