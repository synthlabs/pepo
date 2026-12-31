use super::timeline::ChatTimelineEntry;
use super::*;
use serde_json::json;
use std::collections::HashSet;
use std::thread;

fn request(engine: &ChatEngine, revision: u64) -> ChatFeedRequest {
    ChatFeedRequest {
        epoch: engine.feed_context("window").epoch,
        revision,
    }
}

#[test]
fn matching_room_leases_and_failures_remain_provider_scoped() {
    let engine = ChatEngine::new(ChatSettings::default());
    let first = ProviderId::TWITCH;
    let second = ProviderId::new("fixture");
    let first_request = ChatFeedRequest {
        epoch: engine.feed_context("first").epoch,
        revision: 1,
    };
    let second_request = ChatFeedRequest {
        epoch: engine.feed_context("second").epoch,
        revision: 1,
    };
    let first_feed = engine.subscribe_provider(first, FeedScope::Channel("room".into()));
    let second_feed = engine.subscribe_provider(second, FeedScope::Channel("room".into()));
    for (provider, owner, request, feed) in [
        (first, "first", &first_request, &first_feed),
        (second, "second", &second_request, &second_feed),
    ] {
        assert!(engine.begin_request(owner, request));
        assert!(engine.attach_room(provider, owner, request, "room".into(), feed.id));
        assert_eq!(feed.poll().len(), 1);
    }
    engine.state.lock().unwrap().fail_room_for(
        first,
        "room",
        "lost connection".into(),
        Instant::now(),
    );
    assert!(matches!(
        first_feed.poll()[0].event,
        FeedEvent::Unavailable { .. }
    ));
    assert!(second_feed.poll().is_empty());
    engine.detach("first", &first_request);
    let state = engine.state.lock().unwrap();
    assert!(state.providers[&first].membership.foreground.is_empty());
    assert!(state.providers[&second]
        .membership
        .foreground
        .contains("room"));
    assert!(state.providers[&second].failures.is_empty());
}

fn attach(engine: &ChatEngine, request: &ChatFeedRequest, login: &str, feed_id: u64) -> bool {
    engine.begin_request("window", request)
        && engine.attach("window", request, login.into(), feed_id)
}

fn message(login: &str, id: usize) -> ChannelMessage {
    serde_json::from_value(json!({
        "ts": "2026-10-25T00:00:00Z", "broadcaster_user_id": login, "broadcaster_user_name": login,
        "broadcaster_user_login": login, "chatter_user_id": "user", "chatter_user_name": "User",
        "message_id": format!("{login}-{id}"), "text": format!("message {id}"),
        "fragments": [{"Text": {"index": 0, "text": format!("message {id}")}}],
        "message_type": "text", "badges": [], "color": "#ffffff", "translation": null, "index": id, "channel_sequence": 0
    }))
    .unwrap()
}
fn engine(limit: usize) -> Arc<ChatEngine> {
    ChatEngine::new(ChatSettings {
        message_limit: limit,
        ..Default::default()
    })
}

#[test]
fn room_and_user_feeds_deliver_prepared_timestamp_labels() {
    let e = engine(10);
    let first = message("a", 1);
    let raw = first.ts.clone();
    e.insert(first);
    let room = e.subscribe(FeedScope::Channel("a".into()));
    let user = e.subscribe(FeedScope::User {
        scope: UserHistoryScope::All,
        target: UserHistoryTarget {
            user_id: Some("user".into()),
            login: "user".into(),
        },
    });
    for feed in [room, user] {
        let frame = e.prepare_frame(feed.poll()[0].as_ref().clone());
        let FeedEvent::Snapshot { messages, .. } = frame.event else {
            panic!("expected snapshot")
        };
        let clock = frame.timestamp_format.unwrap();
        assert_eq!(clock.style, TimestampStyle::Short);
        let message = messages[0].as_chat().unwrap();
        assert_eq!(message.ts, raw);
        assert_eq!(message.formatted_time, e.timestamps.current().label(&raw));
        assert_eq!(
            message.timestamp_generation,
            e.timestamps.current().generation
        );
    }
}

#[test]
fn global_gap_excludes_delivered_frames_waiting_for_acknowledgement() {
    let e = engine(10);
    let feed = e.subscribe(FeedScope::All);
    for id in 0..DELIVERY_WINDOW {
        e.insert(message("a", id));
    }
    let delivered = feed.poll();
    feed.acknowledge(delivered[63].cursor);
    for id in DELIVERY_WINDOW..DELIVERY_WINDOW + FEED_CAPACITY + 1 {
        e.insert(message("a", id));
    }
    let recovery = feed.poll();
    assert!(matches!(
        recovery[0].event,
        FeedEvent::Gap {
            after: 128,
            through: 1153
        }
    ));
}

#[test]
fn failure_replays_per_feed_and_deduplicates_until_recovery() {
    let e = engine(2);
    let existing = e.subscribe(FeedScope::Channel("a".into()));
    existing.poll();
    let now = Instant::now();
    e.state.lock().unwrap().fail_room_for(
        crate::chat::ProviderId::TWITCH,
        "a",
        "403 Forbidden".into(),
        now,
    );
    assert_eq!(existing.poll().len(), 1);
    e.state.lock().unwrap().fail_room_for(
        crate::chat::ProviderId::TWITCH,
        "a",
        "403 Forbidden".into(),
        now,
    );
    assert!(existing.poll().is_empty());
    let reopened = e.subscribe(FeedScope::Channel("a".into()));
    let frames = reopened.poll();
    assert_eq!(frames.len(), 2);
    assert!(matches!(frames[1].event, FeedEvent::Unavailable { .. }));
    e.state
        .lock()
        .unwrap()
        .rooms_for_mut(crate::chat::ProviderId::TWITCH)
        .failures
        .remove("a");
    e.state.lock().unwrap().fail_room_for(
        crate::chat::ProviderId::TWITCH,
        "a",
        "403 Forbidden".into(),
        now,
    );
    assert_eq!(existing.poll().len(), 1);
    assert_eq!(
        e.state
            .lock()
            .unwrap()
            .rooms_for_mut(crate::chat::ProviderId::TWITCH)
            .failures["a"]
            .attempts,
        1
    );
}

#[test]
fn explicit_reopening_expedites_retry_without_resetting_failed_attempts() {
    let e = engine(2);
    let now = Instant::now();
    e.state.lock().unwrap().fail_room_for(
        crate::chat::ProviderId::TWITCH,
        "a",
        "403 Forbidden".into(),
        now,
    );
    let feed = e.subscribe(FeedScope::Channel("a".into()));
    let r = request(&e, 1);
    assert!(attach(&e, &r, "a", feed.id));
    let mut state = e.state.lock().unwrap();
    assert!(
        state
            .rooms_for_mut(crate::chat::ProviderId::TWITCH)
            .failures["a"]
            .retry_at
            < now + std::time::Duration::from_secs(5)
    );
    assert_eq!(
        state
            .rooms_for_mut(crate::chat::ProviderId::TWITCH)
            .failures["a"]
            .attempts,
        1
    );
}

#[test]
fn owner_tracking_is_bounded_and_stale_requests_cannot_reactivate() {
    let e = engine(2);
    let first = request(&e, 1);
    for revision in 1..=2000 {
        let r = request(&e, revision);
        let feed = e.subscribe(FeedScope::Channel("a".into()));
        assert!(attach(&e, &r, "a", feed.id));
        e.detach("window", &r);
        e.detach("window", &r);
    }
    assert!(!e.begin_request("window", &first));
    let state = e.state.lock().unwrap();
    assert_eq!(state.owners.len(), 1);
    assert!(state.leases.is_empty());
    assert!(state.subscribers.is_empty());
}

#[test]
fn renderer_and_session_epochs_reject_late_commands() {
    let e = engine(2);
    let old = request(&e, 500);
    e.close_owner("window");
    let current = request(&e, 1);
    assert_ne!(old.epoch, current.epoch);
    assert!(!e.begin_request("window", &old));
    assert!(e.begin_request("window", &current));
    e.detach("window", &old);
    let feed = e.subscribe(FeedScope::Channel("a".into()));
    assert!(e.attach("window", &current, "a".into(), feed.id));
    e.shutdown();
    assert!(!e.begin_request("window", &current));
    let next_session = engine(2);
    assert_ne!(next_session.feed_context("window").epoch, current.epoch);
    assert!(!next_session.begin_request("window", &current));
}

#[test]
fn acknowledgements_and_cancellation_are_bound_to_the_issuing_window() {
    let e = engine(2);
    let r = request(&e, 1);
    let feed = e.subscribe(FeedScope::Channel("a".into()));
    assert!(attach(&e, &r, "a", feed.id));
    feed.poll();
    e.feed_context("other");
    e.acknowledge("other", &r, u64::MAX);
    e.detach("other", &r);
    assert!(e.request_active("window", &r));
    assert_eq!(
        e.state.lock().unwrap().subscribers[&feed.id]
            .in_flight
            .len(),
        1
    );
}

#[tokio::test]
async fn failed_resolution_returns_one_error_without_a_lease_or_subscriber() {
    let e = engine(2);
    let r = request(&e, 1);
    let result = runtime::prepare_feed(
        &e,
        crate::chat::ProviderId::TWITCH,
        "window",
        &r,
        "unknown".into(),
        async { Err("channel not found".into()) },
    )
    .await;
    assert!(matches!(result, Err(error) if error == "channel not found"));
    let mut state = e.state.lock().unwrap();
    assert!(state.leases.is_empty());
    assert!(state.subscribers.is_empty());
    assert!(state
        .rooms_for_mut(crate::chat::ProviderId::TWITCH)
        .membership
        .foreground
        .is_empty());
    assert!(state
        .rooms_for_mut(crate::chat::ProviderId::TWITCH)
        .membership
        .lingering
        .is_empty());
    assert!(!state.owners["window"].pending);
}

#[tokio::test]
async fn cancellation_while_resolution_is_pending_cannot_create_a_feed() {
    let e = engine(2);
    let r = request(&e, 1);
    let resolve = async {
        e.detach("window", &r);
        Ok(ChatRoomInfo::default())
    };
    let result = runtime::prepare_feed(
        &e,
        crate::chat::ProviderId::TWITCH,
        "window",
        &r,
        "a".into(),
        resolve,
    )
    .await;
    assert!(matches!(result, Err(error) if error == "subscription canceled"));
    let state = e.state.lock().unwrap();
    assert!(state.leases.is_empty());
    assert!(state.subscribers.is_empty());
}

#[test]
fn closed_unfollowed_rooms_keep_retry_intent_and_back_off_without_reserving_capacity() {
    let e = ChatEngine::new(ChatSettings {
        background_collection: vec![crate::types::BackgroundChatCollection::Recent],
        ..Default::default()
    });
    let now = Instant::now();
    {
        let mut state = e.state.lock().unwrap();
        state
            .rooms_for_mut(crate::chat::ProviderId::TWITCH)
            .membership
            .lingering
            .insert("visitor".into());
        state.fail_room_for(
            crate::chat::ProviderId::TWITCH,
            "visitor",
            "403 Forbidden".into(),
            now,
        );
    }
    let manager = crate::eventsub::EventSubManager::new();
    let mut coordinator = admission::AdmissionCoordinator::default();
    assert_eq!(
        provider::twitch::admission::admission_action(&e, &manager, &mut coordinator, now),
        (None, 0, 0)
    );
    let retry = now + std::time::Duration::from_secs(5);
    assert_eq!(
        provider::twitch::admission::admission_action(&e, &manager, &mut coordinator, retry).0,
        Some(admission::AdmissionAction::Join("visitor".into()))
    );
    e.state.lock().unwrap().fail_room_for(
        crate::chat::ProviderId::TWITCH,
        "visitor",
        "403 Forbidden".into(),
        retry,
    );
    assert_eq!(
        provider::twitch::admission::admission_action(
            &e,
            &manager,
            &mut coordinator,
            retry + std::time::Duration::from_secs(9)
        )
        .0,
        None
    );
    assert!(e
        .state
        .lock()
        .unwrap()
        .rooms_for_mut(crate::chat::ProviderId::TWITCH)
        .membership
        .lingering
        .contains("visitor"));
    assert_eq!(
        provider::twitch::admission::admission_action(
            &e,
            &manager,
            &mut coordinator,
            retry + std::time::Duration::from_secs(10)
        )
        .0,
        Some(admission::AdmissionAction::Join("visitor".into()))
    );
}

#[tokio::test]
async fn late_metadata_cannot_replace_a_newer_room_feed() {
    let e = engine(2);
    let old = request(&e, 1);
    let newer = request(&e, 2);
    let (complete, resolution) = tokio::sync::oneshot::channel();
    let mut opening = Box::pin(runtime::prepare_feed(
        &e,
        crate::chat::ProviderId::TWITCH,
        "window",
        &old,
        "a".into(),
        async { resolution.await.unwrap() },
    ));
    assert!(futures::poll!(opening.as_mut()).is_pending());
    let info = ChatRoomInfo {
        broadcaster_id: "b-id".into(),
        broadcaster_login: "b".into(),
        broadcaster_name: "B".into(),
    };
    let (identity, _feed) = runtime::prepare_feed(
        &e,
        crate::chat::ProviderId::TWITCH,
        "window",
        &newer,
        "b".into(),
        async { Ok(info) },
    )
    .await
    .unwrap();
    complete.send(Ok(ChatRoomInfo::default())).unwrap();
    assert!(matches!(opening.await, Err(error) if error == "subscription canceled"));
    assert!(e.request_active("window", &newer));
    assert_eq!(e.state.lock().unwrap().subscribers.len(), 1);
    assert_eq!(
        serde_json::to_value(identity).unwrap(),
        json!({"broadcaster_id":"b-id", "broadcaster_login":"b", "broadcaster_name":"B"})
    );
}

