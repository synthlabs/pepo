use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use rusqlite::Connection;

use crate::badgemanager::Badge;
use crate::chat::store::{UserHistoryScope, UserHistoryTarget};
use crate::chat::timeline::{
    ChatTimelineEntry, SystemMessage, SystemMessageIcon, SystemMessageSegment,
};
use crate::emote::Emote;
use crate::message::{CheerFragment, EmoteFragment, Fragment, MentionFragment, TextFragment};
use crate::types::{BadgeRef, ChannelMessage, ChannelMessageTranslation, ChannelMessageType};

use super::{
    append_suffix, ChannelLookup, ChatHistoryDb, ChatHistoryError, HistoryEntryKind,
    HistoryWriteOp, RoomHistoryBefore, UserHistoryBefore, DB_FILE,
};

static NEXT_TEST_DIR: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let id = NEXT_TEST_DIR.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "pepo-chat-history-db-test-{name}-{}-{id}",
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

fn sample_badge(set_id: &str, version_id: &str, url_suffix: &str) -> Arc<BadgeRef> {
    Arc::new(BadgeRef {
        set_id: set_id.to_owned(),
        id: version_id.to_owned(),
        info: version_id.to_owned(),
        badge: Arc::new(Badge {
            set_id: set_id.to_owned(),
            id: version_id.to_owned(),
            image_url_1x: format!("https://cdn.example/{url_suffix}/1x.png"),
            image_url_2x: format!("https://cdn.example/{url_suffix}/2x.png"),
            image_url_4x: format!("https://cdn.example/{url_suffix}/4x.png"),
            title: format!("{set_id}-{url_suffix}"),
            description: format!("Badge {set_id} {url_suffix}"),
        }),
    })
}

fn sample_emote(provider: &str, id: &str, name: &str, scope: &str) -> Arc<Emote> {
    Arc::new(Emote {
        id: id.to_owned(),
        name: name.to_owned(),
        tier: String::new(),
        emote_type: "subscriptions".to_owned(),
        emote_set_id: "set-1".to_owned(),
        format: vec!["static".to_owned(), "animated".to_owned()],
        scale: vec!["1.0".to_owned(), "2.0".to_owned(), "3.0".to_owned()],
        theme_mode: vec!["dark".to_owned()],
        url: format!("https://cdn.example/emotes/{provider}/{id}.webp"),
        provider: provider.to_owned(),
        scope: scope.to_owned(),
    })
}

#[allow(clippy::too_many_arguments)]
fn sample_chat(
    broadcaster_id: &str,
    broadcaster_login: &str,
    broadcaster_name: &str,
    user_id: &str,
    user_login: &str,
    user_name: &str,
    message_id: &str,
    ts: &str,
    text: &str,
) -> ChannelMessage {
    ChannelMessage {
        ts: ts.to_owned(),
        formatted_time: "12:00".to_owned(),
        timestamp_generation: 7,
        broadcaster_user_id: broadcaster_id.to_owned(),
        broadcaster_user_name: broadcaster_name.to_owned(),
        broadcaster_user_login: broadcaster_login.to_owned(),
        chatter_user_id: user_id.to_owned(),
        chatter_user_name: user_name.to_owned(),
        chatter_user_login: user_login.to_owned(),
        message_id: message_id.to_owned(),
        text: text.to_owned(),
        fragments: vec![Fragment::Text(TextFragment {
            index: 0,
            text: text.to_owned(),
        })],
        message_type: ChannelMessageType::Text,
        badges: Vec::new(),
        color: "#9146ff".to_owned(),
        translation: None,
        index: 99,
        channel_sequence: 42,
        mentions_current_user: true,
        deleted: false,
    }
}

fn sample_system(
    broadcaster_id: &str,
    broadcaster_login: &str,
    broadcaster_name: &str,
    message_id: &str,
    ts: &str,
    segments: Vec<SystemMessageSegment>,
    icon: Option<SystemMessageIcon>,
) -> SystemMessage {
    SystemMessage {
        index: 55,
        ts: ts.to_owned(),
        formatted_time: "12:01".to_owned(),
        timestamp_generation: 3,
        message_id: message_id.to_owned(),
        broadcaster_user_id: broadcaster_id.to_owned(),
        broadcaster_user_login: broadcaster_login.to_owned(),
        broadcaster_user_name: broadcaster_name.to_owned(),
        segments,
        icon,
    }
}

