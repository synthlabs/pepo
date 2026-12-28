use super::*;
use crate::chat::moderation::ModerationAction;
use crate::chat::notices::NoticeAction;
use crate::chat::store::{UserHistoryScope, UserHistoryTarget};
use crate::chat::timeline::ChatTimelineEntry;
use crate::chat::{ChatFeedRequest, FeedEvent, FeedFrame, FeedScope, FEED_CAPACITY};
use crate::emote::cache::{EmoteCache, MultiCache};
use crate::types::{ChatSettings, MentionAlertMode, NotificationSettings};

pub(crate) struct FixtureContext {
    pub settings: std::sync::Mutex<NotificationSettings>,
    pub caches: Vec<EmoteCache>,
    pub badge: Option<Arc<Badge>>,
    pub recipient: Option<MentionRecipient>,
    pub joined: bool,
}

impl Default for FixtureContext {
    fn default() -> Self {
        Self {
            settings: std::sync::Mutex::new(NotificationSettings::default()),
            caches: Vec::new(),
            badge: None,
            recipient: None,
            joined: true,
        }
    }
}

impl IngressContext for FixtureContext {
    fn settings(&self) -> (NotificationSettings, EmoteSettings) {
        (
            self.settings.lock().unwrap().clone(),
            EmoteSettings::default(),
        )
    }

    fn emote_cache(
        &self,
        _: &ChatRoomInfo,
        _: &[MessagePart],
        _: &EmoteSettings,
    ) -> Box<dyn EmoteCacheTrait> {
        Box::new(MultiCache::new(self.caches.clone()))
    }

    fn resolve_badge(&self, _: &ChatRoomInfo, _: &IncomingBadge) -> Option<Arc<Badge>> {
        self.badge.clone()
    }

    fn mention_recipient(&self) -> Option<&MentionRecipient> {
        self.recipient.as_ref()
    }

    fn room_is_joined(&self, _: &ChatRoomInfo) -> bool {
        self.joined
    }
}

pub(crate) fn message(id: &str, author_name: &str) -> IncomingMessage {
    IncomingMessage {
        room: ChatRoomInfo {
            broadcaster_id: "room-id".into(),
            broadcaster_login: "room".into(),
            broadcaster_name: "Room".into(),
        },
        id: id.into(),
        timestamp: "2026-10-25T00:00:00Z".into(),
        author_id: "author-id".into(),
        author_login: "viewer".into(),
        author_name: author_name.into(),
        text: "hello @recipient".into(),
        parts: Vec::new(),
        message_type: ChannelMessageType::Text,
        badges: Vec::new(),
        color: String::new(),
    }
}

