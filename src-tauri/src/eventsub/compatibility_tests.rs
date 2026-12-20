use super::*;
use crate::badgemanager::Badge;
use crate::chat::ingress::{tests::FixtureContext, ChatIngress, IncomingMessage, IngestOutcome};
use crate::chat::{ChatEngine, ProviderId};
use crate::emote::cache::{EmoteCache, EmoteCacheTrait};
use crate::message::{Fragment, MessagePart};
use crate::types::ChatSettings;
use compatibility::{decode, DecodedFrame};
use diagnostics_tests::chat_frame;
use serde_json::{json, Value};
use std::fmt::{self, Write};
use std::sync::mpsc::sync_channel;
use tracing::field::Visit;
use tracing_subscriber::{layer::Context, prelude::*, Layer};

fn deliver(frame: &Value) -> IncomingChatEvent {
    let (sender, receiver) = sync_channel(1);
    assert!(
        process_frame(&frame.to_string(), &sender, EventSubSettings::default())
            .unwrap()
            .is_none()
    );
    match receiver.try_recv().expect("chat notification delivered") {
        EventSubMessage::Chat(notification) => notification,
        other => panic!("unexpected event: {other:?}"),
    }
}

fn chat(event: IncomingChatEvent) -> IncomingMessage {
    match event {
        IncomingChatEvent::Message(message) => message,
        other => panic!("unexpected chat event: {other:?}"),
    }
}

fn ignored(frame: &Value) {
    assert!(matches!(
        decode(&frame.to_string()),
        Ok(DecodedFrame::Ignored)
    ));
    let (sender, receiver) = sync_channel(1);
    process_frame(&frame.to_string(), &sender, EventSubSettings::default()).unwrap();
    assert!(receiver.try_recv().is_err());
}

fn failure(frame: &Value) -> Value {
    let text = frame.to_string();
    let diagnostic = decode(&text).err().expect("invalid frame rejected");
    serde_json::to_value(diagnostic).unwrap()
}

fn emote_fragment() -> Value {
    json!({"type": "emote", "text": "Kappa", "emote": {
        "id": "25", "emote_set_id": "0", "owner_id": "123", "format": ["static"]
    }})
}

#[test]
fn reported_gif_falls_back_without_losing_text_emotes_or_identity() {
    let mut frame = chat_frame();
    frame["payload"]["event"]["message"] = json!({
        "text": "before Kappa GIF after",
        "fragments": [
            {"type": "text", "text": "before "},
            emote_fragment(),
            {"type": "gif", "text": " GIF", "gif": {
                "id": "private-gif-id", "url": "https://example.invalid/private-gif"
            }, "emote": null, "cheermote": null, "mention": null},
            {"type": "text", "text": " after"}
        ]
    });
    let payload = chat(deliver(&frame));
    assert!(matches!(payload.message_type, ChannelMessageType::Text));
    assert_eq!(payload.text, "before Kappa GIF after");
    assert_eq!(payload.id, "private-chat-id");
    assert_eq!(payload.room.broadcaster_id, "123");
    assert_eq!(payload.author_id, "456");
    assert!(matches!(payload.parts[1], MessagePart::Emote { .. }));
    assert!(matches!(&payload.parts[2], MessagePart::Text(text) if text == " GIF"));

    let MessagePart::Emote { text, emote, .. } = &payload.parts[1] else {
        unreachable!()
    };
    let native = ingress::emote_from_reference(text, emote, |_| Some("Channel".into()));
    let twitch = EmoteCache::from_emotes("123".into(), "Twitch".into(), vec![native.clone()]);
    let preferred = EmoteCache::new("123".into(), "BTTV".into());
    for expected in ["25", "preferred"] {
        if expected == "preferred" {
            preferred.set_emote(
                text.clone(),
                crate::emote::Emote {
                    id: expected.into(),
                    provider: "BTTV".into(),
                    ..native.clone()
                },
            );
        }
        let engine = ChatEngine::new(ChatSettings::default());
        let ingress = ChatIngress::new(
            &engine,
            ProviderId::TWITCH,
            FixtureContext {
                caches: vec![preferred.clone(), twitch.clone()],
                ..Default::default()
            },
        );
        assert!(matches!(
            ingress.submit(deliver(&frame)),
            IngestOutcome::Accepted(None)
        ));
        let history = engine.history_for(crate::chat::ProviderId::TWITCH, "private_streamer");
        let message = history[0].as_chat().unwrap();
        assert!(
            matches!(&message.fragments[1], Fragment::Emote(fragment) if fragment.emote.id == expected)
        );
        assert!(
            matches!(&message.fragments[2], Fragment::Text(fragment) if fragment.text == " GIF after")
        );
    }
}