#[test]
fn retention_is_per_room_and_survives_ui_detach() {
    let e = engine(2);
    for id in 0..4 {
        e.insert(message("a", id));
        e.insert(message("b", id));
    }
    assert_eq!(e.history_for(crate::chat::ProviderId::TWITCH, "a").len(), 2);
    assert_eq!(e.history_for(crate::chat::ProviderId::TWITCH, "b").len(), 2);
    let feed = e.subscribe(FeedScope::Channel("a".into()));
    let r = request(&e, 1);
    assert!(attach(&e, &r, "a", feed.id));
    e.detach("window", &r);
    assert_eq!(
        e.history_for(crate::chat::ProviderId::TWITCH, "a")[0].message_id(),
        "a-2"
    );
    assert!(e
        .state
        .lock()
        .unwrap()
        .rooms_for_mut(crate::chat::ProviderId::TWITCH)
        .membership
        .lingering
        .contains("a"));
}
#[test]
fn duplicate_messages_do_not_publish_twice() {
    let e = engine(500);
    let feed = e.subscribe(FeedScope::All);
    assert!(e.insert(message("a", 1)));
    assert!(!e.insert(message("a", 1)));
    assert_eq!(feed.poll().len(), 1);
}
#[test]
fn channel_feed_filters_and_starts_with_snapshot() {
    let e = engine(500);
    e.insert(message("a", 1));
    e.insert(message("b", 1));
    let feed = e.subscribe(FeedScope::Channel("a".into()));
    e.insert(message("b", 2));
    e.insert(message("a", 2));
    let frames = feed.poll();
    assert_eq!(frames.len(), 2);
    assert!(
        matches!(&frames[0].event, FeedEvent::Snapshot { messages, .. } if messages.len() == 1 && messages[0].as_chat().unwrap().channel_sequence == 0)
    );
    let FeedEvent::Message { message } = &frames[1].event else {
        panic!("expected live message");
    };
    assert_eq!(message.message_id(), "a-2");
    assert_eq!(message.as_chat().unwrap().channel_sequence, 1);
    assert_eq!(
        serde_json::to_value(message).unwrap(),
        serde_json::to_value(&e.history_for(crate::chat::ProviderId::TWITCH, "a")[1]).unwrap()
    );
}
#[test]
fn global_feed_is_live_only() {
    let e = engine(500);
    e.insert(message("a", 1));
    let feed = e.subscribe(FeedScope::All);
    assert!(feed.poll().is_empty());
    e.insert(message("b", 2));
    assert_eq!(feed.poll().len(), 1);
}
#[test]
fn concurrent_snapshot_and_arrivals_are_delivered_exactly_once() {
    let e = engine(2000);
    let writer = e.clone();
    let task = thread::spawn(move || {
        for id in 0..1000 {
            writer.insert(message("a", id));
        }
    });
    let feed = e.subscribe(FeedScope::Channel("a".into()));
    task.join().unwrap();
    let mut ids = HashSet::new();
    loop {
        let frames = feed.poll();
        if frames.is_empty() {
            break;
        }
        for frame in frames {
            match &frame.event {
                FeedEvent::Snapshot { messages, .. } => {
                    for m in messages {
                        assert!(ids.insert(m.message_id().to_owned()));
                    }
                }
                FeedEvent::Message { message } => {
                    assert!(ids.insert(message.message_id().to_owned()))
                }
                _ => panic!("unexpected recovery"),
            }
            feed.acknowledge(frame.cursor);
        }
    }
    assert_eq!(ids.len(), 1000);
}
#[test]
fn ipc_window_stops_delivery_until_acknowledged() {
    let e = engine(500);
    let feed = e.subscribe(FeedScope::All);
    for id in 0..300 {
        e.insert(message("a", id));
    }
    let frames = feed.poll();
    assert_eq!(frames.len(), DELIVERY_WINDOW);
    assert!(feed.poll().is_empty());
    feed.acknowledge(frames[63].cursor);
    assert_eq!(feed.poll().len(), 64);
}
#[test]
fn lag_resets_room_to_retained_history() {
    let e = engine(20);
    let feed = e.subscribe(FeedScope::Channel("a".into()));
    for id in 0..2000 {
        e.insert(message("a", id));
    }
    let frames = feed.poll();
    assert_eq!(frames.len(), 1);
    let FeedEvent::Reset { messages, .. } = &frames[0].event else {
        panic!("expected recovery snapshot");
    };
    assert_eq!(messages.len(), 20);
    assert_eq!(messages[0].message_id(), "a-1980");
    assert_eq!(
        messages
            .iter()
            .map(|m| m.as_chat().unwrap().channel_sequence)
            .collect::<Vec<_>>(),
        (1980..2000).collect::<Vec<_>>()
    );
    assert_eq!(
        serde_json::to_value(messages).unwrap(),
        serde_json::to_value(e.history_for(crate::chat::ProviderId::TWITCH, "a")).unwrap()
    );
}
#[test]
fn global_lag_is_explicit_and_does_not_block_other_subscribers() {
    let e = engine(20);
    let slow = e.subscribe(FeedScope::All);
    let fast = e.subscribe(FeedScope::Channel("a".into()));
    for id in 0..2000 {
        e.insert(message("a", id));
        for frame in fast.poll() {
            fast.acknowledge(frame.cursor);
        }
    }
    assert!(matches!(
        &slow.poll()[0].event,
        FeedEvent::Gap {
            after: 0,
            through: 2000
        }
    ));
    assert_eq!(e.metrics().retained_messages, 20);
}
#[test]
fn immediate_limit_changes_preserve_other_settings() {
    let e = engine(5);
    for id in 0..10 {
        e.insert(message("a", id));
    }
    let mut settings = ChatSettings {
        message_limit: 2,
        ..Default::default()
    };
    e.configure(settings.clone());
    assert_eq!(e.history_for(crate::chat::ProviderId::TWITCH, "a").len(), 2);
    settings.message_limit = 10;
    e.configure(settings);
    assert_eq!(e.history_for(crate::chat::ProviderId::TWITCH, "a").len(), 2);
    e.insert(message("a", 11));
    assert_eq!(e.history_for(crate::chat::ProviderId::TWITCH, "a").len(), 3);
}
#[test]
fn translations_update_history_and_memory_metrics() {
    let e = engine(2);
    e.insert(message("a", 1));
    let before = e.metrics().estimated_history_bytes;
    let update = ChannelMessageTranslationUpdate {
        message_id: "a-1".into(),
        translation: crate::types::ChannelMessageTranslation {
            source_language: "ru".into(),
            target_language: "en".into(),
            translated_text: "translated text".into(),
        },
    };
    e.translate_for(crate::chat::ProviderId::TWITCH, "a", update);
    assert!(e.history_for(crate::chat::ProviderId::TWITCH, "a")[0]
        .as_chat()
        .unwrap()
        .translation
        .is_some());
    assert!(e.metrics().estimated_history_bytes > before);
    assert_eq!(e.metrics().retained_messages, 1);
    e.shutdown();
    assert_eq!(e.metrics().retained_messages, 0);
    assert_eq!(e.metrics().estimated_history_bytes, 0);
}
#[test]
fn canceled_pending_subscription_cannot_reactivate() {
    let e = engine(2);
    let r = request(&e, 1);
    e.detach("window", &r);
    let feed = e.subscribe(FeedScope::Channel("a".into()));
    assert!(!attach(&e, &r, "a", feed.id));
}
#[test]
fn newer_room_replaces_foreground_without_stale_cleanup_removing_it() {
    let e = engine(2);
    let a = e.subscribe(FeedScope::Channel("a".into()));
    let first = request(&e, 1);
    attach(&e, &first, "a", a.id);
    let b = e.subscribe(FeedScope::Channel("b".into()));
    let second = request(&e, 2);
    attach(&e, &second, "b", b.id);
    e.detach("window", &first);
    assert_eq!(
        e.state
            .lock()
            .unwrap()
            .rooms_for_mut(crate::chat::ProviderId::TWITCH)
            .membership
            .foreground,
        HashSet::from(["b".into()])
    );
    e.close_owner("window");
    assert!(e
        .state
        .lock()
        .unwrap()
        .rooms_for_mut(crate::chat::ProviderId::TWITCH)
        .membership
        .foreground
        .is_empty());
}
#[test]
fn shutdown_rejects_late_ingestion_and_clears_subscriptions() {
    let e = engine(2);
    let feed = e.subscribe(FeedScope::All);
    e.shutdown();
    assert!(!e.insert(message("a", 1)));
    assert!(feed.poll().is_empty());
}
#[test]
fn hundred_room_load_remains_bounded_with_stalled_consumer() {
    let e = engine(50);
    let stalled = e.subscribe(FeedScope::All);
    for id in 0..200 {
        for room in 0..100 {
            e.insert(message(&format!("room{room}"), id));
        }
    }
    let metrics = e.metrics();
    assert_eq!(metrics.channels_with_history, 100);
    assert_eq!(metrics.retained_messages, 5000);
    assert!(e
        .state
        .lock()
        .unwrap()
        .subscribers
        .values()
        .all(|s| s.queue.len() <= FEED_CAPACITY));
    assert!(matches!(&stalled.poll()[0].event, FeedEvent::Gap { .. }));
}

#[derive(Clone)]
struct LogWriter(Arc<Mutex<Vec<u8>>>);
impl std::io::Write for LogWriter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test(start_paused = true)]
async fn diagnostics_logs_every_minute_and_stops_on_logout() {
    use tracing::instrument::WithSubscriber;
    let e = engine(2);
    e.insert(message("a", 1));
    let bytes = e.metrics().estimated_history_bytes;
    let logs = Arc::new(Mutex::new(Vec::new()));
    let writer = LogWriter(logs.clone());
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::INFO)
        .with_ansi(false)
        .without_time()
        .with_writer(move || writer.clone())
        .finish();
    let task = tokio::spawn(runtime::run_diagnostics(e.clone()).with_subscriber(subscriber));
    tokio::task::yield_now().await;
    tokio::time::advance(std::time::Duration::from_secs(59)).await;
    tokio::task::yield_now().await;
    assert!(logs.lock().unwrap().is_empty());
    tokio::time::advance(std::time::Duration::from_secs(1)).await;
    tokio::task::yield_now().await;
    let text = String::from_utf8(logs.lock().unwrap().clone()).unwrap();
    assert_eq!(text.matches("chat store summary").count(), 1);
    assert!(text.trim_start().starts_with("INFO "));
    assert!(text.contains("retained_messages=1"));
    assert!(text.contains("channels_with_history=1"));
    assert!(text.contains(&format!("estimated_history_bytes={bytes}")));
    assert!(text.contains(&format!("estimated_history_gb=0.{bytes:09}")));
    tokio::time::advance(std::time::Duration::from_secs(60)).await;
    tokio::task::yield_now().await;
    assert_eq!(
        String::from_utf8(logs.lock().unwrap().clone())
            .unwrap()
            .matches("chat store summary")
            .count(),
        2
    );
    e.shutdown();
    task.await.unwrap();
    tokio::time::advance(std::time::Duration::from_secs(600)).await;
    assert_eq!(
        String::from_utf8(logs.lock().unwrap().clone())
            .unwrap()
            .matches("chat store summary")
            .count(),
        2
    );
}

#[tokio::test(start_paused = true)]
async fn diagnostics_logs_zero_gb_for_empty_history() {
    use tracing::instrument::WithSubscriber;
    let e = engine(2);
    let logs = Arc::new(Mutex::new(Vec::new()));
    let writer = LogWriter(logs.clone());
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::INFO)
        .with_ansi(false)
        .without_time()
        .with_writer(move || writer.clone())
        .finish();
    let task = tokio::spawn(runtime::run_diagnostics(e.clone()).with_subscriber(subscriber));
    tokio::task::yield_now().await;
    tokio::time::advance(std::time::Duration::from_secs(60)).await;
    tokio::task::yield_now().await;
    e.shutdown();
    task.await.unwrap();
    let text = String::from_utf8(logs.lock().unwrap().clone()).unwrap();
    assert!(text.contains("estimated_history_bytes=0"));
    assert!(text.contains("estimated_history_gb=0.000000000"));
}

#[tokio::test]
async fn subscriptions_to_an_ended_session_are_immediately_closed() {
    let e = engine(2);
    e.shutdown();
    let mut feed = e.subscribe(FeedScope::Channel("a".into()));
    assert!(feed.poll().is_empty());
    assert!(!feed.changed().await);
}

#[test]
fn channel_sequences_ignore_other_rooms_translations_errors_and_duplicates() {
    let e = engine(10);
    let feed = e.subscribe(FeedScope::All);
    assert!(e.insert(message("a", 0)));
    assert!(e.insert(message("b", 0)));
    assert!(!e.insert(message("a", 0)));
    e.translate_for(
        crate::chat::ProviderId::TWITCH,
        "a",
        ChannelMessageTranslationUpdate {
            message_id: "a-0".into(),
            translation: crate::types::ChannelMessageTranslation {
                source_language: "ru".into(),
                target_language: "en".into(),
                translated_text: "translated".into(),
            },
        },
    );
    e.state.lock().unwrap().unavailable_for(
        crate::chat::ProviderId::TWITCH,
        "b",
        "room unavailable".into(),
    );
    assert!(e.insert(message("a", 1)));
    assert!(e.insert(message("b", 1)));
    assert!(e.insert(message("a", 2)));
    assert_eq!(
        e.history_for(crate::chat::ProviderId::TWITCH, "a")
            .iter()
            .map(|m| m.as_chat().unwrap().channel_sequence)
            .collect::<Vec<_>>(),
        vec![0, 1, 2]
    );
    assert_eq!(
        e.history_for(crate::chat::ProviderId::TWITCH, "b")
            .iter()
            .map(|m| m.as_chat().unwrap().channel_sequence)
            .collect::<Vec<_>>(),
        vec![0, 1]
    );
    let a = e.history_for(crate::chat::ProviderId::TWITCH, "a");
    assert_eq!(a[0].index(), 1);
    assert!(a[1].index() > a[0].index() + 1);
    for frame in feed.poll() {
        if let FeedEvent::Message { message } = &frame.event {
            let stored = e
                .history_for(crate::chat::ProviderId::TWITCH, message.login())
                .into_iter()
                .find(|m| m.message_id() == message.message_id())
                .unwrap();
            assert_eq!(
                message.as_chat().unwrap().channel_sequence,
                stored.as_chat().unwrap().channel_sequence
            );
            assert_eq!(message.index(), frame.cursor);
        }
    }
}

#[test]
fn repository_returns_canonical_sequence_keyed_by_broadcaster_and_resets_on_clear() {
    let mut repository = MemoryRepository::new(1);
    let mut original = message("a", 0);
    original.channel_sequence = 999;
    let accepted = repository
        .insert(
            ProviderId::TWITCH,
            ChatTimelineEntry::Chat(original.clone()),
        )
        .unwrap();
    assert_eq!(accepted.as_chat().unwrap().channel_sequence, 0);
    assert_eq!(
        repository.history(ProviderId::TWITCH, "a")[0]
            .as_chat()
            .unwrap()
            .channel_sequence,
        accepted.as_chat().unwrap().channel_sequence
    );
    assert!(repository
        .insert(ProviderId::TWITCH, ChatTimelineEntry::Chat(original))
        .is_none());
    let mut renamed = message("a", 1);
    renamed.broadcaster_user_login = "renamed".into();
    let accepted = repository
        .insert(ProviderId::TWITCH, ChatTimelineEntry::Chat(renamed))
        .unwrap();
    assert_eq!(accepted.as_chat().unwrap().channel_sequence, 1);
    assert_eq!(
        repository.history(ProviderId::TWITCH, "renamed")[0]
            .as_chat()
            .unwrap()
            .channel_sequence,
        1
    );
    assert_eq!(
        repository.history(ProviderId::TWITCH, "a")[0]
            .as_chat()
            .unwrap()
            .channel_sequence,
        1
    );
    repository.clear();
    assert_eq!(
        repository
            .insert(ProviderId::TWITCH, ChatTimelineEntry::Chat(message("a", 2)))
            .unwrap()
            .as_chat()
            .unwrap()
            .channel_sequence,
        0
    );
}

#[test]
fn channel_sequences_survive_odd_even_trims_limit_changes_and_room_reopening() {
    for limit in [1, 2, 3] {
        let e = engine(limit);
        for id in 0..7 {
            e.insert(message("a", id));
            e.insert(message("b", id));
        }
        let expected: Vec<_> = ((7 - limit) as u64..7).collect();
        assert_eq!(
            e.history_for(crate::chat::ProviderId::TWITCH, "a")
                .iter()
                .map(|m| m.as_chat().unwrap().channel_sequence)
                .collect::<Vec<_>>(),
            expected
        );
        let first = e.subscribe(FeedScope::Channel("a".into()));
        let r = request(&e, 1);
        assert!(attach(&e, &r, "a", first.id));
        e.detach("window", &r);
        let reopened = e.subscribe(FeedScope::Channel("a".into()));
        let frames = reopened.poll();
        let FeedEvent::Snapshot { messages, .. } = &frames[0].event else {
            panic!("expected opening history");
        };
        assert_eq!(
            messages
                .iter()
                .map(|m| m.as_chat().unwrap().channel_sequence)
                .collect::<Vec<_>>(),
            expected
        );
        e.configure(ChatSettings {
            message_limit: 1,
            ..Default::default()
        });
        assert_eq!(
            e.history_for(crate::chat::ProviderId::TWITCH, "a")[0]
                .as_chat()
                .unwrap()
                .channel_sequence,
            6
        );
        e.configure(ChatSettings {
            message_limit: 4,
            ..Default::default()
        });
        e.insert(message("a", 7));
        assert_eq!(
            e.history_for(crate::chat::ProviderId::TWITCH, "a")
                .iter()
                .map(|m| m.as_chat().unwrap().channel_sequence)
                .collect::<Vec<_>>(),
            vec![6, 7]
        );
    }
}