#[test]
fn chat_and_system_round_trip_fidelity_and_non_persisted_fields() {
    let dir = TempDirGuard(temp_dir("round-trip"));
    let db_path = dir.0.join(DB_FILE);
    let db = ChatHistoryDb::open_at(&db_path);
    assert!(db.is_available());

    let emote = sample_emote("7TV", "e-42", "KEKW", "Channel");
    let resolved_badge = sample_badge("subscriber", "12", "chan-1-sub-12");
    let unresolved_badge = Arc::new(BadgeRef {
        set_id: "predictions".to_owned(),
        id: "blue-1".to_owned(),
        info: "blue".to_owned(),
        badge: Arc::new(Badge::default()),
    });

    let mut rich = sample_chat(
        "b1",
        "Alpha",
        "AlphaTV",
        "u1",
        "ViewerOne",
        "ViewerOne",
        "m-rich",
        "2026-12-26T12:00:00.123456789Z",
        "hi @Maya KEKW Cheer100!",
    );
    rich.message_type = ChannelMessageType::ChannelPointsHighlighted;
    rich.fragments = vec![
        Fragment::Text(TextFragment {
            index: 0,
            text: "hi ".to_owned(),
        }),
        Fragment::Mention(MentionFragment {
            index: 1,
            text: "@Maya".to_owned(),
            login: "maya".to_owned(),
            user_id: Some("u-maya".to_owned()),
            display_name: Some("마야".to_owned()),
        }),
        Fragment::Text(TextFragment {
            index: 2,
            text: " ".to_owned(),
        }),
        Fragment::Emote(EmoteFragment {
            index: 3,
            emote: Arc::clone(&emote),
        }),
        Fragment::Text(TextFragment {
            index: 4,
            text: " ".to_owned(),
        }),
        Fragment::Cheer(CheerFragment {
            index: 5,
            text: "Cheer100".to_owned(),
        }),
        Fragment::Text(TextFragment {
            index: 6,
            text: "!".to_owned(),
        }),
    ];
    rich.badges = vec![Arc::clone(&resolved_badge), Arc::clone(&unresolved_badge)];
    rich.translation = Some(ChannelMessageTranslation {
        source_language: "en".to_owned(),
        target_language: "ru".to_owned(),
        translated_text: "привет".to_owned(),
    });
    rich.deleted = true;

    let plain = sample_chat(
        "b1",
        "alpha",
        "AlphaTV",
        "u1",
        "viewerone",
        "ViewerOne",
        "m-plain",
        "2026-12-26T12:00:01Z",
        "plain hello",
    );

    let mut empty_frags = sample_chat(
        "b1",
        "alpha",
        "AlphaTV",
        "u1",
        "viewerone",
        "ViewerOne",
        "m-empty-frags",
        "2026-12-26T12:00:02Z",
        "unparsed text",
    );
    empty_frags.fragments = Vec::new();
    empty_frags.message_type = ChannelMessageType::PowerUpsGigantifiedEmote;

    let system = sample_system(
        "b1",
        "alpha",
        "AlphaTV",
        "s-1",
        "2026-12-26T12:00:03.500Z",
        vec![
            SystemMessageSegment::User {
                user_id: "u1".to_owned(),
                login: "viewerone".to_owned(),
                display_name: "OriginalDisplay".to_owned(),
            },
            SystemMessageSegment::Text {
                text: " was timed out for ".to_owned(),
            },
            SystemMessageSegment::Emphasis {
                text: "60s".to_owned(),
            },
            SystemMessageSegment::Link {
                text: "details".to_owned(),
                url: "https://example.com/mod".to_owned(),
            },
        ],
        Some(SystemMessageIcon::Clock),
    );

    // Later chat message updates u1's display name; system notice should preserve its emitted segment text.
    let mut later = sample_chat(
        "b1",
        "alpha",
        "AlphaTV",
        "u1",
        "viewerone",
        "RenamedDisplay",
        "m-later",
        "2026-12-26T12:00:04Z",
        "back!",
    );
    later.color = "#00ff88".to_owned();

    let report = db
        .write_batch(&[
            HistoryWriteOp::InsertEntry {
                provider: "twitch".to_owned(),
                entry: Box::new(ChatTimelineEntry::Chat(rich.clone())),
            },
            HistoryWriteOp::InsertEntry {
                provider: "twitch".to_owned(),
                entry: Box::new(ChatTimelineEntry::Chat(plain)),
            },
            HistoryWriteOp::InsertEntry {
                provider: "twitch".to_owned(),
                entry: Box::new(ChatTimelineEntry::Chat(empty_frags)),
            },
            HistoryWriteOp::InsertEntry {
                provider: "twitch".to_owned(),
                entry: Box::new(ChatTimelineEntry::System(system)),
            },
            HistoryWriteOp::InsertEntry {
                provider: "twitch".to_owned(),
                entry: Box::new(ChatTimelineEntry::Chat(later)),
            },
        ])
        .unwrap();
    assert_eq!(report.inserted_entries, 5);
    assert_eq!(report.duplicate_entries, 0);

    // Verify plain message used the NULL fragments_json fast path and raw text is stored on timeline_entries.
    {
        let raw_conn = Connection::open(&db_path).unwrap();
        let plain_frags: Option<String> = raw_conn
            .query_row(
                "SELECT fragments_json FROM timeline_entries WHERE message_id = 'm-plain'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(plain_frags, None);
        let sys_text: String = raw_conn
            .query_row(
                "SELECT text FROM timeline_entries WHERE message_id = 's-1'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(sys_text, "OriginalDisplay was timed out for 60sdetails");
    }

    let page = db
        .read_room_history("twitch", ChannelLookup::by_id("b1"), None, 20)
        .unwrap();
    assert!(!page.has_more);
    assert_eq!(page.entries.len(), 5);

    let ChatTimelineEntry::Chat(loaded_rich) = &page.entries[0].entry else {
        panic!("expected chat entry");
    };
    assert_eq!(loaded_rich.ts, "2026-12-26T12:00:00.123456789Z");
    assert_eq!(loaded_rich.broadcaster_user_id, "b1");
    assert_eq!(loaded_rich.broadcaster_user_login, "alpha");
    assert_eq!(loaded_rich.broadcaster_user_name, "AlphaTV");
    // Latest-seen user display name and color from users table.
    assert_eq!(loaded_rich.chatter_user_name, "RenamedDisplay");
    assert_eq!(loaded_rich.color, "#00ff88");
    assert_eq!(loaded_rich.fragments, rich.fragments);
    assert!(matches!(
        loaded_rich.message_type,
        ChannelMessageType::ChannelPointsHighlighted
    ));
    assert_eq!(loaded_rich.badges, rich.badges);
    assert!(loaded_rich.deleted);
    // Non-persisted fields reset cleanly.
    assert_eq!(loaded_rich.translation, None);
    assert!(!loaded_rich.mentions_current_user);
    assert!(loaded_rich.formatted_time.is_empty());
    assert_eq!(loaded_rich.index, 0);
    assert_eq!(loaded_rich.channel_sequence, 0);

    let ChatTimelineEntry::Chat(loaded_plain) = &page.entries[1].entry else {
        panic!("expected plain chat");
    };
    assert_eq!(
        loaded_plain.fragments,
        vec![Fragment::Text(TextFragment {
            index: 0,
            text: "plain hello".to_owned(),
        })]
    );

    let ChatTimelineEntry::Chat(loaded_empty) = &page.entries[2].entry else {
        panic!("expected empty-frags chat");
    };
    assert!(loaded_empty.fragments.is_empty());
    assert!(matches!(
        loaded_empty.message_type,
        ChannelMessageType::PowerUpsGigantifiedEmote
    ));

    let ChatTimelineEntry::System(loaded_sys) = &page.entries[3].entry else {
        panic!("expected system entry");
    };
    assert_eq!(loaded_sys.ts, "2026-12-26T12:00:03.500Z");
    assert!(matches!(loaded_sys.icon, Some(SystemMessageIcon::Clock)));
    assert_eq!(loaded_sys.segments.len(), 4);
    assert!(matches!(
        &loaded_sys.segments[0],
        SystemMessageSegment::User {
            user_id,
            login,
            display_name,
        } if user_id == "u1" && login == "viewerone" && display_name == "OriginalDisplay"
    ));
}

#[test]
fn deduplication_interning_custom_badge_isolation_and_emote_aliases() {
    let dir = TempDirGuard(temp_dir("dedupe"));
    let db_path = dir.0.join(DB_FILE);
    let db = ChatHistoryDb::open_at(&db_path);

    let global_mod = sample_badge("moderator", "1", "global-mod");
    let chan_a_sub = sample_badge("subscriber", "12", "chan-a-sub-12");
    let chan_b_sub = sample_badge("subscriber", "12", "chan-b-sub-12");

    let emote_orig = sample_emote("7TV", "7tv-999", "CATJAM", "Channel");
    let emote_alias = sample_emote("7TV", "7tv-999", "VIBE", "Channel");

    let mut m1 = sample_chat(
        "b1",
        "a",
        "A",
        "u1",
        "alice",
        "Alice",
        "m1",
        "2026-12-26T12:00:00Z",
        "CATJAM",
    );
    m1.badges = vec![Arc::clone(&global_mod), Arc::clone(&chan_a_sub)];
    m1.fragments = vec![Fragment::Emote(EmoteFragment {
        index: 0,
        emote: Arc::clone(&emote_orig),
    })];

    let mut m2 = sample_chat(
        "b1",
        "a",
        "A",
        "u1",
        "alice",
        "Alice",
        "m2",
        "2026-12-26T12:00:01Z",
        "CATJAM",
    );
    m2.badges = vec![Arc::clone(&global_mod), Arc::clone(&chan_a_sub)];
    m2.fragments = vec![Fragment::Emote(EmoteFragment {
        index: 0,
        emote: Arc::clone(&emote_orig),
    })];

    let mut m3 = sample_chat(
        "b2",
        "b",
        "B",
        "u1",
        "alice",
        "Alice",
        "m3",
        "2026-12-26T12:00:02Z",
        "VIBE",
    );
    m3.badges = vec![Arc::clone(&global_mod), Arc::clone(&chan_b_sub)];
    m3.fragments = vec![Fragment::Emote(EmoteFragment {
        index: 0,
        emote: Arc::clone(&emote_alias),
    })];

    // System notice mentioning alice must not clobber her chat color.
    let sys = sample_system(
        "b1",
        "a",
        "A",
        "m1", // Intentionally same message_id as chat m1!
        "2026-12-26T12:00:03Z",
        vec![SystemMessageSegment::User {
            user_id: "u1".to_owned(),
            login: "alice".to_owned(),
            display_name: "Alice".to_owned(),
        }],
        Some(SystemMessageIcon::Info),
    );

    let report = db
        .write_batch(&[
            HistoryWriteOp::InsertEntry {
                provider: "twitch".to_owned(),
                entry: Box::new(ChatTimelineEntry::Chat(m1.clone())),
            },
            // Duplicate chat m1 must be ignored cleanly.
            HistoryWriteOp::InsertEntry {
                provider: "twitch".to_owned(),
                entry: Box::new(ChatTimelineEntry::Chat(m1)),
            },
            HistoryWriteOp::InsertEntry {
                provider: "twitch".to_owned(),
                entry: Box::new(ChatTimelineEntry::Chat(m2)),
            },
            HistoryWriteOp::InsertEntry {
                provider: "twitch".to_owned(),
                entry: Box::new(ChatTimelineEntry::Chat(m3)),
            },
            HistoryWriteOp::InsertEntry {
                provider: "twitch".to_owned(),
                entry: Box::new(ChatTimelineEntry::System(sys.clone())),
            },
            // Duplicate system m1 must be ignored cleanly.
            HistoryWriteOp::InsertEntry {
                provider: "twitch".to_owned(),
                entry: Box::new(ChatTimelineEntry::System(sys)),
            },
        ])
        .unwrap();

    assert_eq!(report.inserted_entries, 4);
    assert_eq!(report.duplicate_entries, 2);

    // Check normalized table row counts directly.
    {
        let raw_conn = Connection::open(&db_path).unwrap();
        let count = |table: &str| -> i64 {
            raw_conn
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                    row.get(0)
                })
                .unwrap()
        };
        assert_eq!(count("channels"), 2);
        assert_eq!(count("users"), 1);
        assert_eq!(count("badges"), 3); // global_mod + chan_a_sub + chan_b_sub
        assert_eq!(count("emotes"), 2); // CATJAM + VIBE alias
        assert_eq!(count("entry_badges"), 6); // 2 badges * 3 chat messages (no duplicate for dup m1)
    }

    let room_a = db
        .read_room_history("twitch", ChannelLookup::by_id("b1"), None, 10)
        .unwrap();
    let room_b = db
        .read_room_history("twitch", ChannelLookup::by_id("b2"), None, 10)
        .unwrap();
    assert_eq!(room_a.entries.len(), 3); // m1, m2, sys(m1)
    assert_eq!(room_b.entries.len(), 1); // m3

    let c1 = room_a.entries[0].entry.as_chat().unwrap();
    let c2 = room_a.entries[1].entry.as_chat().unwrap();
    let c3 = room_b.entries[0].entry.as_chat().unwrap();

    // Color preserved despite system message upsert.
    assert_eq!(c1.color, "#9146ff");

    // Global badge and repeated emote share exact Arc allocations via crate::intern.
    assert!(Arc::ptr_eq(&c1.badges[0], &c2.badges[0]));
    assert!(Arc::ptr_eq(&c1.badges[0].badge, &c3.badges[0].badge));
    let Fragment::Emote(e1) = &c1.fragments[0] else {
        panic!("expected emote");
    };
    let Fragment::Emote(e2) = &c2.fragments[0] else {
        panic!("expected emote");
    };
    let Fragment::Emote(e3) = &c3.fragments[0] else {
        panic!("expected emote");
    };
    assert!(Arc::ptr_eq(&e1.emote, &e2.emote));
    assert_eq!(e1.emote.name, "CATJAM");
    assert_eq!(e3.emote.name, "VIBE");

    // Channel-specific subscriber/12 badges remain isolated.
    assert_eq!(
        c1.badges[1].badge.image_url_1x,
        "https://cdn.example/chan-a-sub-12/1x.png"
    );
    assert_eq!(
        c3.badges[1].badge.image_url_1x,
        "https://cdn.example/chan-b-sub-12/1x.png"
    );
}