fn assert_emote_owner(
    mut fragments: Vec<Value>,
    expected_lookup: Option<&str>,
    owner: Option<&str>,
) {
    fragments.push(json!({"type": "text", "text": " after"}));
    let mut frame = chat_frame();
    frame["payload"]["event"]["message"] = json!({
        "text": "before Kappa after",
        "fragments": fragments,
    });
    let event = deliver(&frame);
    let IncomingChatEvent::Message(message) = &event else {
        panic!("expected chat message");
    };
    let MessagePart::Emote { text, emote } = &message.parts[1] else {
        panic!("expected emote fragment");
    };

    let mut lookup = None;
    let native = ingress::emote_from_reference(text, emote, |owner_id| {
        lookup = Some(owner_id.to_owned());
        owner.map(str::to_owned)
    });
    assert_eq!(lookup.as_deref(), expected_lookup);

    let cache = EmoteCache::from_emotes("123".into(), "Twitch".into(), vec![native]);
    let engine = ChatEngine::new(ChatSettings::default());
    let ingress = ChatIngress::new(
        &engine,
        ProviderId::TWITCH,
        FixtureContext {
            caches: vec![cache],
            ..Default::default()
        },
    );
    assert!(matches!(
        ingress.submit(event),
        IngestOutcome::Accepted(None)
    ));
    let history = engine.history_for(ProviderId::TWITCH, "private_streamer");
    let message = history[0].as_chat().unwrap();
    let Fragment::Emote(fragment) = &message.fragments[1] else {
        panic!("expected rendered emote");
    };
    assert_eq!(fragment.emote.id, "25");
    assert_eq!(fragment.emote.provider, "Twitch");
    assert_eq!(fragment.emote.scope, owner.unwrap_or_default());
    assert_eq!(
        fragment.emote.url,
        "https://static-cdn.jtvnw.net/emoticons/v2/25/static/dark/3.0"
    );
}

#[test]
fn unusable_emote_owner_values_skip_lookup() {
    for owner_id in ["twitch", "0", "", " 123", "12x", "１２３"] {
        let mut emote = emote_fragment();
        emote["emote"]["owner_id"] = json!(owner_id);
        assert_emote_owner(
            vec![json!({"type": "text", "text": "before "}), emote],
            None,
            None,
        );
    }
}

#[test]
fn missing_and_null_emote_owners_are_recovered() {
    for omit_owner in [false, true] {
        let mut emote = emote_fragment();
        let fields = emote["emote"].as_object_mut().unwrap();
        if omit_owner {
            fields.remove("owner_id");
        } else {
            fields.insert("owner_id".into(), Value::Null);
        }

        let mut fragments = vec![json!({"type": "text", "text": "before "}), emote];
        assert_emote_owner(fragments.clone(), None, None);
        fragments.push(json!({"type": "gif", "text": null}));
        assert_emote_owner(fragments, None, None);
    }
}

#[test]
fn valid_emote_owners_are_looked_up_and_emotes_survive_missing_names() {
    for owner in [Some("Emote Owner"), None] {
        assert_emote_owner(
            vec![json!({"type": "text", "text": "before "}), emote_fragment()],
            Some("123"),
            owner,
        );
    }
}