#[test]
fn subscription_eviction_preserves_channel_sequence_on_rejoin() {
    let e = engine(2);
    e.insert(message("visitor", 0));
    e.insert(message("visitor", 1));
    let feed = e.subscribe(FeedScope::Channel("visitor".into()));
    let first = request(&e, 1);
    attach(&e, &first, "visitor", feed.id);
    e.detach("window", &first);
    {
        let mut state = e.state.lock().unwrap();
        for i in 0..membership::MAX_ROOMS {
            state
                .rooms_for_mut(crate::chat::ProviderId::TWITCH)
                .membership
                .followed
                .insert(format!("live{i}"), true);
        }
        let selected: Vec<_> = state
            .rooms_for_mut(crate::chat::ProviderId::TWITCH)
            .membership
            .ranked(crate::types::ChatCollectionPolicy::ALL)
            .into_iter()
            .take(membership::STEADY_ROOMS)
            .collect();
        assert!(selected.contains(&"visitor".to_owned()));
        state
            .rooms_for_mut(crate::chat::ProviderId::TWITCH)
            .membership
            .displaced("visitor");
        assert!(state
            .rooms_for_mut(crate::chat::ProviderId::TWITCH)
            .membership
            .lingering
            .contains("visitor"));
    }
    let feed = e.subscribe(FeedScope::Channel("visitor".into()));
    let rejoined = request(&e, 2);
    assert!(attach(&e, &rejoined, "visitor", feed.id));
    let frames = feed.poll();
    let FeedEvent::Snapshot { messages, .. } = &frames[0].event else {
        panic!("expected retained history");
    };
    assert_eq!(
        messages
            .iter()
            .map(|m| m.as_chat().unwrap().channel_sequence)
            .collect::<Vec<_>>(),
        vec![0, 1]
    );
    e.insert(message("visitor", 2));
    assert_eq!(
        e.history_for(crate::chat::ProviderId::TWITCH, "visitor")
            .iter()
            .map(|m| m.as_chat().unwrap().channel_sequence)
            .collect::<Vec<_>>(),
        vec![1, 2]
    );
}

fn chat_from(
    channel_id: &str,
    channel_login: &str,
    user_id: &str,
    user_login: &str,
    id: &str,
    text: &str,
) -> ChannelMessage {
    serde_json::from_value(json!({
        "ts": "2026-11-25T12:00:00Z",
        "broadcaster_user_id": channel_id,
        "broadcaster_user_name": channel_login,
        "broadcaster_user_login": channel_login,
        "chatter_user_id": user_id,
        "chatter_user_login": user_login,
        "chatter_user_name": user_login,
        "message_id": id,
        "text": text,
        "fragments": [{"Text": {"index": 0, "text": text}}],
        "message_type": "text",
        "badges": [],
        "color": "#9146ff",
        "translation": null,
        "index": 0,
        "channel_sequence": 0
    }))
    .unwrap()
}

fn room_info(id: &str, login: &str) -> ChatRoomInfo {
    ChatRoomInfo {
        broadcaster_id: id.into(),
        broadcaster_login: login.into(),
        broadcaster_name: login.into(),
    }
}

#[test]
fn user_history_filters_channel_and_all_scopes_including_referencing_system_notices() {
    use super::timeline::{SystemMessageIcon, SystemMessageInput, SystemMessageSegment};
    use crate::chat::store::{UserHistoryScope, UserHistoryTarget};

    let e = engine(20);
    assert!(e.insert(chat_from("c1", "room1", "u1", "maya", "m1", "hi room1")));
    assert!(e.insert(chat_from("c1", "room1", "u2", "bob", "m2", "hi bob")));
    assert!(e
        .insert_system_for(
            crate::chat::ProviderId::TWITCH,
            room_info("c1", "room1"),
            SystemMessageInput {
                message_id: "sys-timeout-maya".into(),
                ts: "2026-11-25T12:00:05Z".into(),
                segments: vec![
                    SystemMessageSegment::User {
                        user_id: "u1".into(),
                        login: "maya".into(),
                        display_name: "Maya".into(),
                    },
                    SystemMessageSegment::Text {
                        text: " was timed out for 10m.".into(),
                    },
                ],
                icon: Some(SystemMessageIcon::Clock),
            },
        )
        .unwrap());
    assert!(e
        .insert_system_for(
            crate::chat::ProviderId::TWITCH,
            room_info("c1", "room1"),
            SystemMessageInput {
                message_id: "sys-clear".into(),
                ts: "2026-11-25T12:00:06Z".into(),
                segments: vec![SystemMessageSegment::Text {
                    text: "Chat was cleared.".into(),
                }],
                icon: Some(SystemMessageIcon::Shield),
            },
        )
        .unwrap());
    assert!(e
        .insert_system_for(
            crate::chat::ProviderId::TWITCH,
            room_info("c1", "room1"),
            SystemMessageInput {
                message_id: "sys-ban-bob".into(),
                ts: "2026-11-25T12:00:07Z".into(),
                segments: vec![
                    SystemMessageSegment::User {
                        user_id: "u2".into(),
                        login: "bob".into(),
                        display_name: "Bob".into(),
                    },
                    SystemMessageSegment::Text {
                        text: " was banned.".into(),
                    },
                ],
                icon: Some(SystemMessageIcon::Shield),
            },
        )
        .unwrap());
    assert!(e.insert(chat_from("c2", "room2", "u1", "maya", "m3", "hi room2")));
    assert!(e.insert(chat_from(
        "c1",
        "room1",
        "u1",
        "maya",
        "m4",
        "back in room1"
    )));

    let room1_scope = UserHistoryScope::Channel {
        channel_id: "c1".into(),
        channel_login: "room1".into(),
    };
    let maya_by_id = UserHistoryTarget {
        user_id: Some("u1".into()),
        login: "maya".into(),
    };
    let room1_ids: Vec<_> = e
        .user_history_for(crate::chat::ProviderId::TWITCH, &room1_scope, &maya_by_id)
        .into_iter()
        .map(|entry| entry.message_id().to_owned())
        .collect();
    assert_eq!(room1_ids, vec!["m1", "sys-timeout-maya", "m4"]);

    let maya_by_login = UserHistoryTarget {
        user_id: None,
        login: "MAYA".into(),
    };
    let login_ids: Vec<_> = e
        .user_history_for(
            crate::chat::ProviderId::TWITCH,
            &room1_scope,
            &maya_by_login,
        )
        .into_iter()
        .map(|entry| entry.message_id().to_owned())
        .collect();
    assert_eq!(login_ids, vec!["m1", "sys-timeout-maya", "m4"]);

    let all_ids: Vec<_> = e
        .user_history_for(
            crate::chat::ProviderId::TWITCH,
            &UserHistoryScope::All,
            &maya_by_id,
        )
        .into_iter()
        .map(|entry| entry.message_id().to_owned())
        .collect();
    assert_eq!(all_ids, vec!["m1", "sys-timeout-maya", "m3", "m4"]);
}

#[test]
fn user_feed_streams_matching_messages_translations_lag_resets_and_is_passive() {
    use crate::chat::store::{UserHistoryScope, UserHistoryTarget};
    use crate::types::{ChannelMessageTranslation, ChannelMessageTranslationUpdate};

    let e = engine(50);
    assert!(e.insert(chat_from("c1", "room1", "u1", "maya", "m1", "first")));
    let scope = UserHistoryScope::Channel {
        channel_id: "c1".into(),
        channel_login: "room1".into(),
    };
    let target = UserHistoryTarget {
        user_id: Some("u1".into()),
        login: "maya".into(),
    };
    let feed = e.subscribe(FeedScope::User {
        scope: scope.clone(),
        target: target.clone(),
    });
    let card_req = ChatFeedRequest {
        epoch: e.feed_context("user-card-1").epoch,
        revision: 1,
    };
    assert!(e.begin_request("user-card-1", &card_req));
    assert!(e.attach_user_feed_for(
        crate::chat::ProviderId::TWITCH,
        "user-card-1",
        &card_req,
        feed.id
    ));
    assert!(
        e.state
            .lock()
            .unwrap()
            .rooms_for_mut(crate::chat::ProviderId::TWITCH)
            .membership
            .foreground
            .is_empty(),
        "user history feeds must not mark a room foreground"
    );

    let initial = feed.poll();
    assert_eq!(initial.len(), 1);
    let FeedEvent::Snapshot { messages, .. } = &initial[0].event else {
        panic!("expected snapshot");
    };
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].message_id(), "m1");
    feed.acknowledge(initial[0].cursor);

    // Other user's message does not emit frames on this user's history feed.
    assert!(e.insert(chat_from("c1", "room1", "u2", "bob", "m-bob", "hello")));
    assert!(feed.poll().is_empty());

    // Non-matching user's translation is filtered out.
    e.translate_for(
        crate::chat::ProviderId::TWITCH,
        "room1",
        ChannelMessageTranslationUpdate {
            message_id: "m-bob".into(),
            translation: ChannelMessageTranslation {
                source_language: "en".into(),
                target_language: "es".into(),
                translated_text: "hola".into(),
            },
        },
    );
    assert!(feed.poll().is_empty());

    // Matching user's translation is delivered.
    e.translate_for(
        crate::chat::ProviderId::TWITCH,
        "room1",
        ChannelMessageTranslationUpdate {
            message_id: "m1".into(),
            translation: ChannelMessageTranslation {
                source_language: "en".into(),
                target_language: "es".into(),
                translated_text: "primero".into(),
            },
        },
    );
    let frames = feed.poll();
    assert_eq!(frames.len(), 1);
    assert!(matches!(
        &frames[0].event,
        FeedEvent::Translation { update } if update.message_id == "m1"
    ));
    feed.acknowledge(frames[0].cursor);

    // Matching live message in room1 is delivered; room2 message is not.
    assert!(e.insert(chat_from(
        "c2",
        "room2",
        "u1",
        "maya",
        "m-other",
        "elsewhere"
    )));
    assert!(e.insert(chat_from("c1", "room1", "u1", "maya", "m2", "second")));
    let frames = feed.poll();
    let delivered_ids: Vec<_> = frames
        .iter()
        .filter_map(|frame| match &frame.event {
            FeedEvent::Message { message } => Some(message.message_id().to_owned()),
            _ => None,
        })
        .collect();
    assert_eq!(delivered_ids, vec!["m2"]);
    feed.acknowledge(frames.last().unwrap().cursor);

    // Overflowing the queue with matching messages recovers with a filtered Reset frame.
    for i in 0..=FEED_CAPACITY {
        e.insert(chat_from(
            "c1",
            "room1",
            "u1",
            "maya",
            &format!("maya-burst-{i}"),
            "burst",
        ));
    }
    assert!(e.insert(chat_from("c1", "room1", "u2", "bob", "noise-1", "noise")));
    assert!(e.insert(chat_from("c1", "room1", "u1", "maya", "m3", "after lag")));
    let recovery = feed.poll();
    assert_eq!(recovery.len(), 1);
    let FeedEvent::Reset { messages, .. } = &recovery[0].event else {
        panic!("expected reset after lag");
    };
    assert!(messages.iter().all(|entry| entry
        .as_chat()
        .is_some_and(|chat| chat.chatter_user_id == "u1")));
    assert_eq!(messages.last().unwrap().message_id(), "m3");

    e.close_owner("user-card-1");
    assert!(e.state.lock().unwrap().leases.is_empty());
    assert!(e.state.lock().unwrap().subscribers.is_empty());
}

#[test]
fn duplicate_retry_after_uses_recent_sends_then_eventsub_history_and_clears_on_shutdown() {
    use std::time::{Duration, Instant};

    let e = engine(50);
    let provider = crate::chat::ProviderId::TWITCH;
    let t0 = Instant::now();
    let wall: jiff::Timestamp = "2026-12-12T12:00:30Z".parse().unwrap();

    // Primary source: monotonic recent-send tracker with whitespace trimming and room/user scoping.
    e.record_sent_message_at(provider, "c1", "u1", "  hello world  ", t0);
    assert_eq!(
        e.duplicate_retry_after_ms_at(
            provider,
            "c1",
            "u1",
            "hello world",
            t0 + Duration::from_millis(12_400),
            wall
        ),
        Some(17_600)
    );
    assert_eq!(
        e.duplicate_retry_after_ms_at(
            provider,
            "c2",
            "u1",
            "hello world",
            t0 + Duration::from_secs(5),
            wall
        ),
        None
    );
    assert_eq!(
        e.duplicate_retry_after_ms_at(
            provider,
            "c1",
            "u2",
            "hello world",
            t0 + Duration::from_secs(5),
            wall
        ),
        None
    );
    // Past 30s window expires cleanly.
    assert_eq!(
        e.duplicate_retry_after_ms_at(
            provider,
            "c1",
            "u1",
            "hello world",
            t0 + Duration::from_secs(30),
            wall
        ),
        None
    );

    // Fallback source: EventSub room history (e.g., message sent from another Twitch client).
    let mut from_other_client = chat_from("c1", "room1", "u1", "maya", "m-ext", "sent elsewhere");
    from_other_client.ts = "2026-12-12T12:00:18Z".into();
    assert!(e.insert(from_other_client));
    assert_eq!(
        e.duplicate_retry_after_ms_at(
            provider,
            "c1",
            "u1",
            "sent elsewhere",
            t0 + Duration::from_secs(40),
            wall
        ),
        Some(18_000)
    );

    // Minor negative clock skew (<=2s) clamps to full 30s window; larger skew falls back to None.
    let mut slight_skew = chat_from("c1", "room1", "u1", "maya", "m-skew-ok", "tiny skew");
    slight_skew.ts = "2026-12-12T12:00:31Z".into();
    assert!(e.insert(slight_skew));
    assert_eq!(
        e.duplicate_retry_after_ms_at(provider, "c1", "u1", "tiny skew", t0, wall),
        Some(30_000)
    );

    let mut bad_skew = chat_from("c1", "room1", "u1", "maya", "m-skew-bad", "bad skew");
    bad_skew.ts = "2026-12-12T12:00:35Z".into();
    assert!(e.insert(bad_skew));
    assert_eq!(
        e.duplicate_retry_after_ms_at(provider, "c1", "u1", "bad skew", t0, wall),
        None
    );

    // Shutdown clears recent sends and repository history.
    e.shutdown();
    assert_eq!(
        e.duplicate_retry_after_ms_at(provider, "c1", "u1", "hello world", t0, wall),
        None
    );
    assert_eq!(
        e.duplicate_retry_after_ms_at(provider, "c1", "u1", "sent elsewhere", t0, wall),
        None
    );
}

#[test]
fn offline_to_live_switch_retains_followed_and_unfollowed_rooms_for_mentions() {
    for (room, followed) in [("offline_followed", true), ("offline_unfollowed", false)] {
        let e = ChatEngine::new(ChatSettings::default());
        e.configure_notifications(crate::types::NotificationSettings {
            desktop_enabled: true,
            mentions_enabled: true,
            mention_alert_mode: crate::types::MentionAlertMode::EveryJoinedChat,
            ..Default::default()
        });
        {
            let mut state = e.state.lock().unwrap();
            let rooms = state.rooms_for_mut(ProviderId::TWITCH);
            rooms.membership.followed.insert("live_room".into(), true);
            if followed {
                rooms.membership.followed.insert(room.into(), false);
            }
        }

        // Open the offline room, then switch to the live channel.
        let offline_feed = e.subscribe(FeedScope::Channel(room.into()));
        let first = request(&e, 1);
        assert!(attach(&e, &first, room, offline_feed.id));
        e.detach("window", &first);

        let live_feed = e.subscribe(FeedScope::Channel("live_room".into()));
        let second = request(&e, 2);
        assert!(attach(&e, &second, "live_room", live_feed.id));

        // The offline room remains eligible via Recent, so admission does not leave it.
        let manager = crate::eventsub::EventSubManager::new();
        let mut coordinator = admission::AdmissionCoordinator::default();
        let now = Instant::now();
        {
            let state = e.state.lock().unwrap();
            let policy = state.settings.collection_policy();
            let membership = &state.providers[&ProviderId::TWITCH].membership;
            assert!(membership.lingering.contains(room));
            assert!(membership.would_admit(room, policy, membership::STEADY_ROOMS));
            assert_eq!(
                coordinator.next_action(
                    membership,
                    policy,
                    &[room.to_owned(), "live_room".to_owned()],
                    &HashSet::from([room.to_owned(), "live_room".to_owned()]),
                    &HashSet::from([room.to_owned(), "live_room".to_owned()]),
                    now,
                ),
                None
            );
        }
        let (action, eligible, pending) =
            provider::twitch::admission::admission_action(&e, &manager, &mut coordinator, now);
        assert_eq!(eligible, 2);
        assert_eq!(pending, 2);
        assert_eq!(
            action,
            Some(admission::AdmissionAction::Join("live_room".into()))
        );

        // A mention arriving in the background offline room is ingested, recorded once, and eligible for desktop alert.
        let mut msg = chat_from(
            room,
            room,
            "chatter-1",
            "alice",
            &format!("msg-{room}"),
            "hey @viewer check this",
        );
        msg.mentions_current_user = true;
        let mention = notifications::MentionNotification::from(&msg);
        let outcome = e.insert_live_message(ProviderId::TWITCH, msg, Some(mention));
        assert!(matches!(
            outcome,
            ingress::IngestOutcome::Accepted(Some(notifications::MentionAlert::Desktop(ref alert)))
                if alert.mention.channel_login == room && !alert.only_when_unfocused
        ));
        assert_eq!(e.history_for(ProviderId::TWITCH, room).len(), 1);
        let recorded = e.mention_notifications_for(ProviderId::TWITCH);
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0].channel_login, room);

        // MentionAlertMode::OpenChatsOnly still records the mention while suppressing desktop delivery.
        e.configure_notifications(crate::types::NotificationSettings {
            desktop_enabled: true,
            mentions_enabled: true,
            mention_alert_mode: crate::types::MentionAlertMode::OpenChatsOnly,
            ..Default::default()
        });
        let mut second_msg = chat_from(
            room,
            room,
            "chatter-1",
            "alice",
            &format!("msg2-{room}"),
            "second @viewer ping",
        );
        second_msg.mentions_current_user = true;
        let second_mention = notifications::MentionNotification::from(&second_msg);
        assert!(matches!(
            e.insert_live_message(ProviderId::TWITCH, second_msg, Some(second_mention)),
            ingress::IngestOutcome::Accepted(None)
        ));
        assert_eq!(e.mention_notifications_for(ProviderId::TWITCH).len(), 2);
    }
}

