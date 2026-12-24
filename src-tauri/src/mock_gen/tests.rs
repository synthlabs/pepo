use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::names::FALLBACK_EMOTES;
use super::*;
use crate::badgemanager::Badge;
use crate::chat::ingress::tests::FixtureContext;
use crate::chat::ingress::{ChatIngress, IncomingChatEvent, IngestOutcome};
use crate::chat::moderation::ModerationAction;
use crate::chat::notices::{format_notice, NoticeAction};
use crate::chat::notifications::MentionRecipient;
use crate::chat::timeline::ChatTimelineEntry;
use crate::chat::{ChatEngine, FeedEvent, FeedScope, ProviderId};
use crate::emote::cache::{EmoteCache, EmoteCacheTrait};
use crate::emote::Emote;
use crate::message::{Fragment, MessagePart, Parser};
use crate::types::{ChatSettings, MentionAlertMode, NotificationSettings};

fn reconstruct_parts(parts: &[MessagePart]) -> String {
    parts
        .iter()
        .map(|part| match part {
            MessagePart::Text(s) | MessagePart::Cheer(s) | MessagePart::Emote { text: s, .. } => {
                s.as_str()
            }
            MessagePart::Mention(m) => m.text.as_str(),
        })
        .collect()
}

fn fragment_text(fragment: &Fragment) -> &str {
    match fragment {
        Fragment::Text(f) => &f.text,
        Fragment::Mention(f) => &f.text,
        Fragment::Cheer(f) => &f.text,
        Fragment::Emote(f) => &f.emote.name,
    }
}

fn event_fingerprint(event: &IncomingChatEvent) -> String {
    match event {
        IncomingChatEvent::Message(m) => format!(
            "M|{}|{}|{}|{}|{}|{}|{}|{:?}|{:?}",
            m.id,
            m.timestamp,
            m.author_id,
            m.author_login,
            m.author_name,
            m.color,
            m.text,
            m.badges,
            m.parts
        ),
        IncomingChatEvent::Moderation(ev) => {
            format!("MOD|{}|{}|{:?}", ev.notification_id, ev.ts, ev.action)
        }
        IncomingChatEvent::Notice(n) => {
            format!("NOT|{}|{}|{:?}", n.id, n.timestamp, n.action)
        }
    }
}

#[test]
fn seeded_generators_are_deterministic_and_distinct_seeds_diverge() {
    let mut a = MockGenerator::seeded(42);
    let mut b = MockGenerator::seeded(42);
    let mut c = MockGenerator::seeded(99);

    let seq_a: Vec<String> = a.next_batch(200).iter().map(event_fingerprint).collect();
    let seq_b: Vec<String> = b.next_batch(200).iter().map(event_fingerprint).collect();
    let seq_c: Vec<String> = c.next_batch(200).iter().map(event_fingerprint).collect();

    assert_eq!(seq_a, seq_b);
    assert_ne!(seq_a, seq_c);
}

#[test]
fn usernames_cover_all_five_patterns_and_honor_twitch_invariants() {
    let generator = MockGenerator::new(GeneratorConfig {
        seed: Some(7),
        roster: RosterConfig {
            initial_size: 250,
            max_size: 250,
            ..RosterConfig::default()
        },
        chatter: ChatterConfig {
            non_ascii_display_name_chance: 0.15,
            ..ChatterConfig::default()
        },
        ..GeneratorConfig::default()
    });

    let mut seen_logins = HashSet::new();
    let mut saw_single = false;
    let mut saw_underscore = false;
    let mut saw_numeric = false;
    let mut saw_underscore_numeric = false;
    let mut saw_camelcase = false;
    let mut saw_non_ascii = false;

    for chatter in generator.roster() {
        assert!(
            (3..=25).contains(&chatter.login.len()),
            "login length out of bounds: {}",
            chatter.login
        );
        assert!(
            !chatter.login.starts_with('_'),
            "login started with underscore: {}",
            chatter.login
        );
        assert!(
            chatter
                .login
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'),
            "login had invalid chars: {}",
            chatter.login
        );
        assert!(
            seen_logins.insert(chatter.login.clone()),
            "duplicate login in roster: {}",
            chatter.login
        );

        let has_underscore = chatter.login.contains('_');
        let has_digit = chatter.login.bytes().any(|b| b.is_ascii_digit());
        if !chatter.display_name.is_ascii() {
            saw_non_ascii = true;
        } else {
            let uppercase_count = chatter
                .display_name
                .chars()
                .filter(|c| c.is_ascii_uppercase())
                .count();
            if !has_underscore && !has_digit && uppercase_count >= 2 {
                saw_camelcase = true;
            } else if has_underscore && has_digit {
                saw_underscore_numeric = true;
            } else if has_underscore {
                saw_underscore = true;
            } else if has_digit {
                saw_numeric = true;
            } else {
                saw_single = true;
            }
        }
    }

    assert!(saw_single, "expected Single pattern");
    assert!(saw_underscore, "expected Underscore pattern");
    assert!(saw_numeric, "expected Numeric pattern");
    assert!(saw_underscore_numeric, "expected UnderscoreNumeric pattern");
    assert!(saw_camelcase, "expected CamelCase pattern");
    assert!(saw_non_ascii, "expected non-ASCII display names");
}