#[test]
fn decoded_badges_and_structured_mentions_reach_the_shared_pipeline() {
    let mut frame = chat_frame();
    frame["payload"]["event"]["message"] = json!({
        "text": "🌱 @MaYa",
        "fragments": [
            {"type": "text", "text": "🌱 "},
            {"type": "mention", "text": "@MaYa", "mention": {
                "user_id": "789", "user_login": "maya", "user_name": "Maya"
            }}
        ]
    });
    frame["payload"]["event"]["badges"] = json!([{"set_id":"subscriber", "id":"12", "info":"24"}]);
    let badge = Badge {
        set_id: "subscriber".into(),
        id: "12".into(),
        title: "Subscriber".into(),
        image_url_4x: "https://example.invalid/subscriber.png".into(),
        ..Default::default()
    };
    for resolved in [None, Some(std::sync::Arc::new(badge))] {
        let engine = ChatEngine::new(ChatSettings::default());
        let ingress = ChatIngress::new(
            &engine,
            ProviderId::TWITCH,
            FixtureContext {
                badge: resolved.clone(),
                ..Default::default()
            },
        );
        assert!(matches!(
            ingress.submit(deliver(&frame)),
            IngestOutcome::Accepted(None)
        ));
        let history = engine.history_for(crate::chat::ProviderId::TWITCH, "private_streamer");
        let message = history[0].as_chat().unwrap();
        assert!(matches!(&message.fragments[0], Fragment::Text(part) if part.text == "🌱 "));
        assert!(
            matches!(&message.fragments[1], Fragment::Mention(part) if part.user_id.as_deref() == Some("789") && part.display_name.as_deref() == Some("Maya"))
        );
        let badge_ref = &message.badges[0];
        assert_eq!(badge_ref.set_id, "subscriber");
        assert_eq!(badge_ref.id, "12");
        assert_eq!(badge_ref.info, "24");
        assert_eq!(badge_ref.badge, resolved.unwrap_or_default());
    }
}

#[test]
fn future_fragments_use_available_text_and_omit_fragments_without_text() {
    let mut frame = chat_frame();
    frame["payload"]["event"]["message"] = json!({"text": "", "fragments": [
        {"type": "text", "text": "before "},
        {"type": "future_content", "text": "readable"},
        {"type": "future_without_text"},
        {"type": "gif", "text": null},
        {"type": "future_empty_text", "text": ""},
        {"type": "text", "text": " after"}
    ]});
    let message = chat(deliver(&frame));
    assert_eq!(message.text, "before readable after");
    assert_eq!(message.parts.len(), 3);
}

#[test]
fn future_message_types_preserve_chat_with_an_unknown_type_override() {
    for kind in ["future_message", "unknown", "future_highlight"] {
        let mut frame = chat_frame();
        frame["payload"]["event"]["message_type"] = json!(kind);
        let message = chat(deliver(&frame));
        assert!(matches!(message.message_type, ChannelMessageType::Unknown));
        assert_eq!(message.text, "private chat text");
    }
}

#[test]
fn known_message_types_keep_their_original_meaning() {
    for kind in [
        "text",
        "channel_points_highlighted",
        "channel_points_sub_only",
        "user_intro",
        "power_ups_gigantified_emote",
        "power_ups_message_effect",
    ] {
        let mut frame = chat_frame();
        frame["payload"]["event"]["message_type"] = json!(kind);
        frame["payload"]["event"]["message"]["fragments"][0]["type"] = json!("future_content");
        assert_eq!(
            serde_json::to_value(&chat(deliver(&frame)).message_type).unwrap(),
            kind
        );
    }
}

#[test]
fn unsupported_content_without_readable_text_is_omitted() {
    for text in ["", " \t"] {
        let mut frame = chat_frame();
        frame["payload"]["event"]["message"] = json!({"text": text, "fragments": [
            {"type": "gif", "gif": {"id": "private-gif"}},
            {"type": "future_content", "text": ""}
        ]});
        ignored(&frame);
    }
    let mut known = chat_frame();
    known["payload"]["event"]["message"] = json!({"text": "", "fragments": []});
    assert_eq!(chat(deliver(&known)).text, "");
}