#[test]
fn identical_native_ids_are_isolated_in_history_and_live_feeds() {
    let other = ProviderId::new("fixture");
    let engine = ChatEngine::new(ChatSettings::default());
    engine.configure_notifications(NotificationSettings {
        desktop_enabled: true,
        mention_alert_mode: MentionAlertMode::OpenChatsOnly,
        ..Default::default()
    });
    let twitch_feed = engine.subscribe(FeedScope::Channel("room".into()));
    let other_feed = engine.subscribe_provider(other, FeedScope::Channel("room".into()));
    let target = UserHistoryTarget {
        user_id: Some("author-id".into()),
        login: "viewer".into(),
    };
    let twitch_user = engine.subscribe(FeedScope::User {
        scope: UserHistoryScope::All,
        target: target.clone(),
    });
    let other_user = engine.subscribe_provider(
        other,
        FeedScope::User {
            scope: UserHistoryScope::All,
            target: target.clone(),
        },
    );
    let request = ChatFeedRequest {
        epoch: engine.feed_context("twitch").epoch,
        revision: 1,
    };
    assert!(engine.begin_request("twitch", &request));
    assert!(engine.attach("twitch", &request, "room".into(), twitch_feed.id));

    let context = || FixtureContext {
        recipient: Some(MentionRecipient {
            user_id: "recipient-id".into(),
            login: "recipient".into(),
        }),
        ..Default::default()
    };
    let twitch = ChatIngress::new(&engine, ProviderId::TWITCH, context());
    let fixture = ChatIngress::new(&engine, other, context());
    let submit = |ingress: &ChatIngress, name| {
        ingress.submit(IncomingChatEvent::Message(message("same", name)))
    };
    assert!(matches!(
        submit(&twitch, "Twitch name"),
        IngestOutcome::Accepted(Some(_))
    ));
    assert!(matches!(
        submit(&fixture, "Fixture name"),
        IngestOutcome::Accepted(None)
    ));
    assert!(matches!(
        submit(&twitch, "Twitch name"),
        IngestOutcome::Rejected
    ));
    assert!(matches!(
        submit(&fixture, "Fixture name"),
        IngestOutcome::Rejected
    ));
    assert_eq!(
        engine
            .mention_notifications_for(crate::chat::ProviderId::TWITCH)
            .len(),
        1
    );
    assert_eq!(
        engine
            .state
            .lock()
            .unwrap()
            .notifications
            .mentions(other)
            .len(),
        1
    );

    for (ingress, name) in [(&twitch, "Twitch name"), (&fixture, "Fixture name")] {
        let room = message("same", name).room;
        for accepted in [true, false] {
            let outcome = ingress.submit(IncomingChatEvent::Moderation(ModerationEvent {
                notification_id: "same".into(),
                ts: "2026-10-25T00:00:00Z".into(),
                broadcaster_user_id: room.broadcaster_id.clone(),
                broadcaster_user_login: room.broadcaster_login.clone(),
                broadcaster_user_name: room.broadcaster_name.clone(),
                action: ModerationAction::ChatCleared,
            }));
            let notice = ingress.submit(IncomingChatEvent::Notice(NoticeEvent {
                id: "same".into(),
                timestamp: "2026-10-25T00:00:00Z".into(),
                room: room.clone(),
                subscription_generation: None,
                action: NoticeAction::ChatCleared,
            }));
            assert_eq!(matches!(outcome, IngestOutcome::Accepted(None)), accepted);
            assert_eq!(matches!(notice, IngestOutcome::Accepted(None)), accepted);
        }
    }

    for (name, room_feed, user_feed, provider) in [
        ("Twitch name", twitch_feed, twitch_user, ProviderId::TWITCH),
        ("Fixture name", other_feed, other_user, other),
    ] {
        let frames = room_feed.poll();
        assert_eq!(frames.len(), 4);
        assert_chat_frame(&frames[1], name);
        assert!(matches!(frames[2].event, FeedEvent::Moderation { .. }));
        assert!(matches!(
            frames[3].event,
            FeedEvent::Message {
                message: ChatTimelineEntry::System(_)
            }
        ));
        let frames = user_feed.poll();
        assert_eq!(frames.len(), 2);
        assert_chat_frame(&frames[1], name);
        let snapshot = engine
            .subscribe_provider(
                provider,
                FeedScope::User {
                    scope: UserHistoryScope::All,
                    target: target.clone(),
                },
            )
            .poll();
        assert!(
            matches!(&snapshot[0].event, FeedEvent::Snapshot { messages, .. }
            if messages.len() == 1 && messages[0].as_chat().unwrap().chatter_user_name == name)
        );
        assert_eq!(
            engine
                .cached_user_for(provider, Some("author-id"), "author")
                .map(|user| user.display_name),
            Some(name.into())
        );
    }
    assert_eq!(
        engine
            .history_for(crate::chat::ProviderId::TWITCH, "room")
            .len(),
        2
    );
    engine.shutdown();
    let replacement = ChatEngine::new(ChatSettings::default());
    assert!(matches!(
        submit(&fixture, "Fixture name"),
        IngestOutcome::Rejected
    ));
    assert!(replacement
        .history_for(crate::chat::ProviderId::TWITCH, "room")
        .is_empty());
}