#[test]
fn emote_and_badge_pools_respect_configuration_and_deduplicate_badge_sets() {
    let custom_emotes = vec!["AlphaEmote".to_owned(), "BetaEmote".to_owned()];
    let mut custom_gen = MockGenerator::new(GeneratorConfig {
        seed: Some(11),
        emotes: EmotePoolConfig::Custom(custom_emotes.clone()),
        messages: MessageConfig {
            archetypes: ArchetypeWeights {
                emote_only: 100,
                short_reaction: 0,
                commentary: 0,
                question: 0,
                hype_combo: 0,
                mention_reply: 0,
                multi_clause: 0,
            },
            ..MessageConfig::default()
        },
        ..GeneratorConfig::default()
    });
    for _ in 0..40 {
        let msg = custom_gen.next_chat_message();
        for token in msg.text.split_whitespace() {
            assert!(
                custom_emotes.iter().any(|e| e == token),
                "unexpected emote token {token:?} in {:?}",
                msg.text
            );
        }
    }

    // Empty Custom emote pool disables emotes and gracefully falls back from EmoteOnly.
    let mut no_emote_gen = MockGenerator::new(GeneratorConfig {
        seed: Some(12),
        emotes: EmotePoolConfig::Custom(Vec::new()),
        messages: MessageConfig {
            archetypes: ArchetypeWeights {
                emote_only: 100,
                short_reaction: 0,
                commentary: 0,
                question: 0,
                hype_combo: 0,
                mention_reply: 0,
                multi_clause: 0,
            },
            emote_chance: 1.0,
            ..MessageConfig::default()
        },
        ..GeneratorConfig::default()
    });
    for _ in 0..40 {
        let msg = no_emote_gen.next_chat_message();
        assert!(!msg.text.trim().is_empty());
        for fallback in FALLBACK_EMOTES {
            assert!(
                !msg.text.split_whitespace().any(|w| w == *fallback),
                "fallback emote {fallback} leaked into empty-emote stream: {:?}",
                msg.text
            );
        }
    }

    // Dynamic set_emotes swaps pool in place.
    no_emote_gen.set_emotes(EmotePoolConfig::Custom(vec!["FreshEmote".to_owned()]));
    let swapped = no_emote_gen.next_chat_message();
    assert!(swapped.text.split_whitespace().all(|w| w == "FreshEmote"));

    // Default fallback emits from FALLBACK_EMOTES and deduplicates badge set_ids per chatter.
    let mut fallback_gen = MockGenerator::new(GeneratorConfig {
        seed: Some(13),
        emotes: EmotePoolConfig::DefaultFallback,
        chatter: ChatterConfig {
            badge_chance: 1.0,
            max_badges: 4,
            ..ChatterConfig::default()
        },
        roster: RosterConfig {
            initial_size: 40,
            max_size: 40,
            ..RosterConfig::default()
        },
        ..GeneratorConfig::default()
    });
    for chatter in fallback_gen.roster() {
        let mut seen_sets = HashSet::new();
        for badge in &chatter.badges {
            assert!(
                seen_sets.insert(badge.set_id.as_str()),
                "duplicate badge set_id {:?} on chatter {}",
                badge.set_id,
                chatter.login
            );
        }
    }
    let mut saw_fallback = false;
    for _ in 0..50 {
        let msg = fallback_gen.next_chat_message();
        if msg
            .text
            .split_whitespace()
            .any(|token| FALLBACK_EMOTES.contains(&token))
        {
            saw_fallback = true;
            break;
        }
    }
    assert!(saw_fallback, "expected at least one fallback emote");
}