fn unhandled_frame(event_type: &str, version: &str, notice: &str) -> Value {
    let mut frame = chat_frame();
    frame["metadata"]["subscription_type"] = json!(event_type);
    frame["metadata"]["subscription_version"] = json!(version);
    frame["payload"]["subscription"]["type"] = json!(event_type);
    frame["payload"]["subscription"]["version"] = json!(version);
    frame["payload"]["event"] = json!({"notice_type": notice,
        "watch_streak": {"channel_points_awarded": 350, "streak_count": 3},
        "message": {"text": "private notice", "fragments": []}
    });
    frame
}

#[test]
fn reported_watch_streak_and_other_unhandled_categories_are_ignored() {
    for (event_type, version, notice) in [
        ("channel.chat.notification", "1", "watch_streak"),
        ("channel.chat.notification", "1", "sub"),
        ("channel.chat.notification", "1", "future_notice"),
        ("channel.future.event", "1", "future_notice"),
        ("channel.chat.message", "999", ""),
        ("user.update", "1", ""),
    ] {
        ignored(&unhandled_frame(event_type, version, notice));
    }
}

#[test]
fn all_reader_removal_streams_reach_the_feed_with_independent_notification_ids() {
    use crate::chat::{FeedEvent, FeedScope};
    let engine = ChatEngine::new(ChatSettings::default());
    let ingress = ChatIngress::new(&engine, ProviderId::TWITCH, FixtureContext::default());
    let feed = engine.subscribe(FeedScope::Channel("room".into()));
    let other = engine.subscribe(FeedScope::Channel("other".into()));
    for (index, kind) in [
        "channel.chat.message_delete",
        "channel.chat.clear_user_messages",
        "channel.chat.clear",
    ]
    .into_iter()
    .enumerate()
    {
        let mut frame = chat_frame();
        frame["metadata"]["subscription_type"] = json!(kind);
        frame["metadata"]["message_id"] = json!(format!("notification-{index}"));
        frame["payload"]["subscription"]["type"] = json!(kind);
        frame["payload"]["event"] = json!({
            "broadcaster_user_id": "123", "broadcaster_user_login": "room", "broadcaster_user_name": "Room",
            "target_user_id": "456", "target_user_login": "viewer", "target_user_name": "Viewer", "message_id": "deleted-message-id"
        });
        let IncomingChatEvent::Moderation(event) = deliver(&frame) else {
            panic!("expected moderation event");
        };
        assert_eq!(event.notification_id, format!("notification-{index}"));
        assert_eq!(event.ts, frame["metadata"]["message_timestamp"]);
        let serialized = serde_json::to_value(&event).unwrap();
        if index == 0 {
            assert_eq!(serialized["action"]["message_id"], "deleted-message-id");
        }
        if index < 2 {
            assert_eq!(serialized["action"]["target"]["user_id"], "456");
        }
        if index == 1 {
            assert_eq!(serialized["action"]["type"], "user_messages_cleared");
            assert!(serialized["action"].get("duration_secs").is_none());
        }
        assert!(matches!(
            ingress.submit(IncomingChatEvent::Moderation(event.clone())),
            IngestOutcome::Accepted(None)
        ));
        assert!(matches!(
            ingress.submit(IncomingChatEvent::Moderation(event)),
            IngestOutcome::Rejected
        ));
    }
    let frames = feed.poll();
    assert_eq!(frames.len(), 4);
    assert!(frames[1..]
        .iter()
        .all(|frame| matches!(frame.event, FeedEvent::Moderation { .. })));
    assert!(engine
        .history_for(crate::chat::ProviderId::TWITCH, "room")
        .is_empty());
    assert_eq!(other.poll().len(), 1);
    engine.shutdown();
}