#[test]
fn recent_visits_only_record_while_enabled_clear_on_disable_and_do_not_carry_across_sessions() {
    let e = ChatEngine::new(ChatSettings {
        background_collection: vec![],
        ..Default::default()
    });
    let feed = e.subscribe(FeedScope::Channel("unfollowed_one".into()));
    let first = request(&e, 1);
    assert!(attach(&e, &first, "unfollowed_one", feed.id));
    e.detach("window", &first);
    assert!(e.state.lock().unwrap().providers[&ProviderId::TWITCH]
        .membership
        .lingering
        .is_empty());

    // Enabling Recent mid-session does not retroactively pull in earlier visits.
    e.configure(ChatSettings {
        background_collection: vec![crate::types::BackgroundChatCollection::Recent],
        ..Default::default()
    });
    assert!(e.state.lock().unwrap().providers[&ProviderId::TWITCH]
        .membership
        .lingering
        .is_empty());

    // Visits made while Recent is enabled are retained on close.
    let feed = e.subscribe(FeedScope::Channel("unfollowed_two".into()));
    let second = request(&e, 2);
    assert!(attach(&e, &second, "unfollowed_two", feed.id));
    e.detach("window", &second);
    assert!(e.state.lock().unwrap().providers[&ProviderId::TWITCH]
        .membership
        .lingering
        .contains("unfollowed_two"));

    // Turning Recent off clears recorded recent rooms immediately.
    e.configure(ChatSettings {
        background_collection: vec![crate::types::BackgroundChatCollection::Live],
        ..Default::default()
    });
    assert!(e.state.lock().unwrap().providers[&ProviderId::TWITCH]
        .membership
        .lingering
        .is_empty());

    // A fresh session starts without prior session visits.
    let next_session = ChatEngine::new(ChatSettings::default());
    assert!(!next_session
        .state
        .lock()
        .unwrap()
        .providers
        .contains_key(&ProviderId::TWITCH));
}

#[test]
fn unjoined_eviction_tracker_enforces_ttl_lru_and_rejoin_reset() {
    let mut tracker = UnjoinedEvictionTracker::new(Duration::from_secs(15 * 60), 2);
    let t0 = Instant::now();
    let r = |id: &str| (ProviderId::TWITCH, id.to_owned());

    // Record r1 and r2 as unjoined at t0 and t0 + 1m; neither exceeds TTL or cap (2).
    let retained = HashSet::from([r("r1"), r("r2")]);
    assert!(tracker.sweep(t0, &retained, &HashSet::new()).is_empty());
    let retained = HashSet::from([r("r1"), r("r2"), r("r3")]);
    // Adding r3 pushes unjoined count to 3 > cap 2 -> oldest (r1) evicted.
    let evicted = tracker.sweep(t0 + Duration::from_secs(60), &retained, &HashSet::new());
    assert_eq!(evicted, vec![r("r1")]);

    // Re-joining / pinning r2 resets its timer.
    let retained_after = HashSet::from([r("r2"), r("r3")]);
    assert!(tracker
        .sweep(
            t0 + Duration::from_secs(10 * 60),
            &retained_after,
            &HashSet::from([r("r2")]),
        )
        .is_empty());

    // At t0 + 16m, r3 has been unjoined for 15m -> TTL evicts r3; r2 became unjoined again at 16m.
    let evicted = tracker.sweep(
        t0 + Duration::from_secs(16 * 60),
        &retained_after,
        &HashSet::new(),
    );
    assert_eq!(evicted, vec![r("r3")]);

    // r2 survives until t0 + 31m, then expires via TTL.
    let only_r2 = HashSet::from([r("r2")]);
    assert!(tracker
        .sweep(t0 + Duration::from_secs(30 * 60), &only_r2, &HashSet::new())
        .is_empty());
    assert_eq!(
        tracker.sweep(t0 + Duration::from_secs(31 * 60), &only_r2, &HashSet::new()),
        vec![r("r2")]
    );
}

#[test]
fn chat_engine_evicts_unjoined_rooms_while_pinning_joined_foreground_and_user_cards() {
    use crate::chat::store::{UserHistoryScope, UserHistoryTarget};

    let e = engine(20);
    assert!(e.insert(chat_from(
        "c-joined", "joined", "u1", "maya", "m1", "joined"
    )));
    assert!(e.insert(chat_from("c-card", "cardroom", "u1", "maya", "m2", "card")));
    assert!(e.insert(chat_from("c-stale", "stale", "u1", "maya", "m3", "stale")));

    {
        let mut state = e.state.lock().unwrap();
        let rooms = state.rooms_for_mut(ProviderId::TWITCH);
        rooms.membership.selected.insert("joined".into());
        rooms
            .directory
            .insert("joined".into(), room_info("c-joined", "joined"));
    }

    let t0 = Instant::now();
    let scopes = HashSet::from([
        "c-joined".to_owned(),
        "c-card".to_owned(),
        "c-stale".to_owned(),
        "c-scope-only".to_owned(),
    ]);
    let pinned_cards = HashMap::from([(
        ProviderId::TWITCH,
        (HashSet::from(["c-card".to_owned()]), HashSet::new()),
    )]);

    // First sweep starts the 15-minute grace window for unjoined rooms.
    assert!(e
        .evict_unjoined_rooms_at(t0, &scopes, &pinned_cards)
        .is_empty());
    assert_eq!(e.eviction_generation(), 0);

    // After 15 minutes, c-stale and c-scope-only are evicted; joined and user-card-pinned stay.
    let mut evicted = e.evict_unjoined_rooms_at(t0 + UNJOINED_ROOM_TTL, &scopes, &pinned_cards);
    evicted.sort();
    assert_eq!(evicted, vec!["c-scope-only", "c-stale"]);
    assert_eq!(e.eviction_generation(), 1);

    assert!(e.history_for(ProviderId::TWITCH, "stale").is_empty());
    assert_eq!(e.history_for(ProviderId::TWITCH, "joined").len(), 1);
    assert_eq!(e.history_for(ProviderId::TWITCH, "cardroom").len(), 1);

    // Evicted room no longer appears in UserHistoryScope::All.
    let target = UserHistoryTarget {
        user_id: Some("u1".into()),
        login: "maya".into(),
    };
    let all_ids: Vec<_> = e
        .user_history_for(ProviderId::TWITCH, &UserHistoryScope::All, &target)
        .into_iter()
        .map(|entry| entry.message_id().to_owned())
        .collect();
    assert_eq!(all_ids, vec!["m1", "m2"]);

    // Closing the user card unpins c-card so it expires after its own 15-minute grace window.
    let remaining_scopes = HashSet::from(["c-joined".to_owned(), "c-card".to_owned()]);
    assert!(e
        .evict_unjoined_rooms_at(
            t0 + UNJOINED_ROOM_TTL + Duration::from_secs(60),
            &remaining_scopes,
            &HashMap::new(),
        )
        .is_empty());
    assert_eq!(
        e.evict_unjoined_rooms_at(
            t0 + UNJOINED_ROOM_TTL * 2 + Duration::from_secs(60),
            &remaining_scopes,
            &HashMap::new(),
        ),
        vec!["c-card"]
    );
    assert!(e.history_for(ProviderId::TWITCH, "cardroom").is_empty());
}

fn moderation_event(
    notification_id: &str,
    broadcaster_id: &str,
    broadcaster_login: &str,
    action: moderation::ModerationAction,
) -> moderation::ModerationEvent {
    moderation::ModerationEvent {
        notification_id: notification_id.into(),
        ts: "2026-12-25T12:00:00Z".into(),
        broadcaster_user_id: broadcaster_id.into(),
        broadcaster_user_login: broadcaster_login.into(),
        broadcaster_user_name: broadcaster_login.into(),
        action,
    }
}

fn mod_user(user_id: &str, login: &str) -> moderation::ModerationUser {
    moderation::ModerationUser {
        user_id: user_id.into(),
        login: login.into(),
        display_name: login.into(),
    }
}

#[test]
fn moderation_marks_deleted_messages_in_retained_history_snapshots_and_lag_resets() {
    use super::timeline::{SystemMessageIcon, SystemMessageInput, SystemMessageSegment};

    let e = engine(4);
    assert!(e.insert(chat_from("c1", "alpha", "u1", "alice", "m-evicted", "old")));
    assert!(e.insert(chat_from("c1", "alpha", "u1", "alice", "m1", "first")));
    assert!(e.insert(chat_from("c1", "alpha", "u2", "bob", "m2", "second")));
    assert!(e.insert(chat_from("c1", "alpha", "u1", "alice", "m3", "third")));
    assert!(e
        .insert_system_for(
            ProviderId::TWITCH,
            room_info("c1", "alpha"),
            SystemMessageInput {
                message_id: "sys-1".into(),
                ts: "2026-12-25T12:00:01Z".into(),
                segments: vec![SystemMessageSegment::Text {
                    text: "notice".into(),
                }],
                icon: Some(SystemMessageIcon::Info),
            },
        )
        .unwrap());
    // m-evicted has now been evicted because history limit is 4.
    assert!(e.insert(chat_from("c2", "beta", "u1", "alice", "b1", "other room")));

    let live_feed = e.subscribe(FeedScope::Channel("alpha".into()));
    let _ = live_feed.poll();

    // Single-message delete marks only m2.
    assert!(e.moderate(moderation_event(
        "mod-1",
        "c1",
        "alpha",
        moderation::ModerationAction::MessageDeleted {
            target: mod_user("u2", "bob"),
            message_id: "m2".into(),
        },
    )));
    // Duplicate notification_id is rejected cleanly.
    assert!(!e.moderate(moderation_event(
        "mod-1",
        "c1",
        "alpha",
        moderation::ModerationAction::MessageDeleted {
            target: mod_user("u2", "bob"),
            message_id: "m2".into(),
        },
    )));

    // Evicted message moderation still publishes on the live feed for paused UIs.
    assert!(e.moderate(moderation_event(
        "mod-evicted",
        "c1",
        "alpha",
        moderation::ModerationAction::MessageDeleted {
            target: mod_user("u1", "alice"),
            message_id: "m-evicted".into(),
        },
    )));
    let frames = live_feed.poll();
    assert_eq!(frames.len(), 2);
    assert!(matches!(
        &frames[1].event,
        FeedEvent::Moderation { event }
            if matches!(&event.action, moderation::ModerationAction::MessageDeleted { message_id, .. } if message_id == "m-evicted")
    ));

    // User clear marks all retained messages from alice in alpha, leaving system notice and beta untouched.
    assert!(e.moderate(moderation_event(
        "mod-2",
        "c1",
        "alpha",
        moderation::ModerationAction::UserMessagesCleared {
            target: mod_user("u1", "alice"),
        },
    )));

    let snapshot_feed = e.subscribe(FeedScope::Channel("alpha".into()));
    let FeedEvent::Snapshot { messages, .. } = &snapshot_feed.poll()[0].event else {
        panic!("expected snapshot");
    };
    assert_eq!(messages.len(), 4);
    assert!(messages[0].as_chat().unwrap().deleted); // m1
    assert!(messages[1].as_chat().unwrap().deleted); // m2
    assert!(messages[2].as_chat().unwrap().deleted); // m3
    assert!(matches!(messages[3], ChatTimelineEntry::System(_)));
    // Other channel's messages by alice remain untouched.
    assert!(
        !e.history_for(ProviderId::TWITCH, "beta")[0]
            .as_chat()
            .unwrap()
            .deleted
    );

    // Lag reset preserves deleted flags from repository.
    let lag_feed = e.subscribe(FeedScope::Channel("alpha".into()));
    let _ = lag_feed.poll();
    for i in 0..=FEED_CAPACITY {
        assert!(e.moderate(moderation_event(
            &format!("mod-lag-{i}"),
            "c1",
            "alpha",
            moderation::ModerationAction::MessageDeleted {
                target: mod_user("u2", "bob"),
                message_id: "m2".into(),
            },
        )));
    }
    let reset_frames = lag_feed.poll();
    let FeedEvent::Reset { messages, .. } = &reset_frames[0].event else {
        panic!("expected reset after feed lag");
    };
    assert_eq!(messages.len(), 4);
    assert!(messages[0].as_chat().unwrap().deleted);
    assert!(messages[1].as_chat().unwrap().deleted);
    assert!(messages[2].as_chat().unwrap().deleted);
}

#[test]
fn chat_cleared_respects_opt_in_setting_and_clears_chat_and_notices_with_accurate_metrics() {
    use super::timeline::{SystemMessageIcon, SystemMessageInput, SystemMessageSegment};
    use crate::chat::store::{UserHistoryScope, UserHistoryTarget};

    let e = engine(20);
    assert!(e.insert(chat_from("c1", "alpha", "u1", "alice", "m1", "hello")));
    assert!(e
        .insert_system_for(
            ProviderId::TWITCH,
            room_info("c1", "alpha"),
            SystemMessageInput {
                message_id: "sys-1".into(),
                ts: "2026-12-25T12:00:01Z".into(),
                segments: vec![SystemMessageSegment::Text {
                    text: "existing notice".into(),
                }],
                icon: Some(SystemMessageIcon::Info),
            },
        )
        .unwrap());
    assert!(e.insert(chat_from("c2", "beta", "u1", "alice", "b1", "keep beta")));

    let user_feed = e.subscribe(FeedScope::User {
        scope: UserHistoryScope::Channel {
            channel_id: "c1".into(),
            channel_login: "alpha".into(),
        },
        target: UserHistoryTarget {
            user_id: Some("u1".into()),
            login: "alice".into(),
        },
    });
    let _ = user_feed.poll();

    // Default clear_chat_on_chat_cleared = false leaves history untouched and does not route to user feed.
    assert!(e.moderate(moderation_event(
        "clear-ignored",
        "c1",
        "alpha",
        moderation::ModerationAction::ChatCleared,
    )));
    assert_eq!(e.history_for(ProviderId::TWITCH, "alpha").len(), 2);
    assert!(user_feed.poll().is_empty());

    // Opting in clears both chat messages and system notices in alpha and updates StoreMetrics.
    e.configure(ChatSettings {
        clear_chat_on_chat_cleared: true,
        ..Default::default()
    });
    let metrics_before = e.metrics();
    assert_eq!(metrics_before.channels_with_history, 2);
    assert_eq!(metrics_before.retained_messages, 3);

    assert!(e.moderate(moderation_event(
        "clear-enabled",
        "c1",
        "alpha",
        moderation::ModerationAction::ChatCleared,
    )));
    assert!(e.history_for(ProviderId::TWITCH, "alpha").is_empty());
    assert_eq!(e.history_for(ProviderId::TWITCH, "beta").len(), 1);
    let metrics_after = e.metrics();
    assert_eq!(metrics_after.channels_with_history, 1);
    assert_eq!(metrics_after.retained_messages, 1);
    assert!(metrics_after.estimated_history_bytes < metrics_before.estimated_history_bytes);

    // User feed receives ChatCleared when enabled.
    let user_frames = user_feed.poll();
    assert_eq!(user_frames.len(), 1);
    assert!(matches!(
        &user_frames[0].event,
        FeedEvent::Moderation { event }
            if matches!(event.action, moderation::ModerationAction::ChatCleared)
    ));

    // Returning to alpha gets an empty snapshot; inserting again restores metrics accurately.
    let return_feed = e.subscribe(FeedScope::Channel("alpha".into()));
    let FeedEvent::Snapshot { messages, .. } = &return_feed.poll()[0].event else {
        panic!("expected snapshot");
    };
    assert!(messages.is_empty());

    assert!(e.insert(chat_from("c1", "alpha", "u1", "alice", "m2", "fresh")));
    let metrics_repopulated = e.metrics();
    assert_eq!(metrics_repopulated.channels_with_history, 2);
    assert_eq!(metrics_repopulated.retained_messages, 2);
}