#[test]
fn aggressive_transforms_preserve_emotes_mentions_and_parts_invariant() {
    let custom_emotes = vec!["peepoHappy".to_owned(), "catJAM".to_owned()];
    let mut generator = MockGenerator::new(GeneratorConfig {
        seed: Some(77),
        emotes: EmotePoolConfig::Custom(custom_emotes.clone()),
        viewer_login: Some("TestViewer".to_owned()),
        messages: MessageConfig {
            emote_chance: 1.0,
            mention_chance: 0.5,
            viewer_mention_chance: 0.3,
            caps_chance: 1.0,
            elongation_chance: 1.0,
            punctuation_chance: 1.0,
            ..MessageConfig::default()
        },
        ..GeneratorConfig::default()
    });

    let mut saw_exact_emote = false;
    let mut saw_mention = false;
    for _ in 0..150 {
        let msg = generator.next_chat_message();
        assert!(!msg.text.is_empty());
        assert_eq!(msg.text, msg.text.trim());
        assert_eq!(
            reconstruct_parts(&msg.parts),
            msg.text,
            "parts reconstruction diverged from text"
        );
        for token in msg.text.split_whitespace() {
            for emote in &custom_emotes {
                if token.eq_ignore_ascii_case(emote) {
                    assert_eq!(
                        token, emote,
                        "emote case/spelling mutated under caps/elongation: {token} vs {emote}"
                    );
                    saw_exact_emote = true;
                }
            }
        }
        for part in &msg.parts {
            if let MessagePart::Mention(mention) = part {
                assert!(mention.text.starts_with('@'));
                assert_eq!(mention.text[1..], mention.login);
                saw_mention = true;
            }
        }
    }

    assert!(saw_exact_emote, "expected exact-cased emotes");
    assert!(saw_mention, "expected structured mentions");
}

#[test]
fn moderation_and_notice_events_preserve_relational_integrity() {
    let mut generator = MockGenerator::new(GeneratorConfig {
        seed: Some(1234),
        roster: RosterConfig {
            initial_size: 16,
            max_size: 40,
            recent_message_capacity: 64,
            ..RosterConfig::default()
        },
        events: EventWeights {
            chat: 600,
            moderation_delete: 120,
            moderation_clear_user: 80,
            moderation_clear_chat: 40,
            notice_timeout: 80,
            notice_ban: 50,
            notice_clear_chat: 30,
        },
        ..GeneratorConfig::default()
    });

    let mut emitted_messages: HashMap<String, String> = HashMap::new();
    let mut deleted_ids: HashSet<String> = HashSet::new();
    let mut banned_users: HashSet<String> = HashSet::new();
    let mut saw_delete = false;
    let mut saw_clear_user = false;
    let mut saw_clear_chat = false;
    let mut saw_timeout = false;
    let mut saw_ban = false;
    let mut saw_notice_clear = false;

    for event in generator.next_batch(400) {
        match event {
            IncomingChatEvent::Message(msg) => {
                assert!(
                    !banned_users.contains(&msg.author_id),
                    "banned user {} emitted a subsequent chat message",
                    msg.author_id
                );
                emitted_messages.insert(msg.id, msg.author_id);
            }
            IncomingChatEvent::Moderation(ev) => match ev.action {
                ModerationAction::MessageDeleted { target, message_id } => {
                    let prior_author = emitted_messages
                        .get(&message_id)
                        .expect("deleted message_id must reference a previously emitted message");
                    assert_eq!(prior_author, &target.user_id);
                    assert!(
                        deleted_ids.insert(message_id),
                        "message must never be deleted twice"
                    );
                    saw_delete = true;
                }
                ModerationAction::UserMessagesCleared { target } => {
                    assert!(generator.chatter_by_id(&target.user_id).is_some());
                    saw_clear_user = true;
                }
                ModerationAction::ChatCleared => {
                    saw_clear_chat = true;
                }
            },
            IncomingChatEvent::Notice(notice) => match notice.action {
                NoticeAction::UserTimedOut {
                    user_id,
                    duration_secs,
                    ..
                } => {
                    assert!(duration_secs > 0);
                    assert!(generator.chatter_by_id(&user_id).is_some());
                    saw_timeout = true;
                }
                NoticeAction::UserBanned { user_id, .. } => {
                    assert!(generator.chatter_by_id(&user_id).is_some());
                    banned_users.insert(user_id);
                    saw_ban = true;
                }
                NoticeAction::ChatCleared => {
                    saw_notice_clear = true;
                }
            },
        }
    }

    assert!(saw_delete);
    assert!(saw_clear_user);
    assert!(saw_clear_chat);
    assert!(saw_timeout);
    assert!(saw_ban);
    assert!(saw_notice_clear);

    // ChatCleared empties the deletable history immediately.
    let mut clear_gen = MockGenerator::new(GeneratorConfig {
        seed: Some(9),
        events: EventWeights {
            chat: 0,
            moderation_delete: 1,
            moderation_clear_user: 0,
            moderation_clear_chat: 0,
            notice_timeout: 0,
            notice_ban: 0,
            notice_clear_chat: 1,
        },
        ..GeneratorConfig::default()
    });
    let _ = clear_gen.next_chat_message();
    let _ = clear_gen.next_notice_event(); // ChatCleared
                                           // Subsequent moderation delete has no deletable message left.
    assert!(clear_gen.build_moderation_delete().is_none());
}