#[test]
fn lagged_feed_recovers_only_its_provider_history() {
    let other = ProviderId::new("fixture");
    let engine = ChatEngine::new(ChatSettings {
        message_limit: 2,
        ..Default::default()
    });
    let fixture = ChatIngress::new(&engine, other, FixtureContext::default());
    let twitch = ChatIngress::new(&engine, ProviderId::TWITCH, FixtureContext::default());
    let feed = engine.subscribe_provider(other, FeedScope::Channel("room".into()));
    for index in 0..=FEED_CAPACITY {
        let id = index.to_string();
        assert!(matches!(
            fixture.submit(IncomingChatEvent::Message(message(&id, "Fixture name"))),
            IngestOutcome::Accepted(None)
        ));
        assert!(matches!(
            twitch.submit(IncomingChatEvent::Message(message(&id, "Twitch name"))),
            IngestOutcome::Accepted(None)
        ));
    }
    let frames = feed.poll();
    assert_eq!(frames.len(), 1);
    let FeedEvent::Reset { messages, .. } = &frames[0].event else {
        panic!("expected reset");
    };
    assert_eq!(messages.len(), 2);
    assert!(messages
        .iter()
        .all(|message| message.as_chat().unwrap().chatter_user_name == "Fixture name"));
    assert_eq!(
        messages[1].as_chat().unwrap().channel_sequence,
        FEED_CAPACITY as u64
    );
}

fn assert_chat_frame(frame: &FeedFrame, name: &str) {
    let FeedEvent::Message {
        message: ChatTimelineEntry::Chat(message),
    } = &frame.event
    else {
        panic!("expected chat message");
    };
    assert_eq!(message.chatter_user_name, name);
    assert_eq!(message.channel_sequence, 0);
}