#[test]
fn channel_login_renames_stay_anchored_to_broadcaster_id() {
    let dir = TempDirGuard(temp_dir("rename"));
    let db = ChatHistoryDb::open_at(&dir.0.join(DB_FILE));

    db.insert_entry(
        "twitch",
        ChatTimelineEntry::Chat(sample_chat(
            "b-42",
            "oldname",
            "OldName",
            "u1",
            "viewer",
            "Viewer",
            "m1",
            "2026-12-26T10:00:00Z",
            "before rename",
        )),
    )
    .unwrap();

    db.insert_entry(
        "twitch",
        ChatTimelineEntry::Chat(sample_chat(
            "b-42",
            "NewName",
            "NewNameTV",
            "u1",
            "viewer",
            "Viewer",
            "m2",
            "2026-12-26T11:00:00Z",
            "after rename",
        )),
    )
    .unwrap();

    let by_id = db
        .read_room_history("twitch", ChannelLookup::by_id("b-42"), None, 10)
        .unwrap();
    let by_new_login = db
        .read_room_history("twitch", ChannelLookup::by_login("NEWNAME"), None, 10)
        .unwrap();
    let by_old_login = db
        .read_room_history("twitch", ChannelLookup::by_login("oldname"), None, 10)
        .unwrap();

    assert_eq!(by_id.entries.len(), 2);
    assert_eq!(by_new_login.entries.len(), 2);
    assert!(by_old_login.entries.is_empty());

    for item in &by_id.entries {
        let chat = item.entry.as_chat().unwrap();
        assert_eq!(chat.broadcaster_user_login, "newname");
        assert_eq!(chat.broadcaster_user_name, "NewNameTV");
    }
}