#[test]
fn generated_events_flow_through_parser_and_chat_ingress() {
    let cache = EmoteCache::new("mock".into(), "Test".into());
    for name in ["Kappa", "catJAM"] {
        cache.set_emote(
            name.to_owned(),
            Emote {
                id: format!("id-{name}"),
                name: name.to_owned(),
                ..Default::default()
            },
        );
    }

    let engine = ChatEngine::new(ChatSettings::default());
    engine.configure_notifications(NotificationSettings {
        desktop_enabled: true,
        mention_alert_mode: MentionAlertMode::EveryJoinedChat,
        ..Default::default()
    });
    let provider_id = ProviderId::new("mock");
    let feed = engine.subscribe_provider(provider_id, FeedScope::Channel("mockchannel".into()));
    let _ = feed.poll();

    let mut ctx = FixtureContext::default();
    ctx.caches.push(cache.clone());
    ctx.badge = Some(Arc::new(Badge {
        set_id: "vip".into(),
        id: "1".into(),
        image_url_1x: "https://example.com/vip.png".into(),
        ..Default::default()
    }));
    ctx.recipient = Some(MentionRecipient {
        user_id: "viewer-1".into(),
        login: "jerod".into(),
    });
    let ingress = ChatIngress::new(&engine, provider_id, ctx);

    let mut generator = MockGenerator::new(GeneratorConfig {
        seed: Some(2026),
        viewer_login: Some("jerod".into()),
        emotes: EmotePoolConfig::Custom(vec!["Kappa".into(), "catJAM".into()]),
        messages: MessageConfig {
            emote_chance: 0.9,
            mention_chance: 0.4,
            viewer_mention_chance: 0.5,
            ..MessageConfig::default()
        },
        events: EventWeights {
            chat: 750,
            moderation_delete: 80,
            moderation_clear_user: 40,
            moderation_clear_chat: 20,
            notice_timeout: 50,
            notice_ban: 40,
            notice_clear_chat: 20,
        },
        ..GeneratorConfig::default()
    });

    let mut saw_parsed_emote = false;
    let mut saw_parsed_mention_identity = false;
    let mut saw_desktop_mention = false;
    let mut saw_notice = false;
    let mut saw_moderation = false;

    for event in generator.next_batch(160) {
        match &event {
            IncomingChatEvent::Message(msg) => {
                // Timestamps parse cleanly in both jiff and twitch_api.
                let _: jiff::Timestamp = msg.timestamp.parse().expect("valid jiff timestamp");
                let _ = twitch_api::types::Timestamp::new(msg.timestamp.clone())
                    .expect("valid twitch_api timestamp");

                let parsed = Parser::parse_message(&msg.text, &msg.parts, &cache);
                let reconstructed: String = parsed.fragments.iter().map(fragment_text).collect();
                assert_eq!(reconstructed, msg.text);
                if parsed
                    .fragments
                    .iter()
                    .any(|f| matches!(f, Fragment::Emote(_)))
                {
                    saw_parsed_emote = true;
                }
                if parsed.fragments.iter().any(|f| {
                    matches!(
                        f,
                        Fragment::Mention(m) if m.user_id.is_some() && m.display_name.is_some()
                    )
                }) {
                    saw_parsed_mention_identity = true;
                }
            }
            IncomingChatEvent::Moderation(ev) => {
                let _: jiff::Timestamp = ev.ts.parse().expect("valid mod jiff timestamp");
                let _ = twitch_api::types::Timestamp::new(ev.ts.clone())
                    .expect("valid mod twitch_api timestamp");
                saw_moderation = true;
            }
            IncomingChatEvent::Notice(notice) => {
                let _: jiff::Timestamp = notice
                    .timestamp
                    .parse()
                    .expect("valid notice jiff timestamp");
                let _ = twitch_api::types::Timestamp::new(notice.timestamp.clone())
                    .expect("valid notice twitch_api timestamp");
                let formatted = format_notice(notice.clone());
                assert!(!formatted.segments.is_empty());
                saw_notice = true;
            }
        }

        match ingress.submit(event) {
            IngestOutcome::Accepted(alert) => {
                if alert.is_some() {
                    saw_desktop_mention = true;
                }
            }
            IngestOutcome::Rejected => panic!("expected generated event to be accepted by ingress"),
        }
    }

    assert!(saw_parsed_emote);
    assert!(saw_parsed_mention_identity);
    assert!(saw_desktop_mention);
    assert!(saw_notice);
    assert!(saw_moderation);

    let history = engine.history_for(provider_id, "mockchannel");
    assert!(history
        .iter()
        .any(|entry| matches!(entry, ChatTimelineEntry::Chat(_))));
    assert!(history
        .iter()
        .any(|entry| matches!(entry, ChatTimelineEntry::System(_))));

    let frames = feed.poll();
    assert!(frames
        .iter()
        .any(|frame| matches!(frame.event, FeedEvent::Moderation { .. })));
}