#[test]
fn ingress_stamps_mentions_current_user_using_match_rules_and_keeps_retained_values_stable() {
    let settings = Arc::new(std::sync::Mutex::new(NotificationSettings {
        desktop_enabled: false,
        ..Default::default()
    }));

    struct SharedSettingsContext {
        settings: Arc<std::sync::Mutex<NotificationSettings>>,
        caches: Vec<EmoteCache>,
        recipient: MentionRecipient,
    }

    impl IngressContext for SharedSettingsContext {
        fn settings(&self) -> (NotificationSettings, EmoteSettings) {
            (
                self.settings.lock().unwrap().clone(),
                EmoteSettings::default(),
            )
        }

        fn emote_cache(
            &self,
            _: &ChatRoomInfo,
            _: &[MessagePart],
            _: &EmoteSettings,
        ) -> Box<dyn EmoteCacheTrait> {
            Box::new(MultiCache::new(self.caches.clone()))
        }

        fn resolve_badge(&self, _: &ChatRoomInfo, _: &IncomingBadge) -> Option<Arc<Badge>> {
            None
        }

        fn mention_recipient(&self) -> Option<&MentionRecipient> {
            Some(&self.recipient)
        }

        fn room_is_joined(&self, _: &ChatRoomInfo) -> bool {
            true
        }
    }

    let emote_cache = EmoteCache::new("room-id".into(), "TestProvider".into());
    emote_cache.set_emote(
        "maya".into(),
        crate::emote::Emote {
            id: "emote-1".into(),
            name: "maya".into(),
            ..Default::default()
        },
    );

    let engine = ChatEngine::new(ChatSettings::default());
    engine.configure_notifications(settings.lock().unwrap().clone());
    let channel_feed = engine.subscribe(FeedScope::Channel("room".into()));
    let user_feed = engine.subscribe(FeedScope::User {
        scope: UserHistoryScope::Channel {
            channel_id: "room-id".into(),
            channel_login: "room".into(),
        },
        target: UserHistoryTarget {
            user_id: Some("author-id".into()),
            login: "viewer".into(),
        },
    });
    let ingress = ChatIngress::new(
        &engine,
        ProviderId::TWITCH,
        SharedSettingsContext {
            settings: Arc::clone(&settings),
            caches: vec![emote_cache],
            recipient: MentionRecipient {
                user_id: "recipient-id".into(),
                login: "maya".into(),
            },
        },
    );

    let submit = |id: &str, author_id: &str, text: &str| {
        let mut msg = message(id, "Viewer");
        msg.author_id = author_id.into();
        msg.text = text.into();
        assert!(matches!(
            ingress.submit(IncomingChatEvent::Message(msg)),
            IngestOutcome::Accepted(None)
        ));
    };

    submit("bare-match", "author-id", "hey Maya!");
    submit("at-match", "author-id", "hello @MAYA");
    submit("own-message", "recipient-id", "talking to @maya");
    submit("emote-only", "author-id", "maya");
    submit("url-only", "author-id", "https://twitch.tv/maya");

    {
        let mut current = settings.lock().unwrap();
        current.mention_match_bare_username = false;
        current.mention_match_case = true;
    }

    submit("bare-after-rule-change", "author-id", "hey maya");
    submit("upper-after-case-change", "author-id", "hey @MAYA");
    submit("exact-after-rule-change", "author-id", "hey @maya");

    let history = engine.history_for(ProviderId::TWITCH, "room");
    let flags: Vec<(&str, bool)> = history
        .iter()
        .map(|entry| {
            let chat = entry.as_chat().unwrap();
            (chat.message_id.as_str(), chat.mentions_current_user)
        })
        .collect();
    assert_eq!(
        flags,
        vec![
            ("bare-match", true),
            ("at-match", true),
            ("own-message", false),
            ("emote-only", false),
            ("url-only", false),
            ("bare-after-rule-change", false),
            ("upper-after-case-change", false),
            ("exact-after-rule-change", true),
        ]
    );

    // Channel live frames and User Card history frames/snapshots both carry the stamped flag.
    let live_channel_flags: Vec<(String, bool)> = channel_feed
        .poll()
        .into_iter()
        .filter_map(|frame| match &frame.event {
            FeedEvent::Message {
                message: ChatTimelineEntry::Chat(chat),
            } => Some((chat.message_id.clone(), chat.mentions_current_user)),
            _ => None,
        })
        .collect();
    let expected_channel_flags: Vec<(String, bool)> = flags
        .iter()
        .map(|(id, flag)| ((*id).to_owned(), *flag))
        .collect();
    assert_eq!(live_channel_flags, expected_channel_flags);

    let user_live_flags: Vec<(String, bool)> = user_feed
        .poll()
        .into_iter()
        .filter_map(|frame| match &frame.event {
            FeedEvent::Message {
                message: ChatTimelineEntry::Chat(chat),
            } => Some((chat.message_id.clone(), chat.mentions_current_user)),
            _ => None,
        })
        .collect();
    assert_eq!(
        user_live_flags,
        vec![
            ("bare-match".into(), true),
            ("at-match".into(), true),
            ("emote-only".into(), false),
            ("url-only".into(), false),
            ("bare-after-rule-change".into(), false),
            ("upper-after-case-change".into(), false),
            ("exact-after-rule-change".into(), true),
        ]
    );

    let user_snapshot = engine
        .subscribe(FeedScope::User {
            scope: UserHistoryScope::Channel {
                channel_id: "room-id".into(),
                channel_login: "room".into(),
            },
            target: UserHistoryTarget {
                user_id: Some("author-id".into()),
                login: "viewer".into(),
            },
        })
        .poll();
    let FeedEvent::Snapshot { messages, .. } = &user_snapshot[0].event else {
        panic!("expected user history snapshot");
    };
    let snapshot_flags: Vec<(String, bool)> = messages
        .iter()
        .map(|entry| {
            let chat = entry.as_chat().unwrap();
            (chat.message_id.clone(), chat.mentions_current_user)
        })
        .collect();
    assert_eq!(snapshot_flags, user_live_flags);
}