#[test]
fn moderation_updates_single_message_and_user_messages_with_optional_cutoff() {
    let dir = TempDirGuard(temp_dir("moderation"));
    let db = ChatHistoryDb::open_at(&dir.0.join(DB_FILE));

    db.write_batch(&[
        HistoryWriteOp::InsertEntry {
            provider: "twitch".to_owned(),
            entry: Box::new(ChatTimelineEntry::Chat(sample_chat(
                "b1",
                "chan1",
                "Chan1",
                "u1",
                "alice",
                "Alice",
                "m1",
                "2026-12-26T12:00:00Z",
                "first",
            ))),
        },
        HistoryWriteOp::InsertEntry {
            provider: "twitch".to_owned(),
            entry: Box::new(ChatTimelineEntry::System(sample_system(
                "b1",
                "chan1",
                "Chan1",
                "m1",
                "2026-12-26T12:00:01Z",
                vec![SystemMessageSegment::Text {
                    text: "system with same id".to_owned(),
                }],
                None,
            ))),
        },
        HistoryWriteOp::InsertEntry {
            provider: "twitch".to_owned(),
            entry: Box::new(ChatTimelineEntry::Chat(sample_chat(
                "b1",
                "chan1",
                "Chan1",
                "u2",
                "bob",
                "Bob",
                "m2",
                "2026-12-26T12:00:10Z",
                "bob early",
            ))),
        },
        HistoryWriteOp::InsertEntry {
            provider: "twitch".to_owned(),
            entry: Box::new(ChatTimelineEntry::Chat(sample_chat(
                "b1",
                "chan1",
                "Chan1",
                "u2",
                "bob",
                "Bob",
                "m3",
                "2026-12-26T12:05:00Z",
                "bob late",
            ))),
        },
        HistoryWriteOp::InsertEntry {
            provider: "twitch".to_owned(),
            entry: Box::new(ChatTimelineEntry::Chat(sample_chat(
                "b2",
                "chan2",
                "Chan2",
                "u2",
                "bob",
                "Bob",
                "m4",
                "2026-12-26T12:00:10Z",
                "bob other chan",
            ))),
        },
    ])
    .unwrap();

    // Single message delete hits only chat m1, idempotent on second call.
    assert!(db
        .mark_message_deleted("twitch", ChannelLookup::by_id("b1"), "m1")
        .unwrap());
    assert!(!db
        .mark_message_deleted("twitch", ChannelLookup::by_id("b1"), "m1")
        .unwrap());

    // User delete with cutoff marks m2 (12:00:10) but leaves m3 (12:05:00) and b2's m4 intact.
    let cutoff: jiff::Timestamp = "2026-12-26T12:01:00Z".parse().unwrap();
    let marked = db
        .mark_user_messages_deleted(
            "twitch",
            ChannelLookup::by_id("b1"),
            "u2",
            "bob",
            Some(cutoff.as_millisecond()),
        )
        .unwrap();
    assert_eq!(marked, 1);

    let room1 = db
        .read_room_history("twitch", ChannelLookup::by_id("b1"), None, 10)
        .unwrap();
    assert!(room1.entries[0].entry.as_chat().unwrap().deleted); // m1
    assert!(matches!(
        room1.entries[1].entry,
        ChatTimelineEntry::System(_)
    ));
    assert!(room1.entries[2].entry.as_chat().unwrap().deleted); // m2
    assert!(!room1.entries[3].entry.as_chat().unwrap().deleted); // m3

    // Unbounded login-only delete marks remaining bob message m3 in chan1 only.
    let marked_rest = db
        .mark_user_messages_deleted("twitch", ChannelLookup::by_login("CHAN1"), "", "BOB", None)
        .unwrap();
    assert_eq!(marked_rest, 1);

    let room1_after = db
        .read_room_history("twitch", ChannelLookup::by_id("b1"), None, 10)
        .unwrap();
    assert!(room1_after.entries[3].entry.as_chat().unwrap().deleted);

    let room2 = db
        .read_room_history("twitch", ChannelLookup::by_id("b2"), None, 10)
        .unwrap();
    assert!(!room2.entries[0].entry.as_chat().unwrap().deleted);
}