#[test]
fn messages_have_high_uniqueness_and_varied_lengths() {
    let mut generator = MockGenerator::seeded(314159);
    let mut unique = HashSet::new();
    let mut saw_short = false;
    let mut saw_medium = false;
    let mut saw_long = false;

    for _ in 0..500 {
        let msg = generator.next_chat_message();
        let len = msg.text.chars().count();
        if len <= 15 {
            saw_short = true;
        } else if len <= 45 {
            saw_medium = true;
        } else {
            saw_long = true;
        }
        unique.insert(msg.text);
    }

    let uniqueness = unique.len() as f64 / 500.0;
    assert!(
        uniqueness >= 0.85,
        "expected >= 85% unique texts across 500 messages, got {:.1}% ({}/500)",
        uniqueness * 100.0,
        unique.len()
    );
    assert!(saw_short, "expected short messages");
    assert!(saw_medium, "expected medium messages");
    assert!(saw_long, "expected longer multi-clause messages");
}

#[test]
fn shared_chatter_pool_keeps_identities_immutable_and_bans_channel_local() {
    let pool = Arc::new(ChatterPool::with_reserved(
        "pepo-dev-user-",
        ["pepo-dev-user-1".to_owned(), "viewer-1".to_owned()],
        ["Jerod".to_owned(), "dev_live".to_owned(), "dusk".to_owned()],
    ));

    let room_a = ChatRoomInfo {
        broadcaster_id: "pepo-dev-1".into(),
        broadcaster_login: "dev_live".into(),
        broadcaster_name: "DevLive".into(),
    };
    let room_b = ChatRoomInfo {
        broadcaster_id: "pepo-dev-3".into(),
        broadcaster_login: "dev_mod".into(),
        broadcaster_name: "DevMod".into(),
    };

    let mut gen_a = MockGenerator::new(GeneratorConfig {
        room: room_a,
        seed: Some(101),
        chatter_pool: Some(Arc::clone(&pool)),
        roster: RosterConfig {
            initial_size: 12,
            max_size: 24,
            new_chatter_chance: 0.25,
            shared_pool_reuse_chance: 0.85,
            ..RosterConfig::default()
        },
        events: EventWeights {
            chat: 820,
            moderation_delete: 0,
            moderation_clear_user: 0,
            moderation_clear_chat: 0,
            notice_timeout: 0,
            notice_ban: 180,
            notice_clear_chat: 0,
        },
        ..GeneratorConfig::default()
    });
    let mut gen_b = MockGenerator::new(GeneratorConfig {
        room: room_b,
        seed: Some(202),
        chatter_pool: Some(Arc::clone(&pool)),
        roster: RosterConfig {
            initial_size: 12,
            max_size: 24,
            new_chatter_chance: 0.25,
            shared_pool_reuse_chance: 0.85,
            ..RosterConfig::default()
        },
        events: EventWeights {
            chat: 1000,
            moderation_delete: 0,
            moderation_clear_user: 0,
            moderation_clear_chat: 0,
            notice_timeout: 0,
            notice_ban: 0,
            notice_clear_chat: 0,
        },
        ..GeneratorConfig::default()
    });

    let mut id_to_identity: HashMap<String, (String, String, String)> = HashMap::new();
    let mut login_to_id: HashMap<String, String> = HashMap::new();
    let mut seen_in_a: HashSet<String> = HashSet::new();
    let mut seen_in_b: HashSet<String> = HashSet::new();
    let mut banned_in_a: HashSet<String> = HashSet::new();
    let mut banned_in_a_spoke_in_b = false;

    for _ in 0..250 {
        match gen_a.next_event() {
            IncomingChatEvent::Message(msg) => {
                assert!(msg.author_id.starts_with("pepo-dev-user-"));
                assert_ne!(msg.author_id, "pepo-dev-user-1");
                assert_ne!(msg.author_id, "viewer-1");
                assert!(!["jerod", "dev_live", "dusk"].contains(&msg.author_login.as_str()));
                assert!(
                    !banned_in_a.contains(&msg.author_id),
                    "user {} banned in channel A spoke again in channel A",
                    msg.author_id
                );
                seen_in_a.insert(msg.author_id.clone());
                let tuple = (msg.author_login.clone(), msg.author_name, msg.color);
                if let Some(prev) = id_to_identity.insert(msg.author_id.clone(), tuple.clone()) {
                    assert_eq!(prev, tuple, "identity mutated for {}", msg.author_id);
                }
                if let Some(prev_id) =
                    login_to_id.insert(msg.author_login.clone(), msg.author_id.clone())
                {
                    assert_eq!(
                        prev_id, msg.author_id,
                        "login {} reassigned from {} to {}",
                        msg.author_login, prev_id, msg.author_id
                    );
                }
            }
            IncomingChatEvent::Notice(notice) => {
                if let NoticeAction::UserBanned { user_id, .. } = notice.action {
                    banned_in_a.insert(user_id);
                }
            }
            IncomingChatEvent::Moderation(_) => {}
        }

        let msg_b = gen_b.next_chat_message();
        assert!(msg_b.author_id.starts_with("pepo-dev-user-"));
        assert_ne!(msg_b.author_id, "pepo-dev-user-1");
        assert!(!["jerod", "dev_live", "dusk"].contains(&msg_b.author_login.as_str()));
        seen_in_b.insert(msg_b.author_id.clone());
        if banned_in_a.contains(&msg_b.author_id) {
            banned_in_a_spoke_in_b = true;
        }
        let tuple = (msg_b.author_login.clone(), msg_b.author_name, msg_b.color);
        if let Some(prev) = id_to_identity.insert(msg_b.author_id.clone(), tuple.clone()) {
            assert_eq!(prev, tuple, "identity mutated for {}", msg_b.author_id);
        }
        if let Some(prev_id) =
            login_to_id.insert(msg_b.author_login.clone(), msg_b.author_id.clone())
        {
            assert_eq!(
                prev_id, msg_b.author_id,
                "login {} reassigned from {} to {}",
                msg_b.author_login, prev_id, msg_b.author_id
            );
        }
    }

    assert!(pool.len() > 0);
    assert!(
        seen_in_a.intersection(&seen_in_b).next().is_some(),
        "expected shared chatters to appear across both channels"
    );
    assert!(!banned_in_a.is_empty(), "expected bans in channel A");
    assert!(
        banned_in_a_spoke_in_b,
        "expected a chatter banned in channel A to remain able to speak in channel B"
    );
}

#[test]
fn sample_event_stream_preview() {
    let mut generator = MockGenerator::seeded(20261224);
    let batch = generator.next_batch(30);
    assert_eq!(batch.len(), 30);
    for (idx, event) in batch.iter().enumerate() {
        match event {
            IncomingChatEvent::Message(msg) => {
                println!(
                    "[{idx:02}] {} ({}) [{}]: {}",
                    msg.author_name, msg.author_login, msg.color, msg.text
                );
            }
            IncomingChatEvent::Moderation(ev) => {
                println!("[{idx:02}] <MOD> {:?}", ev.action);
            }
            IncomingChatEvent::Notice(notice) => {
                println!("[{idx:02}] <NOTICE> {:?}", notice.action);
            }
        }
    }
}