#[test]
fn ingress_shares_interned_badges_and_emotes_across_messages_and_users_with_flat_json() {
    let shared_badge = crate::intern::intern_badge(Badge {
        set_id: "subscriber".into(),
        id: "12".into(),
        image_url_1x: "https://static-cdn.jtvnw.net/badges/v1/shared-sub/1".into(),
        image_url_2x: "https://static-cdn.jtvnw.net/badges/v1/shared-sub/2".into(),
        image_url_4x: "https://static-cdn.jtvnw.net/badges/v1/shared-sub/3".into(),
        title: "1-Year Subscriber".into(),
        description: "Subscribed for 12 months".into(),
    });
    let cache = EmoteCache::from_emotes(
        "room-id".into(),
        "7TV".into(),
        vec![crate::emote::Emote {
            id: "01HSHAREDTEST".into(),
            name: "KEKW".into(),
            url: "https://cdn.7tv.app/emote/01HSHAREDTEST/4x.webp".into(),
            provider: "7TV".into(),
            scope: "Channel".into(),
            ..Default::default()
        }],
    );
    let cached_emote = cache.get_emote("KEKW").unwrap();

    let engine = ChatEngine::new(ChatSettings::default());
    let ingress = ChatIngress::new(
        &engine,
        ProviderId::TWITCH,
        FixtureContext {
            caches: vec![cache],
            badge: Some(Arc::clone(&shared_badge)),
            ..Default::default()
        },
    );

    for (id, author_id, author_login) in [("m1", "u1", "alice"), ("m2", "u2", "bob")] {
        let mut incoming = message(id, author_login);
        incoming.author_id = author_id.into();
        incoming.author_login = author_login.into();
        incoming.text = "KEKW hello".into();
        incoming.badges = vec![IncomingBadge {
            set_id: "subscriber".into(),
            id: "12".into(),
            info: "12".into(),
        }];
        assert!(matches!(
            ingress.submit(IncomingChatEvent::Message(incoming)),
            IngestOutcome::Accepted(_)
        ));
    }

    let snapshot = engine.subscribe(FeedScope::Channel("room".into())).poll();
    let FeedEvent::Snapshot { messages, .. } = &snapshot[0].event else {
        panic!("expected snapshot");
    };
    let m1 = messages[0].as_chat().unwrap();
    let m2 = messages[1].as_chat().unwrap();

    // Badges share both Arc<BadgeRef> and Arc<Badge> across messages and UserDirectory.
    assert!(Arc::ptr_eq(&m1.badges[0], &m2.badges[0]));
    assert!(Arc::ptr_eq(&m1.badges[0].badge, &shared_badge));
    let alice = engine
        .cached_user_for(ProviderId::TWITCH, Some("u1"), "alice")
        .unwrap();
    let bob = engine
        .cached_user_for(ProviderId::TWITCH, Some("u2"), "bob")
        .unwrap();
    assert!(Arc::ptr_eq(&alice.badges["room-id"][0], &m1.badges[0]));
    assert!(Arc::ptr_eq(&bob.badges["room-id"][0], &m1.badges[0]));

    // Emote fragments share the exact Arc<Emote> from EmoteCache.
    let crate::message::Fragment::Emote(e1) = &m1.fragments[0] else {
        panic!("expected emote fragment");
    };
    let crate::message::Fragment::Emote(e2) = &m2.fragments[0] else {
        panic!("expected emote fragment");
    };
    assert!(Arc::ptr_eq(&e1.emote, &cached_emote));
    assert!(Arc::ptr_eq(&e1.emote, &e2.emote));

    // JSON wire shape remains flat (identical to owned structs).
    let json = serde_json::to_value(m1).unwrap();
    assert_eq!(json["badges"][0]["set_id"], "subscriber");
    assert_eq!(
        json["badges"][0]["badge"]["image_url_4x"],
        "https://static-cdn.jtvnw.net/badges/v1/shared-sub/3"
    );
    assert_eq!(json["fragments"][0]["Emote"]["emote"]["name"], "KEKW");
    assert_eq!(
        json["fragments"][0]["Emote"]["emote"]["url"],
        "https://cdn.7tv.app/emote/01HSHAREDTEST/4x.webp"
    );
}