#[test]
fn room_and_user_history_cursor_pagination_ordering_and_system_notices() {
    let dir = TempDirGuard(temp_dir("pagination"));
    let db = ChatHistoryDb::open_at(&dir.0.join(DB_FILE));

    let mut ops = Vec::new();
    for i in 1..=10u32 {
        let ts = format!("2026-12-26T12:00:{i:02}Z");
        if i % 3 == 0 {
            ops.push(HistoryWriteOp::InsertEntry {
                provider: "twitch".to_owned(),
                entry: Box::new(ChatTimelineEntry::System(sample_system(
                    "b1",
                    "chan1",
                    "Chan1",
                    &format!("sys-{i}"),
                    &ts,
                    vec![
                        SystemMessageSegment::User {
                            user_id: "u1".to_owned(),
                            login: "alice".to_owned(),
                            display_name: "Alice".to_owned(),
                        },
                        SystemMessageSegment::Text {
                            text: format!(" notice {i}"),
                        },
                    ],
                    Some(SystemMessageIcon::Shield),
                ))),
            });
        } else {
            let (uid, login) = if i % 2 == 1 {
                ("u1", "alice")
            } else {
                ("u2", "bob")
            };
            ops.push(HistoryWriteOp::InsertEntry {
                provider: "twitch".to_owned(),
                entry: Box::new(ChatTimelineEntry::Chat(sample_chat(
                    "b1",
                    "chan1",
                    "Chan1",
                    uid,
                    login,
                    login,
                    &format!("msg-{i}"),
                    &ts,
                    &format!("hello {i}"),
                ))),
            });
        }
    }
    // Cross-channel entry for alice in b2, plus another provider entry that must stay isolated.
    ops.push(HistoryWriteOp::InsertEntry {
        provider: "twitch".to_owned(),
        entry: Box::new(ChatTimelineEntry::Chat(sample_chat(
            "b2",
            "chan2",
            "Chan2",
            "u1",
            "alice",
            "Alice",
            "msg-b2",
            "2026-12-26T12:01:00Z",
            "from chan2",
        ))),
    });
    ops.push(HistoryWriteOp::InsertEntry {
        provider: "other".to_owned(),
        entry: Box::new(ChatTimelineEntry::Chat(sample_chat(
            "b1",
            "chan1",
            "Chan1",
            "u1",
            "alice",
            "Alice",
            "msg-other-provider",
            "2026-12-26T12:01:05Z",
            "wrong provider",
        ))),
    });
    db.write_batch(&ops).unwrap();

    // Walk room b1 in pages of 3 and reconstruct full order.
    let mut collected_ids = Vec::new();
    let mut cursor = None;
    let mut pages = 0;
    loop {
        let page = db
            .read_room_history("twitch", ChannelLookup::by_id("b1"), cursor, 3)
            .unwrap();
        pages += 1;
        // Entries inside each page are strictly ascending.
        assert!(page
            .entries
            .windows(2)
            .all(|pair| pair[0].entry_id < pair[1].entry_id));
        let mut ids: Vec<String> = page
            .entries
            .iter()
            .map(|e| e.entry.message_id().to_owned())
            .collect();
        ids.extend(collected_ids);
        collected_ids = ids;
        if !page.has_more {
            break;
        }
        cursor = page.oldest_cursor;
    }
    assert_eq!(pages, 4); // 3 + 3 + 3 + 1 = 10
    assert_eq!(
        collected_ids,
        vec![
            "msg-1", "msg-2", "sys-3", "msg-4", "msg-5", "sys-6", "msg-7", "msg-8", "sys-9",
            "msg-10",
        ]
    );

    // UserHistoryScope::Channel for alice in b1: odd chat msgs (1, 5, 7) + system notices (3, 6, 9).
    let target_by_id = UserHistoryTarget {
        user_id: Some("u1".to_owned()),
        login: "alice".to_owned(),
    };
    let scope_chan = UserHistoryScope::Channel {
        channel_id: "b1".to_owned(),
        channel_login: "chan1".to_owned(),
    };
    let p1 = db
        .read_user_history("twitch", &scope_chan, &target_by_id, None, 4)
        .unwrap();
    assert!(p1.has_more);
    assert_eq!(
        p1.entries
            .iter()
            .map(|e| e.entry.message_id())
            .collect::<Vec<_>>(),
        vec!["msg-5", "sys-6", "msg-7", "sys-9"]
    );
    let p2 = db
        .read_user_history("twitch", &scope_chan, &target_by_id, p1.oldest_cursor, 4)
        .unwrap();
    assert!(!p2.has_more);
    assert_eq!(
        p2.entries
            .iter()
            .map(|e| e.entry.message_id())
            .collect::<Vec<_>>(),
        vec!["msg-1", "sys-3"]
    );

    // UserHistoryScope::All with login-only lookup (user_id: None) includes b1 + b2, excludes `other` provider.
    let target_by_login = UserHistoryTarget {
        user_id: None,
        login: "ALICE".to_owned(),
    };
    let all_page = db
        .read_user_history("twitch", &UserHistoryScope::All, &target_by_login, None, 20)
        .unwrap();
    assert!(!all_page.has_more);
    assert_eq!(
        all_page
            .entries
            .iter()
            .map(|e| e.entry.message_id())
            .collect::<Vec<_>>(),
        vec!["msg-1", "sys-3", "msg-5", "sys-6", "msg-7", "sys-9", "msg-b2"]
    );
}

#[test]
fn query_plans_use_expected_indexes() {
    let dir = TempDirGuard(temp_dir("query-plan"));
    let db_path = dir.0.join(DB_FILE);
    let db = ChatHistoryDb::open_at(&db_path);

    db.insert_entry(
        "twitch",
        ChatTimelineEntry::Chat(sample_chat(
            "b1",
            "chan1",
            "Chan1",
            "u1",
            "alice",
            "Alice",
            "m1",
            "2026-12-26T12:00:00Z",
            "hi",
        )),
    )
    .unwrap();

    let conn = Connection::open(&db_path).unwrap();
    let explain = |sql: &str| -> String {
        let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        stmt.query_map([], |row| row.get::<_, String>(3))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
            .join("\n")
    };

    let room_plan = explain(
        "SELECT entry_id FROM timeline_entries WHERE channel_fk = 1 AND entry_id < 100 ORDER BY entry_id DESC LIMIT 50",
    );
    assert!(
        room_plan.contains("idx_timeline_channel_entry"),
        "unexpected room plan: {room_plan}"
    );

    let user_chan_plan = explain(
        "SELECT entry_id FROM timeline_entries WHERE channel_fk = 1 AND author_fk IN (1) AND author_fk IS NOT NULL AND entry_id < 100 \
         UNION \
         SELECT entry_id FROM system_message_users WHERE channel_fk = 1 AND user_fk IN (1) AND entry_id < 100 \
         ORDER BY 1 DESC LIMIT 50",
    );
    assert!(
        user_chan_plan.contains("idx_timeline_channel_author_entry")
            && user_chan_plan.contains("idx_sys_users_channel_user_entry"),
        "unexpected user channel plan: {user_chan_plan}"
    );

    let user_all_plan = explain(
        "SELECT entry_id FROM timeline_entries WHERE author_fk IN (1) AND author_fk IS NOT NULL AND entry_id < 100 \
         UNION \
         SELECT entry_id FROM system_message_users WHERE user_fk IN (1) AND entry_id < 100 \
         ORDER BY 1 DESC LIMIT 50",
    );
    assert!(
        user_all_plan.contains("idx_timeline_author_entry")
            && user_all_plan.contains("idx_sys_users_user_entry"),
        "unexpected user all plan: {user_all_plan}"
    );
}

#[test]
fn corrupt_db_is_quarantined_and_recreated_cleanly() {
    let dir = TempDirGuard(temp_dir("corrupt"));
    let db_path = dir.0.join(DB_FILE);

    std::fs::write(&db_path, b"corrupt main database payload").unwrap();

    let db = ChatHistoryDb::open_at(&db_path);
    assert!(db.is_available());

    let quarantined_files: Vec<String> = std::fs::read_dir(&dir.0)
        .unwrap()
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.contains(".corrupt-"))
        .collect();
    assert_eq!(
        quarantined_files.len(),
        1,
        "expected one quarantined main db file, got {quarantined_files:?}"
    );
    assert_eq!(
        std::fs::read(dir.0.join(&quarantined_files[0])).unwrap(),
        b"corrupt main database payload"
    );

    // Fresh DB accepts writes and reads normally.
    assert!(db
        .insert_entry(
            "twitch",
            ChatTimelineEntry::Chat(sample_chat(
                "b1",
                "chan",
                "Chan",
                "u1",
                "alice",
                "Alice",
                "m1",
                "2026-12-26T12:00:00Z",
                "fresh",
            )),
        )
        .unwrap());
    assert_eq!(
        db.read_room_history("twitch", ChannelLookup::by_id("b1"), None, 10)
            .unwrap()
            .entries
            .len(),
        1
    );
}