#[test]
fn invalid_notification_envelopes_are_errors_even_for_unhandled_content() {
    let valid = unhandled_frame("channel.future.event", "1", "future_notice");
    for pointer in [
        "/metadata/message_id",
        "/metadata/message_timestamp",
        "/metadata/subscription_type",
        "/metadata/subscription_version",
        "/payload/subscription/type",
        "/payload/subscription/version",
        "/payload/event",
    ] {
        let mut frame = valid.clone();
        *frame.pointer_mut(pointer).unwrap() = json!(123);
        assert_eq!(failure(&frame)["error_kind"], "schema", "{pointer}");
    }
    let mut missing = valid.clone();
    missing["metadata"]
        .as_object_mut()
        .unwrap()
        .remove("subscription_type");
    assert_eq!(
        failure(&missing)["reason"],
        "missing field `subscription_type`"
    );
    let mut mismatch = valid;
    mismatch["payload"]["subscription"]["version"] = json!("2");
    assert_eq!(failure(&mismatch)["field_path"], "payload.subscription");
}

#[test]
fn malformed_known_fields_are_not_hidden_by_compatibility_fallback() {
    let mut frame = chat_frame();
    frame["payload"]["event"]["message"]["fragments"] = json!([
        {"type": "gif", "text": null}, emote_fragment()
    ]);
    frame["payload"]["event"]["message"]["fragments"][1]["emote"]["owner_id"] = json!(123);
    let diagnostic = failure(&frame);
    assert_eq!(diagnostic["error_kind"], "schema");
    assert!(diagnostic["field_path"]
        .as_str()
        .unwrap()
        .contains("fragments[1]"));
    assert!(diagnostic["line"].is_null());
    assert!(diagnostic["column"].is_null());
    let sample: Value = serde_json::from_str(diagnostic["sample"].as_str().unwrap()).unwrap();
    assert_eq!(
        sample["payload"]["event"]["message"]["fragments"][0]["type"],
        "gif"
    );
    for pointer in [
        "/payload/event/message",
        "/payload/event/message_type",
        "/payload/event/badges",
        "/payload/event/message/text",
    ] {
        let mut invalid = chat_frame();
        invalid["payload"]["event"]["message_type"] = json!("future_message");
        *invalid.pointer_mut(pointer).unwrap() = json!(123);
        assert!(
            matches!(
                failure(&invalid)["error_kind"].as_str(),
                Some("schema" | "syntax")
            ),
            "{pointer}"
        );
    }
    frame["payload"]["event"]["message"]["fragments"][1]["emote"]["owner_id"] = json!({});
    assert_eq!(failure(&frame)["error_kind"], "schema");

    let mut missing_emote_id = emote_fragment();
    let fields = missing_emote_id["emote"].as_object_mut().unwrap();
    fields.remove("id");
    fields.insert("owner_id".into(), Value::Null);
    frame["payload"]["event"]["message"]["fragments"] = json!([missing_emote_id]);
    assert_eq!(failure(&frame)["reason"], "missing field `id`");

    let mut bad_text = chat_frame();
    bad_text["payload"]["event"]["message"]["fragments"][0] = json!({"type": "gif", "text": 123});
    assert_eq!(failure(&bad_text)["error_kind"], "schema");
}

#[test]
fn invalid_json_and_transport_types_remain_errors() {
    for frame in [
        "{",
        r#"{"metadata":{"message_type":"notification"}} trailing"#,
        "null",
    ] {
        assert!(decode(frame).is_err());
    }
    let mut frame = chat_frame();
    frame["metadata"]["message_type"] = json!("future_transport_message");
    assert!(matches!(
        failure(&frame)["error_kind"].as_str(),
        Some("schema" | "syntax")
    ));
}

#[test]
fn revocation_still_reaches_control_handling() {
    let mut frame = chat_frame();
    frame["metadata"]["message_type"] = json!("revocation");
    frame["payload"].as_object_mut().unwrap().remove("event");
    frame["payload"]["subscription"]["status"] = json!("authorization_revoked");
    let text = frame.to_string();
    assert!(matches!(
        decode(&text),
        Ok(DecodedFrame::Parsed(
            EventsubWebsocketData::Revocation { .. }
        ))
    ));
    frame["payload"]["subscription"]["status"] = json!(123);
    assert!(matches!(
        failure(&frame)["error_kind"].as_str(),
        Some("schema" | "syntax")
    ));
    frame["metadata"]["subscription_type"] = json!("channel.future.event");
    assert!(decode(&frame.to_string()).is_err());
}