#[test]
fn moderation_routes_to_matching_user_feeds_and_stays_provider_scoped() {
    use crate::chat::store::{UserHistoryScope, UserHistoryTarget};

    let dev = ProviderId::new("dev");
    let e = ChatEngine::new(ChatSettings {
        clear_chat_on_chat_cleared: true,
        ..Default::default()
    });
    assert!(e.insert_entry_for(
        ProviderId::TWITCH,
        ChatTimelineEntry::Chat(chat_from("c1", "alpha", "u1", "alice", "m1", "twitch hi")),
    ));
    assert!(e.insert_entry_for(
        dev,
        ChatTimelineEntry::Chat(chat_from("c1", "alpha", "u1", "alice", "m1", "dev hi")),
    ));

    let twitch_channel =
        e.subscribe_provider(ProviderId::TWITCH, FeedScope::Channel("alpha".into()));
    let twitch_user_channel = e.subscribe_provider(
        ProviderId::TWITCH,
        FeedScope::User {
            scope: UserHistoryScope::Channel {
                channel_id: "c1".into(),
                channel_login: "alpha".into(),
            },
            target: UserHistoryTarget {
                user_id: Some("u1".into()),
                login: "alice".into(),
            },
        },
    );
    let twitch_user_all = e.subscribe_provider(
        ProviderId::TWITCH,
        FeedScope::User {
            scope: UserHistoryScope::All,
            target: UserHistoryTarget {
                user_id: Some("u1".into()),
                login: "alice".into(),
            },
        },
    );
    let twitch_other_user = e.subscribe_provider(
        ProviderId::TWITCH,
        FeedScope::User {
            scope: UserHistoryScope::All,
            target: UserHistoryTarget {
                user_id: Some("u2".into()),
                login: "bob".into(),
            },
        },
    );
    let dev_user = e.subscribe_provider(
        dev,
        FeedScope::User {
            scope: UserHistoryScope::All,
            target: UserHistoryTarget {
                user_id: Some("u1".into()),
                login: "alice".into(),
            },
        },
    );
    for feed in [
        &twitch_channel,
        &twitch_user_channel,
        &twitch_user_all,
        &twitch_other_user,
        &dev_user,
    ] {
        let _ = feed.poll();
    }

    // Moderation on dev provider must not touch Twitch history or Twitch feeds.
    assert!(e.moderate_from(
        dev,
        moderation_event(
            "dev-del-1",
            "c1",
            "alpha",
            moderation::ModerationAction::MessageDeleted {
                target: mod_user("u1", "alice"),
                message_id: "m1".into(),
            },
        ),
    ));
    assert!(e.history_for(dev, "alpha")[0].as_chat().unwrap().deleted);
    assert!(
        !e.history_for(ProviderId::TWITCH, "alpha")[0]
            .as_chat()
            .unwrap()
            .deleted
    );
    assert_eq!(dev_user.poll().len(), 1);
    assert!(twitch_channel.poll().is_empty());
    assert!(twitch_user_channel.poll().is_empty());
    assert!(twitch_user_all.poll().is_empty());

    // Moderation on Twitch routes only to matching Twitch user feeds (not bob or dev).
    assert!(e.moderate_from(
        ProviderId::TWITCH,
        moderation_event(
            "tw-del-1",
            "c1",
            "alpha",
            moderation::ModerationAction::UserMessagesCleared {
                target: mod_user("u1", "alice"),
            },
        ),
    ));
    assert!(
        e.history_for(ProviderId::TWITCH, "alpha")[0]
            .as_chat()
            .unwrap()
            .deleted
    );
    assert_eq!(twitch_channel.poll().len(), 1);
    assert_eq!(twitch_user_channel.poll().len(), 1);
    assert_eq!(twitch_user_all.poll().len(), 1);
    assert!(twitch_other_user.poll().is_empty());
    assert!(dev_user.poll().is_empty());

    // ChatCleared on dev clears only dev history and notifies only dev feeds.
    assert!(e.moderate_from(
        dev,
        moderation_event(
            "dev-clear-1",
            "c1",
            "alpha",
            moderation::ModerationAction::ChatCleared,
        ),
    ));
    assert!(e.history_for(dev, "alpha").is_empty());
    assert_eq!(e.history_for(ProviderId::TWITCH, "alpha").len(), 1);
    assert_eq!(dev_user.poll().len(), 1);
    assert!(twitch_channel.poll().is_empty());
    assert!(twitch_user_channel.poll().is_empty());
}