#[test]
fn quarantine_moves_wal_and_shm_sidecars_when_present() {
    let dir = TempDirGuard(temp_dir("corrupt-sidecars"));
    let db_path = dir.0.join(DB_FILE);
    let wal_path = append_suffix(&db_path, "-wal");
    let shm_path = append_suffix(&db_path, "-shm");

    std::fs::write(&db_path, b"main-bytes").unwrap();
    std::fs::write(&wal_path, b"wal-bytes").unwrap();
    std::fs::write(&shm_path, b"shm-bytes").unwrap();

    let quarantined = super::quarantine_db_files(&db_path).unwrap();
    assert!(!db_path.exists());
    assert!(!wal_path.exists());
    assert!(!shm_path.exists());
    assert_eq!(std::fs::read(&quarantined).unwrap(), b"main-bytes");
    assert_eq!(
        std::fs::read(append_suffix(&quarantined, "-wal")).unwrap(),
        b"wal-bytes"
    );
    assert_eq!(
        std::fs::read(append_suffix(&quarantined, "-shm")).unwrap(),
        b"shm-bytes"
    );
}

#[test]
fn future_schema_version_is_rejected_without_quarantine() {
    let dir = TempDirGuard(temp_dir("future-version"));
    let db_path = dir.0.join(DB_FILE);
    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch("PRAGMA user_version = 999;").unwrap();
    }

    let db = ChatHistoryDb::open_at(&db_path);
    assert!(!db.is_available());
    assert!(matches!(db.stats(), Err(ChatHistoryError::Unavailable)));

    // File must remain untouched and not quarantined.
    let quarantined_count = std::fs::read_dir(&dir.0)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().contains(".corrupt-"))
        .count();
    assert_eq!(quarantined_count, 0);
    assert!(db_path.exists());
}

#[test]
fn stats_clear_channel_and_clear_all_reclaim_space() {
    let dir = TempDirGuard(temp_dir("stats-clear"));
    let db_path = dir.0.join(DB_FILE);
    let db = ChatHistoryDb::open_at(&db_path);

    let mut ops = Vec::new();
    for i in 0..200u32 {
        let mut msg = sample_chat(
            "b1",
            "chan1",
            "Chan1",
            "u1",
            "alice",
            "Alice",
            &format!("b1-{i}"),
            "2026-12-26T12:00:00Z",
            &format!("bulk history message payload number {i} with extra words for disk space"),
        );
        msg.badges = vec![sample_badge("moderator", "1", "mod")];
        ops.push(HistoryWriteOp::InsertEntry {
            provider: "twitch".to_owned(),
            entry: Box::new(ChatTimelineEntry::Chat(msg)),
        });
    }
    for i in 0..10u32 {
        ops.push(HistoryWriteOp::InsertEntry {
            provider: "twitch".to_owned(),
            entry: Box::new(ChatTimelineEntry::Chat(sample_chat(
                "b2",
                "chan2",
                "Chan2",
                "u1",
                "alice",
                "Alice",
                &format!("b2-{i}"),
                "2026-12-26T12:00:01Z",
                "keep me",
            ))),
        });
    }
    db.write_batch(&ops).unwrap();

    let before = db.stats().unwrap();
    assert_eq!(before.total_entries, 210);
    assert!(before.total_bytes > 0);
    assert_eq!(before.channels.len(), 2);
    assert_eq!(before.channels[0].broadcaster_id, "b1");
    assert_eq!(before.channels[0].entry_count, 200);
    assert_eq!(before.channels[1].broadcaster_id, "b2");
    assert_eq!(before.channels[1].entry_count, 10);

    // Clear channel b1; b2 and shared users/badges remain intact.
    let cleared_b1 = db.clear_channel("twitch", "b1").unwrap();
    assert_eq!(cleared_b1.deleted_entries, 200);
    assert_eq!(cleared_b1.stats.total_entries, 10);
    assert_eq!(cleared_b1.stats.channels.len(), 1);
    assert_eq!(cleared_b1.stats.channels[0].broadcaster_id, "b2");
    assert!(db
        .read_room_history("twitch", ChannelLookup::by_id("b1"), None, 10)
        .unwrap()
        .entries
        .is_empty());

    {
        let raw_conn = Connection::open(&db_path).unwrap();
        let users_count: i64 = raw_conn
            .query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
            .unwrap();
        let badges_count: i64 = raw_conn
            .query_row("SELECT COUNT(*) FROM badges", [], |r| r.get(0))
            .unwrap();
        assert_eq!(users_count, 1);
        assert_eq!(badges_count, 1);
    }

    // Clear all removes everything and reclaims pages + truncates WAL.
    let cleared_all = db.clear_all().unwrap();
    assert_eq!(cleared_all.deleted_entries, 10);
    assert_eq!(cleared_all.stats.total_entries, 0);
    assert!(cleared_all.stats.channels.is_empty());
    assert_eq!(cleared_all.stats.wal_bytes, 0);
    assert!(
        cleared_all.stats.total_bytes < before.total_bytes,
        "expected total_bytes {} < before {}",
        cleared_all.stats.total_bytes,
        before.total_bytes
    );

    {
        let raw_conn = Connection::open(&db_path).unwrap();
        for table in [
            "channels",
            "users",
            "badges",
            "emotes",
            "timeline_entries",
            "entry_badges",
            "system_message_users",
        ] {
            let count: i64 = raw_conn
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
                .unwrap();
            assert_eq!(count, 0, "table {table} should be empty after clear_all");
        }
    }
}