#[test]
fn compatibility_does_not_hide_duplicate_known_fields() {
    let mut frame = chat_frame();
    frame["payload"]["event"]["message"]["fragments"][0]["type"] = json!("gif");
    let text = frame.to_string().replacen(
        "\"source_badges\":null",
        "\"source_badges\":null,\"source_badges\":null",
        1,
    );
    let diagnostic = decode(&text)
        .err()
        .expect("duplicate field must remain an error");
    let diagnostic = serde_json::to_value(diagnostic).unwrap();
    assert_eq!(diagnostic["reason"], "duplicate field `source_badges`");

    let mut frame = chat_frame();
    frame["payload"]["event"]["message"]["fragments"] = json!([emote_fragment()]);
    let text = frame
        .to_string()
        .replace(r#""owner_id":"123""#, r#""owner_id":null,"owner_id":"123""#);
    let diagnostic = decode(&text)
        .err()
        .expect("duplicate emote owner must fail");
    let diagnostic = serde_json::to_value(diagnostic).unwrap();
    assert_eq!(diagnostic["reason"], "duplicate field `owner_id`");
}

#[derive(Clone, Default)]
struct Recorder(Arc<Mutex<Vec<(tracing::Level, String)>>>);

#[derive(Default)]
struct Fields(String);

impl Visit for Fields {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn fmt::Debug) {
        write!(self.0, "{field}={value:?} ").unwrap();
    }
}

impl<S: tracing::Subscriber> Layer<S> for Recorder {
    fn on_event(&self, event: &tracing::Event<'_>, _: Context<'_, S>) {
        let mut fields = Fields::default();
        event.record(&mut fields);
        self.0
            .lock()
            .unwrap()
            .push((*event.metadata().level(), fields.0));
    }
}

#[test]
fn compatibility_emits_safe_debug_records_and_chat_continues_after_skipped_events() {
    if logging::run_log_test_in_child("eventsub::compatibility_tests::compatibility_emits_safe_debug_records_and_chat_continues_after_skipped_events") {
        return;
    }
    let recorder = Recorder::default();
    let subscriber = tracing_subscriber::registry()
        .with(recorder.clone())
        .with(tracing_subscriber::filter::LevelFilter::DEBUG);
    tracing::subscriber::with_default(subscriber, || {
        let (sender, receiver) = sync_channel(4);
        for frame in [
            unhandled_frame("channel.chat.notification", "1", "watch_streak"),
            unhandled_frame("private secret @ event", "1", "private secret @ notice"),
        ] {
            process_frame(&frame.to_string(), &sender, EventSubSettings::default()).unwrap();
        }
        let mut frame = chat_frame();
        frame["payload"]["event"]["message"]["fragments"][0]["type"] =
            json!("private secret @ fragment");
        frame["payload"]["event"]["message_type"] = json!("private secret @ message");
        process_frame(&frame.to_string(), &sender, EventSubSettings::default()).unwrap();
        process_frame(
            &chat_frame().to_string(),
            &sender,
            EventSubSettings::default(),
        )
        .unwrap();
        assert!(matches!(
            receiver.try_recv().unwrap(),
            EventSubMessage::Chat(_)
        ));
        assert!(matches!(
            receiver.try_recv().unwrap(),
            EventSubMessage::Chat(_)
        ));
        assert!(receiver.try_recv().is_err());
        let events = recorder.0.lock().unwrap();
        assert_eq!(events.len(), 3, "{events:?}");
        for (level, message) in events.iter() {
            assert_eq!(*level, tracing::Level::DEBUG, "{message}");
            for secret in [
                "private secret",
                "private chat text",
                "private notice",
                "private-envelope-id",
                "private-session-id",
                "private_chatter",
            ] {
                assert!(!message.contains(secret), "{message}");
            }
        }
        assert!(events[0].1.contains("watch_streak"));
        assert!(events[1].1.contains("<string>"));
    });
}