mod sqlite_persistence_tests {
    use super::*;
    use crate::badgemanager::Badge;
    use crate::chat::notifications::MentionRecipient;
    use crate::chat::runtime::prepare_feed;
    use crate::chat::timeline::{
        ChatTimelineEntry, SystemMessageIcon, SystemMessageInput, SystemMessageSegment,
    };
    use crate::chat_history_db::{
        ChannelLookup, ChatHistoryDb, ChatHistoryWriter, ChatHistoryWriterConfig, DB_FILE,
    };
    use crate::emote::Emote;
    use crate::message::{EmoteFragment, Fragment, MentionFragment, TextFragment};
    use crate::types::{BadgeRef, ChannelMessage, ChannelMessageType, ChatRoomInfo, ChatSettings};
    use std::collections::{HashMap, HashSet};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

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
            "pepo-chat-engine-sqlite-{tag}-{}-{id}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = ChatHistoryDb::open_at(&dir.join(DB_FILE));
        assert!(db.is_available());
        (TempDirGuard(dir), db)
    }

    fn new_writer(db: &ChatHistoryDb, enabled: bool) -> ChatHistoryWriter {
        ChatHistoryWriter::with_config(
            db.clone(),
            enabled,
            ChatHistoryWriterConfig {
                queue_capacity: 128,
                batch_cap: 32,
                flush_window: Duration::from_millis(20),
                ..ChatHistoryWriterConfig::default()
            },
            None,
        )
    }

    fn engine_with_history(
        settings: ChatSettings,
        writer: ChatHistoryWriter,
        account_id: &str,
        account_login: &str,
    ) -> Arc<ChatEngine> {
        let engine = ChatEngine::with_all_publishers_and_history(
            settings,
            None,
            None,
            None,
            None,
            Some(writer),
        );
        engine.configure_provider_persistence(ProviderId::TWITCH, true);
        engine.configure_provider_account(
            ProviderId::TWITCH,
            MentionRecipient {
                user_id: account_id.to_owned(),
                login: account_login.to_owned(),
            },
        );
        engine.configure_provider_persistence(ProviderId::new("dev"), false);
        engine
    }

    fn room_info(id: &str, login: &str) -> ChatRoomInfo {
        ChatRoomInfo {
            broadcaster_id: id.to_owned(),
            broadcaster_login: login.to_owned(),
            broadcaster_name: login.to_owned(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn make_chat(
        broadcaster_id: &str,
        login: &str,
        message_id: &str,
        user_id: &str,
        user_login: &str,
        user_name: &str,
        ts: &str,
        text: &str,
    ) -> ChannelMessage {
        ChannelMessage {
            ts: ts.to_owned(),
            formatted_time: String::new(),
            timestamp_generation: 0,
            broadcaster_user_id: broadcaster_id.to_owned(),
            broadcaster_user_name: login.to_owned(),
            broadcaster_user_login: login.to_owned(),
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
            index: 0,
            channel_sequence: 0,
            mentions_current_user: false,
            deleted: false,
        }
    }

    #[tokio::test]
    async fn hydrates_persisted_entries_dedupes_live_merge_and_excludes_dev_provider() {
        let (_dir, db) = temp_db("hydrate-merge");
        let writer = new_writer(&db, true);
        let engine1 =
            engine_with_history(ChatSettings::default(), writer.clone(), "acc-1", "alice");
        let room = room_info("b1", "alpha");

        let mut rich = make_chat(
            "b1",
            "alpha",
            "m1",
            "u1",
            "chatter1",
            "OldDisplay",
            "2026-12-27T10:00:01Z",
            "KEKW hi @alice",
        );
        rich.badges = vec![Arc::new(BadgeRef {
            set_id: "subscriber".to_owned(),
            id: "12".to_owned(),
            info: "12".to_owned(),
            badge: Arc::new(Badge {
                set_id: "subscriber".to_owned(),
                id: "12".to_owned(),
                image_url_1x: "https://cdn.example/sub12-1x.png".to_owned(),
                image_url_2x: "https://cdn.example/sub12-2x.png".to_owned(),
                image_url_4x: "https://cdn.example/sub12-4x.png".to_owned(),
                title: "1-Year Subscriber".to_owned(),
                description: "Subscribed for 12 months".to_owned(),
            }),
        })];
        rich.fragments = vec![
            Fragment::Emote(EmoteFragment {
                index: 0,
                emote: Arc::new(Emote {
                    id: "emote-1".to_owned(),
                    name: "KEKW".to_owned(),
                    tier: String::new(),
                    emote_type: "globals".to_owned(),
                    emote_set_id: String::new(),
                    format: vec!["static".to_owned()],
                    scale: vec!["1.0".to_owned()],
                    theme_mode: vec!["dark".to_owned()],
                    url: "https://cdn.example/kekw.webp".to_owned(),
                    provider: "7TV".to_owned(),
                    scope: "Global".to_owned(),
                }),
            }),
            Fragment::Text(TextFragment {
                index: 1,
                text: " hi ".to_owned(),
            }),
            Fragment::Mention(MentionFragment {
                index: 2,
                text: "@alice".to_owned(),
                login: "alice".to_owned(),
                user_id: Some("acc-1".to_owned()),
                display_name: Some("Alice".to_owned()),
            }),
        ];
        assert!(engine1.insert(rich));
        assert!(engine1
            .insert_system_for(
                ProviderId::TWITCH,
                room.clone(),
                SystemMessageInput {
                    message_id: "sys-1".to_owned(),
                    ts: "2026-12-27T10:00:02Z".to_owned(),
                    segments: vec![SystemMessageSegment::Text {
                        text: "Slow mode enabled".to_owned(),
                    }],
                    icon: Some(SystemMessageIcon::Clock),
                },
            )
            .unwrap());
        assert!(engine1.insert(make_chat(
            "b1",
            "alpha",
            "m2",
            "u2",
            "chatter2",
            "Chatter2",
            "2026-12-27T10:00:03Z",
            "will be deleted",
        )));
        assert!(engine1.moderate(moderation_event(
            "mod-del-m2",
            "b1",
            "alpha",
            moderation::ModerationAction::MessageDeleted {
                target: mod_user("u2", "chatter2"),
                message_id: "m2".to_owned(),
            },
        )));

        // Dev provider traffic must never write to SQLite.
        let dev = ProviderId::new("dev");
        assert!(engine1.insert_entry_for(
            dev,
            ChatTimelineEntry::Chat(make_chat(
                "dev-b1",
                "dev-room",
                "dev-m1",
                "dev-u1",
                "devchatter",
                "DevChatter",
                "2026-12-27T10:00:04Z",
                "dev only",
            )),
        ));

        engine1.shutdown();
        writer.flush().await;
        let writes_before_hydrate = writer.metrics().enqueued_ops;
        assert!(db
            .read_room_history("dev", ChannelLookup::by_id("dev-b1"), None, 10)
            .unwrap()
            .entries
            .is_empty());

        // Restart into a new engine sharing the same DB; simulate concurrent/background
        // live traffic arriving before the user opens #alpha (including a duplicate m2
        // and a newer live message from u1 with an updated display name).
        let engine2 =
            engine_with_history(ChatSettings::default(), writer.clone(), "acc-1", "alice");
        assert!(engine2.insert(make_chat(
            "b1",
            "alpha",
            "m2",
            "u2",
            "chatter2",
            "Chatter2",
            "2026-12-27T10:00:03Z",
            "will be deleted",
        )));
        assert!(engine2.insert(make_chat(
            "b1",
            "alpha",
            "m3-live",
            "u1",
            "chatter1",
            "FreshLiveDisplay",
            "2026-12-27T10:00:05Z",
            "live before open",
        )));
        let writes_after_live = writer.metrics().enqueued_ops;
        assert_eq!(writes_after_live, writes_before_hydrate + 2);

        let ctx = engine2.feed_context("main");
        let req = ChatFeedRequest {
            epoch: ctx.epoch,
            revision: 1,
        };
        let (_info, feed) = prepare_feed(
            &engine2,
            ProviderId::TWITCH,
            "main",
            &req,
            "alpha".to_owned(),
            std::future::ready(Ok(room.clone())),
        )
        .await
        .unwrap();

        let frames = feed.poll();
        let FeedEvent::Snapshot { messages, .. } = &frames[0].event else {
            panic!("expected snapshot frame");
        };
        let ids: Vec<_> = messages.iter().map(ChatTimelineEntry::message_id).collect();
        assert_eq!(ids, vec!["m1", "sys-1", "m2", "m3-live"]);

        // Monotonic session indices <= snapshot cursor (history divider invariant).
        for pair in messages.windows(2) {
            assert!(pair[0].index() < pair[1].index());
        }
        assert!(messages.last().unwrap().index() <= frames[0].cursor);

        // Hydrated badges, emotes, mention flag, and formatted timestamps intact.
        let m1 = messages[0].as_chat().unwrap();
        assert_eq!(m1.badges.len(), 1);
        assert_eq!(m1.badges[0].set_id, "subscriber");
        assert!(matches!(m1.fragments[0], Fragment::Emote(_)));
        assert!(m1.mentions_current_user);
        assert!(!m1.formatted_time.is_empty());
        assert_eq!(m1.channel_sequence, 0);
        assert!(matches!(messages[1], ChatTimelineEntry::System(_)));
        assert_eq!(messages[2].as_chat().unwrap().channel_sequence, 1);
        assert_eq!(messages[3].as_chat().unwrap().channel_sequence, 2);

        // UserDirectory populated from hydrated entries without clobbering fresher live metadata.
        let u1 = engine2
            .cached_user_for(ProviderId::TWITCH, Some("u1"), "chatter1")
            .unwrap();
        assert_eq!(u1.display_name, "FreshLiveDisplay");
        let u2 = engine2
            .cached_user_for(ProviderId::TWITCH, Some("u2"), "chatter2")
            .unwrap();
        assert_eq!(u2.display_name, "Chatter2");

        // Hydrating must not double-persist restored rows.
        assert_eq!(writer.metrics().enqueued_ops, writes_after_live);
        writer.shutdown_blocking();
    }

    #[tokio::test]
    async fn evict_unjoined_rooms_preserves_sqlite_and_rehydrates_on_reopen() {
        let (_dir, db) = temp_db("evict-reopen");
        let writer = new_writer(&db, true);
        let engine = engine_with_history(ChatSettings::default(), writer.clone(), "acc-1", "alice");
        let room = room_info("b1", "alpha");

        assert!(engine.insert(make_chat(
            "b1",
            "alpha",
            "m1",
            "u1",
            "viewer",
            "Viewer",
            "2026-12-27T10:00:01Z",
            "before eviction",
        )));
        writer.flush().await;

        let t0 = Instant::now();
        let empty_scopes = HashSet::new();
        let empty_cards = HashMap::new();
        assert!(engine
            .evict_unjoined_rooms_at(t0, &empty_scopes, &empty_cards)
            .is_empty());
        let evicted =
            engine.evict_unjoined_rooms_at(t0 + UNJOINED_ROOM_TTL, &empty_scopes, &empty_cards);
        assert_eq!(evicted, vec!["b1"]);
        assert!(engine.history_for(ProviderId::TWITCH, "alpha").is_empty());

        let ctx = engine.feed_context("main");
        let req = ChatFeedRequest {
            epoch: ctx.epoch,
            revision: 1,
        };
        let (_info, feed) = prepare_feed(
            &engine,
            ProviderId::TWITCH,
            "main",
            &req,
            "alpha".to_owned(),
            std::future::ready(Ok(room)),
        )
        .await
        .unwrap();
        let frames = feed.poll();
        let FeedEvent::Snapshot { messages, .. } = &frames[0].event else {
            panic!("expected snapshot");
        };
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].message_id(), "m1");
        writer.shutdown_blocking();
    }

    #[tokio::test]
    async fn account_switch_recalculates_mentions_with_non_prose_exclusion() {
        let (_dir, db) = temp_db("account-switch");
        let writer = new_writer(&db, true);
        let engine_alice = engine_with_history(
            ChatSettings::default(),
            writer.clone(),
            "acc-alice",
            "alice",
        );
        let room = room_info("b1", "alpha");

        assert!(engine_alice.insert(make_chat(
            "b1",
            "alpha",
            "m-alice",
            "u-other",
            "other",
            "Other",
            "2026-12-27T10:00:01Z",
            "hello @alice",
        )));
        assert!(engine_alice.insert(make_chat(
            "b1",
            "alpha",
            "m-bob",
            "u-other",
            "other",
            "Other",
            "2026-12-27T10:00:02Z",
            "hello @bob",
        )));
        let mut emote_named_bob = make_chat(
            "b1",
            "alpha",
            "m-emote",
            "u-other",
            "other",
            "Other",
            "2026-12-27T10:00:03Z",
            "bob",
        );
        emote_named_bob.fragments = vec![Fragment::Emote(EmoteFragment {
            index: 0,
            emote: Arc::new(Emote {
                id: "emote-bob".to_owned(),
                name: "bob".to_owned(),
                tier: String::new(),
                emote_type: "globals".to_owned(),
                emote_set_id: String::new(),
                format: vec!["static".to_owned()],
                scale: vec!["1.0".to_owned()],
                theme_mode: vec!["dark".to_owned()],
                url: "https://cdn.example/bob.webp".to_owned(),
                provider: "BTTV".to_owned(),
                scope: "Global".to_owned(),
            }),
        })];
        assert!(engine_alice.insert(emote_named_bob));
        assert!(engine_alice.insert(make_chat(
            "b1",
            "alpha",
            "m-self-bob",
            "acc-bob",
            "bob",
            "Bob",
            "2026-12-27T10:00:04Z",
            "I am @bob",
        )));
        engine_alice.shutdown();
        writer.flush().await;

        let engine_bob =
            engine_with_history(ChatSettings::default(), writer.clone(), "acc-bob", "bob");
        let ctx = engine_bob.feed_context("main");
        let req = ChatFeedRequest {
            epoch: ctx.epoch,
            revision: 1,
        };
        let (_info, feed) = prepare_feed(
            &engine_bob,
            ProviderId::TWITCH,
            "main",
            &req,
            "alpha".to_owned(),
            std::future::ready(Ok(room)),
        )
        .await
        .unwrap();
        let frames = feed.poll();
        let FeedEvent::Snapshot { messages, .. } = &frames[0].event else {
            panic!("expected snapshot");
        };
        let mention_flags: Vec<(&str, bool)> = messages
            .iter()
            .map(|entry| {
                let chat = entry.as_chat().unwrap();
                (chat.message_id.as_str(), chat.mentions_current_user)
            })
            .collect();
        assert_eq!(
            mention_flags,
            vec![
                ("m-alice", false),
                ("m-bob", true),
                ("m-emote", false),
                ("m-self-bob", false),
            ]
        );
        writer.shutdown_blocking();
    }

    #[tokio::test]
    async fn moderation_persists_off_ram_and_chat_cleared_keeps_sqlite_intact() {
        let (_dir, db) = temp_db("moderation-clear");
        let writer = new_writer(&db, true);
        let settings = ChatSettings {
            message_limit: 2,
            clear_chat_on_chat_cleared: true,
            ..ChatSettings::default()
        };
        let engine = engine_with_history(settings.clone(), writer.clone(), "acc-1", "alice");
        let room = room_info("b1", "alpha");

        // Open room first so it is marked hydrated.
        let ctx = engine.feed_context("main");
        let req1 = ChatFeedRequest {
            epoch: ctx.epoch.clone(),
            revision: 1,
        };
        let (_info, _feed1) = prepare_feed(
            &engine,
            ProviderId::TWITCH,
            "main",
            &req1,
            "alpha".to_owned(),
            std::future::ready(Ok(room.clone())),
        )
        .await
        .unwrap();

        // Insert 3 messages with message_limit = 2 -> m1 rolls off RAM ring buffer.
        assert!(engine.insert(make_chat(
            "b1",
            "alpha",
            "m1",
            "u1",
            "user1",
            "User1",
            "2026-12-27T10:00:01Z",
            "rolled off ram",
        )));
        assert!(engine.insert(make_chat(
            "b1",
            "alpha",
            "m2",
            "u2",
            "user2",
            "User2",
            "2026-12-27T10:00:02Z",
            "before timeout",
        )));
        assert!(engine.insert(make_chat(
            "b1",
            "alpha",
            "m3",
            "u2",
            "user2",
            "User2",
            "2026-12-27T10:05:00Z",
            "after timeout ts",
        )));

        // Delete off-RAM m1 and clear u2 up to 10:01:00Z.
        assert!(engine.moderate(moderation_event(
            "mod-del-off-ram",
            "b1",
            "alpha",
            moderation::ModerationAction::MessageDeleted {
                target: mod_user("u1", "user1"),
                message_id: "m1".to_owned(),
            },
        )));
        let mut user_clear = moderation_event(
            "mod-timeout-u2",
            "b1",
            "alpha",
            moderation::ModerationAction::UserMessagesCleared {
                target: mod_user("u2", "user2"),
            },
        );
        user_clear.ts = "2026-12-27T10:01:00Z".to_owned();
        assert!(engine.moderate(user_clear));

        // Room-wide /clear clears RAM only, never SQLite.
        assert!(engine.moderate(moderation_event(
            "mod-chat-clear",
            "b1",
            "alpha",
            moderation::ModerationAction::ChatCleared,
        )));
        assert!(engine.history_for(ProviderId::TWITCH, "alpha").is_empty());

        // Reopening within the same session keeps the room cleared.
        let req2 = ChatFeedRequest {
            epoch: ctx.epoch,
            revision: 2,
        };
        let (_info, feed2) = prepare_feed(
            &engine,
            ProviderId::TWITCH,
            "main",
            &req2,
            "alpha".to_owned(),
            std::future::ready(Ok(room.clone())),
        )
        .await
        .unwrap();
        let frames2 = feed2.poll();
        let FeedEvent::Snapshot { messages, .. } = &frames2[0].event else {
            panic!("expected snapshot");
        };
        assert!(messages.is_empty());

        engine.shutdown();
        writer.flush().await;

        // SQLite still has all 3 rows with m1 & m2 deleted and m3 (ts > cutoff) intact.
        let persisted = db
            .read_room_history("twitch", ChannelLookup::by_id("b1"), None, 10)
            .unwrap();
        let deleted_state: Vec<(&str, bool)> = persisted
            .entries
            .iter()
            .map(|e| {
                let chat = e.entry.as_chat().unwrap();
                (chat.message_id.as_str(), chat.deleted)
            })
            .collect();
        assert_eq!(
            deleted_state,
            vec![("m1", true), ("m2", true), ("m3", false)]
        );

        // Fresh engine after restart restores latest message_limit entries from SQLite.
        let engine2 = engine_with_history(settings, writer.clone(), "acc-1", "alice");
        let ctx2 = engine2.feed_context("main");
        let req3 = ChatFeedRequest {
            epoch: ctx2.epoch,
            revision: 1,
        };
        let (_info, feed3) = prepare_feed(
            &engine2,
            ProviderId::TWITCH,
            "main",
            &req3,
            "alpha".to_owned(),
            std::future::ready(Ok(room)),
        )
        .await
        .unwrap();
        let frames3 = feed3.poll();
        let FeedEvent::Snapshot { messages, .. } = &frames3[0].event else {
            panic!("expected snapshot");
        };
        let restored: Vec<(&str, bool)> = messages
            .iter()
            .map(|e| {
                let chat = e.as_chat().unwrap();
                (chat.message_id.as_str(), chat.deleted)
            })
            .collect();
        assert_eq!(restored, vec![("m2", true), ("m3", false)]);
        writer.shutdown_blocking();
    }

    #[tokio::test]
    async fn persistence_toggle_off_and_on_pauses_io_without_data_loss() {
        let (_dir, db) = temp_db("toggle-off-on");
        let writer = new_writer(&db, true);
        let engine1 =
            engine_with_history(ChatSettings::default(), writer.clone(), "acc-1", "alice");
        let room = room_info("b1", "alpha");

        assert!(engine1.insert(make_chat(
            "b1",
            "alpha",
            "m1",
            "u1",
            "viewer",
            "Viewer",
            "2026-12-27T10:00:01Z",
            "persisted before disable",
        )));

        // Disabling flushes m1 and stops persisting m2.
        engine1.configure(ChatSettings {
            history_persistence_enabled: false,
            ..ChatSettings::default()
        });
        writer.flush().await;
        assert!(engine1.insert(make_chat(
            "b1",
            "alpha",
            "m2",
            "u1",
            "viewer",
            "Viewer",
            "2026-12-27T10:00:02Z",
            "ram only while disabled",
        )));
        engine1.shutdown();
        writer.flush().await;

        // Restart with persistence OFF: opening #alpha does not hydrate from SQLite.
        let engine2 = engine_with_history(
            ChatSettings {
                history_persistence_enabled: false,
                ..ChatSettings::default()
            },
            writer.clone(),
            "acc-1",
            "alice",
        );
        let ctx = engine2.feed_context("main");
        let req1 = ChatFeedRequest {
            epoch: ctx.epoch.clone(),
            revision: 1,
        };
        let (_info, feed1) = prepare_feed(
            &engine2,
            ProviderId::TWITCH,
            "main",
            &req1,
            "alpha".to_owned(),
            std::future::ready(Ok(room.clone())),
        )
        .await
        .unwrap();
        let frames1 = feed1.poll();
        let FeedEvent::Snapshot { messages, .. } = &frames1[0].event else {
            panic!("expected snapshot");
        };
        assert!(messages.is_empty());

        // Re-enable persistence: existing DB data (m1) is still intact and hydrates on open,
        // and new messages (m3) persist again.
        engine2.configure(ChatSettings::default());
        let req2 = ChatFeedRequest {
            epoch: ctx.epoch,
            revision: 2,
        };
        let (_info, feed2) = prepare_feed(
            &engine2,
            ProviderId::TWITCH,
            "main",
            &req2,
            "alpha".to_owned(),
            std::future::ready(Ok(room)),
        )
        .await
        .unwrap();
        let frames2 = feed2.poll();
        let FeedEvent::Snapshot { messages, .. } = &frames2[0].event else {
            panic!("expected snapshot");
        };
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].message_id(), "m1");

        assert!(engine2.insert(make_chat(
            "b1",
            "alpha",
            "m3",
            "u1",
            "viewer",
            "Viewer",
            "2026-12-27T10:00:03Z",
            "persisted after re-enable",
        )));
        writer.flush().await;

        let persisted = db
            .read_room_history("twitch", ChannelLookup::by_id("b1"), None, 10)
            .unwrap();
        let ids: Vec<_> = persisted
            .entries
            .iter()
            .map(|e| e.entry.message_id())
            .collect();
        assert_eq!(ids, vec!["m1", "m3"]);
        writer.shutdown_blocking();
    }

    #[tokio::test]
    async fn room_snapshot_reset_and_load_older_channel_history_paginate_accurately() {
        let (_dir, db) = temp_db("room-scrollback-pagination");
        let writer = new_writer(&db, true);
        let room = room_info("b1", "alpha");

        // Seed 5 entries in SQLite: m1 (mentions bob), sys-1, m2, m3, m4.
        let engine1 = engine_with_history(
            ChatSettings::default(),
            writer.clone(),
            "acc-alice",
            "alice",
        );
        assert!(engine1.insert(make_chat(
            "b1",
            "alpha",
            "m1",
            "u1",
            "chatter1",
            "OldDisplayName",
            "2026-12-27T10:00:01Z",
            "hey @bob from long ago",
        )));
        assert!(engine1
            .insert_system_for(
                ProviderId::TWITCH,
                room.clone(),
                SystemMessageInput {
                    message_id: "sys-1".to_owned(),
                    ts: "2026-12-27T10:00:02Z".to_owned(),
                    segments: vec![SystemMessageSegment::Text {
                        text: "Notice in scrollback".to_owned(),
                    }],
                    icon: Some(SystemMessageIcon::Info),
                },
            )
            .unwrap());
        for (i, ts) in [
            ("m2", "2026-12-27T10:00:03Z"),
            ("m3", "2026-12-27T10:00:04Z"),
            ("m4", "2026-12-27T10:00:05Z"),
        ] {
            assert!(engine1.insert(make_chat(
                "b1",
                "alpha",
                i,
                "u2",
                "chatter2",
                "Chatter2",
                ts,
                &format!("message {i}"),
            )));
        }
        engine1.shutdown();
        writer.flush().await;

        // Reopen as bob with message_limit = 3 and 1 concurrent live message (m5-live)
        // from u1 with a newer display name. Merging 3 hydrated + 1 live drains m2,
        // so Snapshot should retain [m3, m4, m5-live] with oldest_cursor pointing at m3.
        let settings = ChatSettings {
            message_limit: 3,
            ..ChatSettings::default()
        };
        let engine2 = engine_with_history(settings, writer.clone(), "acc-bob", "bob");
        assert!(engine2.insert(make_chat(
            "b1",
            "alpha",
            "m5-live",
            "u1",
            "chatter1",
            "FreshDisplayName",
            "2026-12-27T10:00:06Z",
            "live update",
        )));

        let ctx = engine2.feed_context("main");
        let req = ChatFeedRequest {
            epoch: ctx.epoch,
            revision: 1,
        };
        let (_info, feed) = prepare_feed(
            &engine2,
            ProviderId::TWITCH,
            "main",
            &req,
            "alpha".to_owned(),
            std::future::ready(Ok(room.clone())),
        )
        .await
        .unwrap();

        let frames = feed.poll();
        let FeedEvent::Snapshot {
            messages,
            pagination,
        } = &frames[0].event
        else {
            panic!("expected snapshot");
        };
        let snap_ids: Vec<_> = messages.iter().map(ChatTimelineEntry::message_id).collect();
        assert_eq!(snap_ids, vec!["m3", "m4", "m5-live"]);
        let snap_page = pagination.as_ref().expect("persisted snapshot pagination");
        assert!(snap_page.has_more);
        let cursor1 = snap_page
            .oldest_cursor
            .expect("hydrated front entry should expose oldest_cursor");

        // Page 1 (limit 2): should return [sys-1, m2] with has_more = true.
        let page1 = engine2
            .load_older_channel_history(
                ProviderId::TWITCH,
                "b1",
                "alpha",
                HistoryCursor::EntryId { entry_id: cursor1 },
                Some(2),
            )
            .await
            .unwrap();
        let page1_ids: Vec<_> = page1
            .entries
            .iter()
            .map(ChatTimelineEntry::message_id)
            .collect();
        assert_eq!(page1_ids, vec!["sys-1", "m2"]);
        assert!(page1.has_more);
        assert!(page1.next_cursor.is_some());
        assert!(!page1.entries[0].as_chat().is_some());
        assert!(!page1.entries[1]
            .as_chat()
            .unwrap()
            .formatted_time
            .is_empty());

        // Page 2 (limit 2): should return [m1] with has_more = false and bob mention evaluated.
        let page2 = engine2
            .load_older_channel_history(
                ProviderId::TWITCH,
                "b1",
                "alpha",
                HistoryCursor::EntryId {
                    entry_id: page1.next_cursor.unwrap(),
                },
                Some(2),
            )
            .await
            .unwrap();
        assert_eq!(page2.entries.len(), 1);
        assert!(!page2.has_more);
        let m1 = page2.entries[0].as_chat().unwrap();
        assert_eq!(m1.message_id, "m1");
        assert!(m1.mentions_current_user);
        assert!(!m1.formatted_time.is_empty());

        // Paginating older messages must NOT clobber u1's fresher display name in UserDirectory.
        let u1 = engine2
            .cached_user_for(ProviderId::TWITCH, Some("u1"), "chatter1")
            .unwrap();
        assert_eq!(u1.display_name, "FreshDisplayName");

        // Non-persisting DevChatProvider emits pagination = None and returns empty page.
        let dev_provider = ProviderId::new("dev");
        let dev_feed = engine2.subscribe_provider(dev_provider, FeedScope::Channel("dev".into()));
        let dev_frames = dev_feed.poll();
        let FeedEvent::Snapshot { pagination, .. } = &dev_frames[0].event else {
            panic!("expected dev snapshot");
        };
        assert!(pagination.is_none());
        let dev_page = engine2
            .load_older_channel_history(
                dev_provider,
                "dev-b1",
                "dev",
                HistoryCursor::EntryId { entry_id: 999 },
                Some(10),
            )
            .await
            .unwrap();
        assert!(dev_page.entries.is_empty());
        assert!(!dev_page.has_more);

        // Lagged subscriber receives FeedEvent::Reset with pagination metadata intact.
        for i in 0..=FEED_CAPACITY {
            assert!(engine2.insert(make_chat(
                "b1",
                "alpha",
                &format!("burst-{i}"),
                "u2",
                "chatter2",
                "Chatter2",
                "2026-12-27T10:01:00Z",
                "burst",
            )));
        }
        let reset_frames = feed.poll();
        let FeedEvent::Reset {
            messages: reset_msgs,
            pagination: reset_pagination,
        } = &reset_frames[0].event
        else {
            panic!("expected reset frame");
        };
        assert_eq!(reset_msgs.len(), 3);
        let reset_page = reset_pagination.as_ref().expect("reset pagination");
        assert!(reset_page.has_more);

        // Disabling persistence causes load_older_channel_history to return empty page.
        engine2.configure(ChatSettings {
            history_persistence_enabled: false,
            message_limit: 3,
            ..ChatSettings::default()
        });
        let disabled_page = engine2
            .load_older_channel_history(
                ProviderId::TWITCH,
                "b1",
                "alpha",
                HistoryCursor::EntryId { entry_id: cursor1 },
                Some(10),
            )
            .await
            .unwrap();
        assert!(disabled_page.entries.is_empty());
        assert!(!disabled_page.has_more);

        writer.shutdown_blocking();
    }

    #[tokio::test]
    async fn live_overflow_background_probe_and_chat_cleared_update_pagination_state() {
        let (_dir, db) = temp_db("room-scrollback-edges");
        let writer = new_writer(&db, true);
        let room = room_info("b1", "alpha");
        let settings = ChatSettings {
            message_limit: 2,
            clear_chat_on_chat_cleared: true,
            ..ChatSettings::default()
        };

        // 1. Fresh room overflows message_limit live -> has_more = true with Message cursor.
        let engine = engine_with_history(settings.clone(), writer.clone(), "acc-1", "alice");
        for (id, ts) in [
            ("live-1", "2026-12-27T11:00:01Z"),
            ("live-2", "2026-12-27T11:00:02Z"),
            ("live-3", "2026-12-27T11:00:03Z"),
            ("live-4", "2026-12-27T11:00:04Z"),
        ] {
            assert!(engine.insert(make_chat(
                "b1", "alpha", id, "u1", "viewer", "Viewer", ts, id,
            )));
        }
        let feed =
            engine.subscribe_provider(ProviderId::TWITCH, FeedScope::Channel("alpha".into()));
        let frames = feed.poll();
        let FeedEvent::Snapshot {
            messages,
            pagination,
        } = &frames[0].event
        else {
            panic!("expected snapshot");
        };
        assert_eq!(
            messages
                .iter()
                .map(ChatTimelineEntry::message_id)
                .collect::<Vec<_>>(),
            vec!["live-3", "live-4"]
        );
        let page_meta = pagination.as_ref().unwrap();
        assert!(page_meta.has_more);
        assert!(page_meta.oldest_cursor.is_none());

        // Fetch older entries using Message cursor (triggers writer flush automatically).
        let older = engine
            .load_older_channel_history(
                ProviderId::TWITCH,
                "b1",
                "alpha",
                HistoryCursor::Message {
                    kind: HistoryEntryKind::Chat,
                    message_id: "live-3".to_owned(),
                    ts: Some("2026-12-27T11:00:03Z".to_owned()),
                    broadcaster_id: None,
                },
                Some(10),
            )
            .await
            .unwrap();
        assert_eq!(
            older
                .entries
                .iter()
                .map(ChatTimelineEntry::message_id)
                .collect::<Vec<_>>(),
            vec!["live-1", "live-2"]
        );
        assert!(!older.has_more);

        // Limit clamp check: limit 0 clamps to 1.
        let clamped = engine
            .load_older_channel_history(
                ProviderId::TWITCH,
                "b1",
                "alpha",
                HistoryCursor::Message {
                    kind: HistoryEntryKind::Chat,
                    message_id: "live-3".to_owned(),
                    ts: None,
                    broadcaster_id: None,
                },
                Some(0),
            )
            .await
            .unwrap();
        assert_eq!(clamped.entries.len(), 1);
        assert_eq!(clamped.entries[0].message_id(), "live-2");
        assert!(clamped.has_more);

        // 2. /clear resets has_more to false for the cleared room view without wiping SQLite.
        assert!(engine.moderate(moderation_event(
            "mod-clear",
            "b1",
            "alpha",
            moderation::ModerationAction::ChatCleared,
        )));
        let cleared_feed =
            engine.subscribe_provider(ProviderId::TWITCH, FeedScope::Channel("alpha".into()));
        let cleared_frames = cleared_feed.poll();
        let FeedEvent::Snapshot {
            messages,
            pagination,
        } = &cleared_frames[0].event
        else {
            panic!("expected snapshot");
        };
        assert!(messages.is_empty());
        assert_eq!(
            pagination.as_ref(),
            Some(&FeedPagination {
                oldest_cursor: None,
                has_more: false,
                total_count: None,
                deleted_count: None,
            })
        );
        engine.shutdown();
        writer.flush().await;

        // 3. New engine receives exactly message_limit (2) live messages in background before open.
        // prepare_feed probes SQLite and discovers the 4 earlier rows from prior session.
        let engine2 = engine_with_history(settings, writer.clone(), "acc-1", "alice");
        assert!(engine2.insert(make_chat(
            "b1",
            "alpha",
            "live-5",
            "u1",
            "viewer",
            "Viewer",
            "2026-12-27T11:00:05Z",
            "live-5",
        )));
        assert!(engine2.insert(make_chat(
            "b1",
            "alpha",
            "live-6",
            "u1",
            "viewer",
            "Viewer",
            "2026-12-27T11:00:06Z",
            "live-6",
        )));
        let ctx = engine2.feed_context("main");
        let req = ChatFeedRequest {
            epoch: ctx.epoch,
            revision: 1,
        };
        let (_info, probe_feed) = prepare_feed(
            &engine2,
            ProviderId::TWITCH,
            "main",
            &req,
            "alpha".to_owned(),
            std::future::ready(Ok(room)),
        )
        .await
        .unwrap();
        let probe_frames = probe_feed.poll();
        let FeedEvent::Snapshot {
            messages,
            pagination,
        } = &probe_frames[0].event
        else {
            panic!("expected snapshot");
        };
        assert_eq!(
            messages
                .iter()
                .map(ChatTimelineEntry::message_id)
                .collect::<Vec<_>>(),
            vec!["live-5", "live-6"]
        );
        let probed = pagination.as_ref().expect("probed pagination");
        assert!(probed.has_more);
        assert!(probed.oldest_cursor.is_some());

        writer.shutdown_blocking();
    }

    #[tokio::test]
    async fn user_history_channel_and_all_hydrate_from_sqlite_merge_ram_and_paginate() {
        use crate::chat::store::{UserHistoryScope, UserHistoryTarget};

        let (_dir, db) = temp_db("user-history-sqlite-pagination");
        let writer = new_writer(&db, true);
        let room1 = room_info("b1", "alpha");

        // Session 1: seed alice across b1 (3 chats + 1 referencing system notice) and b2 (1 chat).
        // Mark m1 deleted; m1 mentions bob.
        let engine1 = engine_with_history(
            ChatSettings::default(),
            writer.clone(),
            "acc-alice",
            "alice",
        );
        assert!(engine1.insert(make_chat(
            "b1",
            "alpha",
            "m1",
            "u1",
            "chatter1",
            "OldAlice",
            "2026-12-27T10:00:01Z",
            "hey @bob oldest",
        )));
        assert!(engine1
            .insert_system_for(
                ProviderId::TWITCH,
                room1.clone(),
                SystemMessageInput {
                    message_id: "sys-1".to_owned(),
                    ts: "2026-12-27T10:00:02Z".to_owned(),
                    segments: vec![
                        SystemMessageSegment::User {
                            user_id: "u1".to_owned(),
                            login: "chatter1".to_owned(),
                            display_name: "OldAlice".to_owned(),
                        },
                        SystemMessageSegment::Text {
                            text: " was timed out.".to_owned(),
                        },
                    ],
                    icon: Some(SystemMessageIcon::Clock),
                },
            )
            .unwrap());
        assert!(engine1.insert(make_chat(
            "b2",
            "beta",
            "m2-b2",
            "u1",
            "chatter1",
            "OldAlice",
            "2026-12-27T10:00:03Z",
            "hello from beta @bob",
        )));
        assert!(engine1.insert(make_chat(
            "b1",
            "alpha",
            "m3",
            "u1",
            "chatter1",
            "OldAlice",
            "2026-12-27T10:00:04Z",
            "third in alpha",
        )));
        assert!(engine1.insert(make_chat(
            "b1",
            "alpha",
            "m4",
            "u1",
            "chatter1",
            "OldAlice",
            "2026-12-27T10:00:05Z",
            "fourth in alpha",
        )));
        assert!(engine1.moderate(moderation_event(
            "mod-del-m1",
            "b1",
            "alpha",
            moderation::ModerationAction::MessageDeleted {
                message_id: "m1".to_owned(),
                target: moderation::ModerationUser {
                    user_id: "u1".to_owned(),
                    login: "chatter1".to_owned(),
                    display_name: "OldAlice".to_owned(),
                },
            },
        )));
        engine1.shutdown();
        writer.flush().await;

        // Session 2 as bob with message_limit = 3 (bounds initial user-history snapshot to 3).
        // Insert live m5 in alpha with fresher display name, and keep b2 completely unjoined/evicted.
        let settings = ChatSettings {
            message_limit: 3,
            ..ChatSettings::default()
        };
        let engine2 = engine_with_history(settings, writer.clone(), "acc-bob", "bob");
        assert!(engine2.insert(make_chat(
            "b1",
            "alpha",
            "m5-live",
            "u1",
            "chatter1",
            "FreshAlice",
            "2026-12-27T10:00:06Z",
            "live in alpha",
        )));

        let target = UserHistoryTarget {
            user_id: Some("u1".to_owned()),
            login: "chatter1".to_owned(),
        };
        let chan_scope = UserHistoryScope::Channel {
            channel_id: "b1".to_owned(),
            channel_login: "alpha".to_owned(),
        };

        // 1. Channel-scoped user history: 5 entries in b1 (m1 del, sys-1, m3, m4, m5-live);
        // initial snapshot bounded to 3 -> [m3, m4, m5-live], total_count = 5, deleted_count = 1.
        let ctx = engine2.feed_context("user-card-1");
        let req1 = ChatFeedRequest {
            epoch: ctx.epoch.clone(),
            revision: 1,
        };
        assert!(engine2.begin_request("user-card-1", &req1));
        let feed1 = engine2
            .prepare_user_history_feed(
                ProviderId::TWITCH,
                "user-card-1",
                &req1,
                chan_scope.clone(),
                target.clone(),
            )
            .await
            .unwrap();
        let frames1 = feed1.poll();
        let FeedEvent::Snapshot {
            messages,
            pagination,
        } = &frames1[0].event
        else {
            panic!("expected user history snapshot");
        };
        assert_eq!(
            messages
                .iter()
                .map(ChatTimelineEntry::message_id)
                .collect::<Vec<_>>(),
            vec!["m3", "m4", "m5-live"]
        );
        // Indices are strictly ascending and non-zero.
        assert!(messages.iter().all(|entry| entry.index() > 0));
        assert!(messages.windows(2).all(|w| w[0].index() < w[1].index()));
        let page_meta = pagination.as_ref().expect("persisted user pagination");
        assert!(page_meta.has_more);
        assert_eq!(page_meta.total_count, Some(5));
        assert_eq!(page_meta.deleted_count, Some(1));
        let oldest_cursor = page_meta.oldest_cursor.expect("oldest cursor");

        // Load older Channel page -> [m1 (deleted + mentions bob), sys-1].
        let older_chan = engine2
            .load_older_user_history(
                ProviderId::TWITCH,
                &chan_scope,
                &target,
                HistoryCursor::EntryId {
                    entry_id: oldest_cursor,
                },
                Some(10),
            )
            .await
            .unwrap();
        assert!(!older_chan.has_more);
        assert_eq!(
            older_chan
                .entries
                .iter()
                .map(ChatTimelineEntry::message_id)
                .collect::<Vec<_>>(),
            vec!["m1", "sys-1"]
        );
        let m1 = older_chan.entries[0].as_chat().unwrap();
        assert!(m1.deleted);
        assert!(m1.mentions_current_user);
        assert!(!m1.formatted_time.is_empty());

        // Hydrating/paginating older entries must NOT clobber FreshAlice in UserDirectory.
        let cached = engine2
            .cached_user_for(ProviderId::TWITCH, Some("u1"), "chatter1")
            .unwrap();
        assert_eq!(cached.display_name, "FreshAlice");

        // 2. Detach channel card, evict alpha from RAM, and verify UserHistoryScope::All still restores b1 + b2 from SQLite!
        drop(feed1);
        engine2.detach("user-card-1", &req1);
        let t0 = Instant::now();
        assert!(engine2
            .evict_unjoined_rooms_at(t0, &std::collections::HashSet::new(), &HashMap::new())
            .is_empty());
        let evicted = engine2.evict_unjoined_rooms_at(
            t0 + UNJOINED_ROOM_TTL + Duration::from_secs(1),
            &std::collections::HashSet::new(),
            &HashMap::new(),
        );
        assert!(evicted.contains(&"b1".to_owned()));
        assert!(engine2.history_for(ProviderId::TWITCH, "alpha").is_empty());

        let req2 = ChatFeedRequest {
            epoch: ctx.epoch.clone(),
            revision: 2,
        };
        assert!(engine2.begin_request("user-card-1", &req2));
        let feed_all = engine2
            .prepare_user_history_feed(
                ProviderId::TWITCH,
                "user-card-1",
                &req2,
                UserHistoryScope::All,
                target.clone(),
            )
            .await
            .unwrap();
        let all_frames = feed_all.poll();
        let FeedEvent::Snapshot {
            messages: all_msgs,
            pagination: all_pagination,
        } = &all_frames[0].event
        else {
            panic!("expected All snapshot");
        };
        // 6 entries across b1 + b2; newest 3 -> [m3, m4, m5-live].
        assert_eq!(
            all_msgs
                .iter()
                .map(ChatTimelineEntry::message_id)
                .collect::<Vec<_>>(),
            vec!["m3", "m4", "m5-live"]
        );
        let all_meta = all_pagination.as_ref().expect("All pagination");
        assert!(all_meta.has_more);
        assert_eq!(all_meta.total_count, Some(6));
        assert_eq!(all_meta.deleted_count, Some(1));

        // Load older All page using Message cursor -> includes evicted b2 entry m2-b2 with bob mention!
        let older_all = engine2
            .load_older_user_history(
                ProviderId::TWITCH,
                &UserHistoryScope::All,
                &target,
                HistoryCursor::Message {
                    kind: HistoryEntryKind::Chat,
                    message_id: "m3".to_owned(),
                    ts: Some("2026-12-27T10:00:04Z".to_owned()),
                    broadcaster_id: Some("b1".to_owned()),
                },
                Some(2),
            )
            .await
            .unwrap();
        assert!(older_all.has_more);
        assert_eq!(
            older_all
                .entries
                .iter()
                .map(ChatTimelineEntry::message_id)
                .collect::<Vec<_>>(),
            vec!["sys-1", "m2-b2"]
        );
        assert!(
            older_all.entries[1]
                .as_chat()
                .unwrap()
                .mentions_current_user
        );

        // 3. Non-persisting DevChatProvider emits pagination = None and returns empty page.
        let dev_provider = ProviderId::new("dev");
        let dev_ctx = engine2.feed_context("user-card-dev");
        let dev_req = ChatFeedRequest {
            epoch: dev_ctx.epoch,
            revision: 1,
        };
        assert!(engine2.begin_request("user-card-dev", &dev_req));
        let dev_feed = engine2
            .prepare_user_history_feed(
                dev_provider,
                "user-card-dev",
                &dev_req,
                chan_scope.clone(),
                target.clone(),
            )
            .await
            .unwrap();
        let dev_frames = dev_feed.poll();
        let FeedEvent::Snapshot { pagination, .. } = &dev_frames[0].event else {
            panic!("expected dev snapshot");
        };
        assert!(pagination.is_none());
        let dev_page = engine2
            .load_older_user_history(
                dev_provider,
                &chan_scope,
                &target,
                HistoryCursor::EntryId { entry_id: 999 },
                Some(10),
            )
            .await
            .unwrap();
        assert!(dev_page.entries.is_empty());
        assert!(!dev_page.has_more);

        // 4. Lagged user subscriber receives FeedEvent::Reset with pagination metadata intact.
        for i in 0..=FEED_CAPACITY {
            assert!(engine2.insert(make_chat(
                "b1",
                "alpha",
                &format!("burst-{i}"),
                "u1",
                "chatter1",
                "FreshAlice",
                "2026-12-27T10:02:00Z",
                "burst",
            )));
        }
        let reset_frames = feed_all.poll();
        let FeedEvent::Reset {
            messages: reset_msgs,
            pagination: reset_pagination,
        } = &reset_frames[0].event
        else {
            panic!("expected reset frame");
        };
        assert_eq!(reset_msgs.len(), 3);
        assert!(reset_pagination.as_ref().is_some_and(|p| p.has_more));

        // 5. Disabling history persistence falls back to RAM-only snapshot & empty older page.
        engine2.configure(ChatSettings {
            history_persistence_enabled: false,
            message_limit: 3,
            ..ChatSettings::default()
        });
        let req3 = ChatFeedRequest {
            epoch: ctx.epoch,
            revision: 3,
        };
        assert!(engine2.begin_request("user-card-1", &req3));
        let disabled_feed = engine2
            .prepare_user_history_feed(
                ProviderId::TWITCH,
                "user-card-1",
                &req3,
                chan_scope.clone(),
                target.clone(),
            )
            .await
            .unwrap();
        let disabled_frames = disabled_feed.poll();
        let FeedEvent::Snapshot { pagination, .. } = &disabled_frames[0].event else {
            panic!("expected disabled snapshot");
        };
        assert!(pagination.is_none());
        let disabled_page = engine2
            .load_older_user_history(
                ProviderId::TWITCH,
                &chan_scope,
                &target,
                HistoryCursor::EntryId {
                    entry_id: oldest_cursor,
                },
                Some(10),
            )
            .await
            .unwrap();
        assert!(disabled_page.entries.is_empty());
        assert!(!disabled_page.has_more);

        writer.shutdown_blocking();
    }

    #[tokio::test]
    async fn clear_channel_history_evicts_ram_resets_channel_and_user_feeds_and_preserves_other_channels(
    ) {
        let (_dir, db) = temp_db("clear-channel-history");
        let writer = new_writer(&db, true);

        // Seed beta into SQLite, then restart so beta is evicted from RAM while still in SQLite.
        let seed_engine =
            engine_with_history(ChatSettings::default(), writer.clone(), "acc-1", "viewer");
        assert!(seed_engine.insert(make_chat(
            "b2",
            "beta",
            "beta-1",
            "u1",
            "chatter1",
            "Chatter1",
            "2026-12-27T10:00:01Z",
            "hello beta 1",
        )));
        assert!(seed_engine.insert(make_chat(
            "b2",
            "beta",
            "beta-2",
            "u1",
            "chatter1",
            "Chatter1",
            "2026-12-27T10:00:02Z",
            "hello beta 2",
        )));
        seed_engine.shutdown();
        writer.flush().await;

        let engine =
            engine_with_history(ChatSettings::default(), writer.clone(), "acc-1", "viewer");
        let alpha_room = room_info("b1", "alpha");
        assert!(engine.insert(make_chat(
            "b1",
            "alpha",
            "alpha-1",
            "u1",
            "chatter1",
            "Chatter1",
            "2026-12-27T10:00:03Z",
            "hello alpha 1",
        )));
        assert!(engine.insert(make_chat(
            "b1",
            "alpha",
            "alpha-2",
            "u1",
            "chatter1",
            "Chatter1",
            "2026-12-27T10:00:04Z",
            "hello alpha 2",
        )));
        writer.flush().await;

        let stats_before = db.stats().unwrap();
        assert_eq!(stats_before.total_entries, 4);
        assert_eq!(stats_before.channels.len(), 2);

        // Open active alpha room feed, unaffected beta room feed, channel user feed, and all-channels user feed.
        let main_ctx = engine.feed_context("main");
        let alpha_req = ChatFeedRequest {
            epoch: main_ctx.epoch,
            revision: 1,
        };
        let (_info, alpha_feed) = prepare_feed(
            &engine,
            ProviderId::TWITCH,
            "main",
            &alpha_req,
            "alpha".to_owned(),
            std::future::ready(Ok(alpha_room)),
        )
        .await
        .unwrap();
        let _ = alpha_feed.poll();

        let beta_feed =
            engine.subscribe_provider(ProviderId::TWITCH, FeedScope::Channel("beta".to_owned()));
        let _ = beta_feed.poll();

        let target = UserHistoryTarget {
            user_id: Some("u1".to_owned()),
            login: "chatter1".to_owned(),
        };
        let card1_ctx = engine.feed_context("card-channel");
        let card1_req = ChatFeedRequest {
            epoch: card1_ctx.epoch,
            revision: 1,
        };
        assert!(engine.begin_request("card-channel", &card1_req));
        let user_alpha_feed = engine
            .prepare_user_history_feed(
                ProviderId::TWITCH,
                "card-channel",
                &card1_req,
                UserHistoryScope::Channel {
                    channel_id: "b1".to_owned(),
                    channel_login: "alpha".to_owned(),
                },
                target.clone(),
            )
            .await
            .unwrap();
        let _ = user_alpha_feed.poll();

        let card2_ctx = engine.feed_context("card-all");
        let card2_req = ChatFeedRequest {
            epoch: card2_ctx.epoch,
            revision: 1,
        };
        assert!(engine.begin_request("card-all", &card2_req));
        let user_all_feed = engine
            .prepare_user_history_feed(
                ProviderId::TWITCH,
                "card-all",
                &card2_req,
                UserHistoryScope::All,
                target,
            )
            .await
            .unwrap();
        let initial_all = user_all_feed.poll();
        let FeedEvent::Snapshot {
            messages: initial_all_msgs,
            pagination: initial_all_pag,
        } = &initial_all[0].event
        else {
            panic!("expected snapshot for all-scope user feed");
        };
        assert_eq!(initial_all_msgs.len(), 4);
        assert_eq!(initial_all_pag.as_ref().unwrap().total_count, Some(4));

        // Clear alpha via writer barrier + engine clear.
        let outcome = writer
            .clear_channel("twitch".to_owned(), "b1".to_owned())
            .await
            .unwrap();
        assert_eq!(outcome.deleted_entries, 2);
        assert_eq!(outcome.cleared_login.as_deref(), Some("alpha"));
        assert_eq!(outcome.stats.total_entries, 2);
        assert_eq!(outcome.stats.channels.len(), 1);
        assert_eq!(outcome.stats.channels[0].broadcaster_id, "b2");

        engine
            .clear_channel_history(ProviderId::TWITCH, "b1", outcome.cleared_login.as_deref())
            .await;

        assert!(engine.history_for(ProviderId::TWITCH, "alpha").is_empty());
        assert!(!engine
            .state
            .lock()
            .unwrap()
            .hydrated_rooms
            .contains(&(ProviderId::TWITCH, "b1".to_owned())));

        // Alpha channel feed receives empty Reset with persistence pagination intact.
        let alpha_frames = alpha_feed.poll();
        assert_eq!(alpha_frames.len(), 1);
        let FeedEvent::Reset {
            messages,
            pagination,
        } = &alpha_frames[0].event
        else {
            panic!("expected Reset on cleared channel feed");
        };
        assert!(messages.is_empty());
        assert_eq!(
            *pagination,
            Some(FeedPagination {
                oldest_cursor: None,
                has_more: false,
                total_count: None,
                deleted_count: None,
            })
        );

        // Beta channel feed was unaffected.
        assert!(beta_feed.poll().is_empty());

        // Channel-scoped user feed receives empty Reset with zeroed counts.
        let user_alpha_frames = user_alpha_feed.poll();
        assert_eq!(user_alpha_frames.len(), 1);
        let FeedEvent::Reset {
            messages,
            pagination,
        } = &user_alpha_frames[0].event
        else {
            panic!("expected Reset on cleared channel user feed");
        };
        assert!(messages.is_empty());
        assert_eq!(
            *pagination,
            Some(FeedPagination {
                oldest_cursor: None,
                has_more: false,
                total_count: Some(0),
                deleted_count: Some(0),
            })
        );

        // All-channels user feed re-snapshots from SQLite + RAM, keeping evicted beta messages.
        let user_all_frames = user_all_feed.poll();
        assert_eq!(user_all_frames.len(), 1);
        let FeedEvent::Reset {
            messages,
            pagination,
        } = &user_all_frames[0].event
        else {
            panic!("expected Reset on all-scope user feed");
        };
        let remaining_ids: Vec<_> = messages.iter().map(ChatTimelineEntry::message_id).collect();
        assert_eq!(remaining_ids, vec!["beta-1", "beta-2"]);
        let all_pag = pagination
            .as_ref()
            .expect("persisted pagination on all-scope Reset");
        assert_eq!(all_pag.total_count, Some(2));
        assert_eq!(all_pag.deleted_count, Some(0));
        assert!(!all_pag.has_more);

        writer.shutdown_blocking();
    }

    #[tokio::test]
    async fn clear_all_history_resets_persisted_rooms_and_feeds_and_works_when_disabled() {
        let (_dir, db) = temp_db("clear-all-history");
        let writer = new_writer(&db, true);
        let engine =
            engine_with_history(ChatSettings::default(), writer.clone(), "acc-1", "viewer");
        let dev_provider = ProviderId::new("dev");
        engine.configure_provider_persistence(dev_provider, false);

        assert!(engine.insert(make_chat(
            "b1",
            "alpha",
            "m1",
            "u1",
            "chatter1",
            "Chatter1",
            "2026-12-27T10:00:01Z",
            "alpha msg",
        )));
        assert!(engine.insert(make_chat(
            "b2",
            "beta",
            "m2",
            "u1",
            "chatter1",
            "Chatter1",
            "2026-12-27T10:00:02Z",
            "beta msg",
        )));
        assert!(engine.insert_entry_for(
            dev_provider,
            ChatTimelineEntry::Chat(make_chat(
                "dev-b1",
                "devroom",
                "dev-1",
                "u1",
                "chatter1",
                "Chatter1",
                "2026-12-27T10:00:03Z",
                "dev msg",
            ))
        ));
        writer.flush().await;

        let alpha_feed =
            engine.subscribe_provider(ProviderId::TWITCH, FeedScope::Channel("alpha".to_owned()));
        let _ = alpha_feed.poll();
        let dev_feed =
            engine.subscribe_provider(dev_provider, FeedScope::Channel("devroom".to_owned()));
        let _ = dev_feed.poll();
        let user_feed = engine.subscribe_provider(
            ProviderId::TWITCH,
            FeedScope::User {
                scope: UserHistoryScope::All,
                target: UserHistoryTarget {
                    user_id: Some("u1".to_owned()),
                    login: "chatter1".to_owned(),
                },
            },
        );
        let _ = user_feed.poll();

        // Disable persistence: new live message is RAM-only, existing SQLite data stays intact.
        engine.configure(ChatSettings {
            history_persistence_enabled: false,
            ..ChatSettings::default()
        });
        assert!(engine.insert(make_chat(
            "b1",
            "alpha",
            "m3-ram-only",
            "u1",
            "chatter1",
            "Chatter1",
            "2026-12-27T10:00:04Z",
            "ram only",
        )));
        let _ = alpha_feed.poll();
        let _ = user_feed.poll();
        writer.flush().await;
        assert_eq!(db.stats().unwrap().total_entries, 2);

        // Clear all while persistence is disabled: deletes SQLite, clears Twitch RAM/feeds, leaves dev intact.
        let outcome = writer.clear_all().await.unwrap();
        assert_eq!(outcome.deleted_entries, 2);
        assert_eq!(outcome.stats.total_entries, 0);
        assert!(outcome.stats.channels.is_empty());

        engine.clear_all_history().await;
        assert!(engine.history_for(ProviderId::TWITCH, "alpha").is_empty());
        assert!(engine.history_for(ProviderId::TWITCH, "beta").is_empty());
        assert_eq!(engine.history_for(dev_provider, "devroom").len(), 1);
        assert!(dev_feed.poll().is_empty());

        let alpha_frames = alpha_feed.poll();
        assert_eq!(alpha_frames.len(), 1);
        assert!(matches!(
            &alpha_frames[0].event,
            FeedEvent::Reset {
                messages,
                pagination: None
            } if messages.is_empty()
        ));
        let user_frames = user_feed.poll();
        assert_eq!(user_frames.len(), 1);
        assert!(matches!(
            &user_frames[0].event,
            FeedEvent::Reset {
                messages,
                pagination: None
            } if messages.is_empty()
        ));

        // Re-enable persistence, persist a new message, and verify clear_all emits persisted pagination Reset.
        engine.configure(ChatSettings {
            history_persistence_enabled: true,
            ..ChatSettings::default()
        });
        assert!(engine.insert(make_chat(
            "b1",
            "alpha",
            "m4-persisted",
            "u1",
            "chatter1",
            "Chatter1",
            "2026-12-27T10:00:05Z",
            "persisted again",
        )));
        let _ = alpha_feed.poll();
        let _ = user_feed.poll();
        let outcome2 = writer.clear_all().await.unwrap();
        assert_eq!(outcome2.deleted_entries, 1);
        assert_eq!(outcome2.stats.total_entries, 0);
        engine.clear_all_history().await;

        let alpha_frames2 = alpha_feed.poll();
        let FeedEvent::Reset {
            messages,
            pagination,
        } = &alpha_frames2[0].event
        else {
            panic!("expected Reset on channel feed");
        };
        assert!(messages.is_empty());
        assert_eq!(
            *pagination,
            Some(FeedPagination {
                oldest_cursor: None,
                has_more: false,
                total_count: None,
                deleted_count: None,
            })
        );

        let user_frames2 = user_feed.poll();
        let FeedEvent::Reset {
            messages,
            pagination,
        } = &user_frames2[0].event
        else {
            panic!("expected Reset on user feed");
        };
        assert!(messages.is_empty());
        assert_eq!(
            *pagination,
            Some(FeedPagination {
                oldest_cursor: None,
                has_more: false,
                total_count: Some(0),
                deleted_count: Some(0),
            })
        );

        writer.shutdown_blocking();
    }
}