#[test]
fn concurrent_wal_readers_and_writer_batches_succeed() {
    let dir = TempDirGuard(temp_dir("concurrent"));
    let db = ChatHistoryDb::open_at(&dir.0.join(DB_FILE));

    // Seed one entry so readers immediately hit real rows.
    db.insert_entry(
        "twitch",
        ChatTimelineEntry::Chat(sample_chat(
            "b1",
            "chan1",
            "Chan1",
            "u0",
            "seed",
            "Seed",
            "seed-0",
            "2026-12-26T12:00:00Z",
            "seed",
        )),
    )
    .unwrap();

    std::thread::scope(|scope| {
        let writer_db = db.clone();
        scope.spawn(move || {
            for batch in 0..10u32 {
                let ops: Vec<_> = (0..10u32)
                    .map(|i| HistoryWriteOp::InsertEntry {
                        provider: "twitch".to_owned(),
                        entry: Box::new(ChatTimelineEntry::Chat(sample_chat(
                            "b1",
                            "chan1",
                            "Chan1",
                            "u1",
                            "alice",
                            "Alice",
                            &format!("m-{batch}-{i}"),
                            "2026-12-26T12:00:01Z",
                            "concurrent payload",
                        ))),
                    })
                    .collect();
                writer_db.write_batch(&ops).unwrap();
            }
        });

        for _ in 0..4 {
            let reader_db = db.clone();
            scope.spawn(move || {
                let target = UserHistoryTarget {
                    user_id: Some("u1".to_owned()),
                    login: "alice".to_owned(),
                };
                for _ in 0..25 {
                    let room = reader_db
                        .read_room_history("twitch", ChannelLookup::by_id("b1"), None, 25)
                        .unwrap();
                    assert!(!room.entries.is_empty());
                    let _ = reader_db
                        .read_user_history("twitch", &UserHistoryScope::All, &target, None, 25)
                        .unwrap();
                    let _ = reader_db.stats().unwrap();
                }
            });
        }
    });

    assert_eq!(db.stats().unwrap().total_entries, 101);
}

#[test]
fn read_room_history_before_resolves_entry_id_message_anchor_and_ts_fallback() {
    let dir = TempDirGuard(temp_dir("room-before-cursor"));
    let db = ChatHistoryDb::open_at(&dir.0.join(DB_FILE));

    db.insert_entry(
        "twitch",
        ChatTimelineEntry::Chat(sample_chat(
            "b1",
            "chan1",
            "Chan1",
            "u1",
            "alice",
            "Alice",
            "m1",
            "2026-12-26T12:00:01Z",
            "first",
        )),
    )
    .unwrap();
    db.insert_entry(
        "twitch",
        ChatTimelineEntry::System(sample_system(
            "b1",
            "chan1",
            "Chan1",
            "sys-1",
            "2026-12-26T12:00:02Z",
            vec![SystemMessageSegment::User {
                user_id: "u1".to_owned(),
                login: "alice".to_owned(),
                display_name: "Alice".to_owned(),
            }],
            Some(SystemMessageIcon::Info),
        )),
    )
    .unwrap();
    db.insert_entry(
        "twitch",
        ChatTimelineEntry::Chat(sample_chat(
            "b1",
            "chan1",
            "Chan1",
            "u2",
            "bob",
            "Bob",
            "m2",
            "2026-12-26T12:00:03Z",
            "third",
        )),
    )
    .unwrap();
    db.insert_entry(
        "twitch",
        ChatTimelineEntry::Chat(sample_chat(
            "b1",
            "chan1",
            "Chan1",
            "u2",
            "bob",
            "Bob",
            "m3",
            "2026-12-26T12:00:04Z",
            "fourth",
        )),
    )
    .unwrap();

    // Resolve via chat message anchor -> strictly older than m3.
    let by_chat = db
        .read_room_history_before(
            "twitch",
            ChannelLookup::by_id("b1"),
            RoomHistoryBefore::Message {
                kind: HistoryEntryKind::Chat,
                message_id: "m3",
                ts: Some("2026-12-26T12:00:04Z"),
            },
            2,
        )
        .unwrap();
    let ids: Vec<_> = by_chat
        .entries
        .iter()
        .map(|item| item.entry.message_id())
        .collect();
    assert_eq!(ids, vec!["sys-1", "m2"]);
    assert!(by_chat.has_more);

    // Continue via durable EntryId cursor.
    let by_entry_id = db
        .read_room_history_before(
            "twitch",
            ChannelLookup::by_id("b1"),
            RoomHistoryBefore::EntryId(by_chat.oldest_cursor.unwrap()),
            2,
        )
        .unwrap();
    let ids: Vec<_> = by_entry_id
        .entries
        .iter()
        .map(|item| item.entry.message_id())
        .collect();
    assert_eq!(ids, vec!["m1"]);
    assert!(!by_entry_id.has_more);

    // Resolve via system message anchor -> strictly older than sys-1.
    let by_system = db
        .read_room_history_before(
            "twitch",
            ChannelLookup::by_id("b1"),
            RoomHistoryBefore::Message {
                kind: HistoryEntryKind::System,
                message_id: "sys-1",
                ts: None,
            },
            5,
        )
        .unwrap();
    assert_eq!(by_system.entries.len(), 1);
    assert_eq!(by_system.entries[0].entry.message_id(), "m1");
    assert!(!by_system.has_more);

    // Unpersisted message anchor falls back to timestamp when provided.
    let by_ts_fallback = db
        .read_room_history_before(
            "twitch",
            ChannelLookup::by_id("b1"),
            RoomHistoryBefore::Message {
                kind: HistoryEntryKind::Chat,
                message_id: "unpersisted-live",
                ts: Some("2026-12-26T12:00:02Z"),
            },
            5,
        )
        .unwrap();
    let ids: Vec<_> = by_ts_fallback
        .entries
        .iter()
        .map(|item| item.entry.message_id())
        .collect();
    assert_eq!(ids, vec!["m1", "sys-1"]);
    assert!(!by_ts_fallback.has_more);

    // Probe detects older rows for m2, and no older rows for m1.
    let (m2_cursor, m2_has_more) = db
        .probe_room_history_before(
            "twitch",
            ChannelLookup::by_id("b1"),
            RoomHistoryBefore::Message {
                kind: HistoryEntryKind::Chat,
                message_id: "m2",
                ts: Some("2026-12-26T12:00:03Z"),
            },
        )
        .unwrap();
    assert!(m2_cursor.is_some());
    assert!(m2_has_more);

    let (m1_cursor, m1_has_more) = db
        .probe_room_history_before(
            "twitch",
            ChannelLookup::by_id("b1"),
            RoomHistoryBefore::Message {
                kind: HistoryEntryKind::Chat,
                message_id: "m1",
                ts: Some("2026-12-26T12:00:01Z"),
            },
        )
        .unwrap();
    assert!(m1_cursor.is_some());
    assert!(!m1_has_more);
}

#[test]
fn user_history_snapshot_counts_and_message_cursor_pagination_cover_channel_and_all() {
    let dir = TempDirGuard(temp_dir("user-history-snapshot-and-before"));
    let db = ChatHistoryDb::open_at(&dir.0.join(DB_FILE));

    let ops = vec![
        HistoryWriteOp::InsertEntry {
            provider: "twitch".to_owned(),
            entry: Box::new(ChatTimelineEntry::Chat(sample_chat(
                "b1",
                "chan1",
                "Chan1",
                "u1",
                "alice",
                "Alice",
                "m1",
                "2026-12-26T12:00:01Z",
                "first in b1",
            ))),
        },
        HistoryWriteOp::InsertEntry {
            provider: "twitch".to_owned(),
            entry: Box::new(ChatTimelineEntry::System(sample_system(
                "b1",
                "chan1",
                "Chan1",
                "sys-1",
                "2026-12-26T12:00:02Z",
                vec![
                    SystemMessageSegment::User {
                        user_id: "u1".to_owned(),
                        login: "alice".to_owned(),
                        display_name: "Alice".to_owned(),
                    },
                    SystemMessageSegment::Text {
                        text: " was timed out.".to_owned(),
                    },
                ],
                Some(SystemMessageIcon::Clock),
            ))),
        },
        HistoryWriteOp::InsertEntry {
            provider: "twitch".to_owned(),
            entry: Box::new(ChatTimelineEntry::Chat(sample_chat(
                "b2",
                "chan2",
                "Chan2",
                "u1",
                "alice",
                "Alice",
                "m2-b2",
                "2026-12-26T12:00:03Z",
                "in b2",
            ))),
        },
        HistoryWriteOp::InsertEntry {
            provider: "twitch".to_owned(),
            entry: Box::new(ChatTimelineEntry::Chat(sample_chat(
                "b1",
                "chan1",
                "Chan1",
                "u1",
                "alice",
                "Alice",
                "m3",
                "2026-12-26T12:00:04Z",
                "third in b1",
            ))),
        },
        HistoryWriteOp::InsertEntry {
            provider: "twitch".to_owned(),
            entry: Box::new(ChatTimelineEntry::Chat(sample_chat(
                "b1",
                "chan1",
                "Chan1",
                "u1",
                "alice",
                "Alice",
                "m4",
                "2026-12-26T12:00:05Z",
                "fourth in b1",
            ))),
        },
        HistoryWriteOp::MarkMessageDeleted {
            provider: "twitch".to_owned(),
            broadcaster_id: "b1".to_owned(),
            login: "chan1".to_owned(),
            message_id: "m1".to_owned(),
        },
        HistoryWriteOp::MarkMessageDeleted {
            provider: "twitch".to_owned(),
            broadcaster_id: "b2".to_owned(),
            login: "chan2".to_owned(),
            message_id: "m2-b2".to_owned(),
        },
    ];
    db.write_batch(&ops).unwrap();

    let target = UserHistoryTarget {
        user_id: Some("u1".to_owned()),
        login: "alice".to_owned(),
    };
    let chan_scope = UserHistoryScope::Channel {
        channel_id: "b1".to_owned(),
        channel_login: "chan1".to_owned(),
    };

    // Single-channel snapshot: 4 entries total (m1 deleted, sys-1, m3, m4), limit 2 -> [m3, m4].
    let chan_snap = db
        .read_user_history_snapshot("twitch", &chan_scope, &target, 2)
        .unwrap();
    assert_eq!(chan_snap.total_count, 4);
    assert_eq!(chan_snap.deleted_count, 1);
    assert!(chan_snap.page.has_more);
    assert_eq!(
        chan_snap
            .page
            .entries
            .iter()
            .map(|e| e.entry.message_id())
            .collect::<Vec<_>>(),
        vec!["m3", "m4"]
    );

    // Channel Message-cursor fallback resolves m3 -> [m1, sys-1].
    let chan_before = db
        .read_user_history_before(
            "twitch",
            &chan_scope,
            &target,
            UserHistoryBefore::Message {
                kind: HistoryEntryKind::Chat,
                message_id: "m3",
                ts: Some("2026-12-26T12:00:04Z"),
                broadcaster_id: Some("b1"),
            },
            5,
        )
        .unwrap();
    assert!(!chan_before.has_more);
    assert_eq!(
        chan_before
            .entries
            .iter()
            .map(|e| e.entry.message_id())
            .collect::<Vec<_>>(),
        vec!["m1", "sys-1"]
    );

    // Cross-channel (All) snapshot with login-only lookup: 5 entries total, 2 deleted.
    let login_target = UserHistoryTarget {
        user_id: None,
        login: "ALICE".to_owned(),
    };
    let all_snap = db
        .read_user_history_snapshot("twitch", &UserHistoryScope::All, &login_target, 2)
        .unwrap();
    assert_eq!(all_snap.total_count, 5);
    assert_eq!(all_snap.deleted_count, 2);
    assert!(all_snap.page.has_more);
    assert_eq!(
        all_snap
            .page
            .entries
            .iter()
            .map(|e| e.entry.message_id())
            .collect::<Vec<_>>(),
        vec!["m3", "m4"]
    );

    // All-scope Message-cursor with broadcaster_id -> strictly older than m3 across channels.
    let all_before_with_bid = db
        .read_user_history_before(
            "twitch",
            &UserHistoryScope::All,
            &target,
            UserHistoryBefore::Message {
                kind: HistoryEntryKind::Chat,
                message_id: "m3",
                ts: None,
                broadcaster_id: Some("b1"),
            },
            2,
        )
        .unwrap();
    assert!(all_before_with_bid.has_more);
    assert_eq!(
        all_before_with_bid
            .entries
            .iter()
            .map(|e| e.entry.message_id())
            .collect::<Vec<_>>(),
        vec!["sys-1", "m2-b2"]
    );

    // All-scope Message-cursor for System entry WITHOUT broadcaster_id -> resolves via system_message_users.
    let all_before_sys = db
        .read_user_history_before(
            "twitch",
            &UserHistoryScope::All,
            &target,
            UserHistoryBefore::Message {
                kind: HistoryEntryKind::System,
                message_id: "sys-1",
                ts: None,
                broadcaster_id: None,
            },
            5,
        )
        .unwrap();
    assert!(!all_before_sys.has_more);
    assert_eq!(
        all_before_sys
            .entries
            .iter()
            .map(|e| e.entry.message_id())
            .collect::<Vec<_>>(),
        vec!["m1"]
    );

    // Unpersisted Message-cursor falls back to ts_ms across both chat and system entries.
    let all_before_ts = db
        .read_user_history_before(
            "twitch",
            &UserHistoryScope::All,
            &target,
            UserHistoryBefore::Message {
                kind: HistoryEntryKind::Chat,
                message_id: "not-in-db",
                ts: Some("2026-12-26T12:00:03Z"),
                broadcaster_id: None,
            },
            10,
        )
        .unwrap();
    assert!(!all_before_ts.has_more);
    assert_eq!(
        all_before_ts
            .entries
            .iter()
            .map(|e| e.entry.message_id())
            .collect::<Vec<_>>(),
        vec!["m1", "sys-1", "m2-b2"]
    );
}
