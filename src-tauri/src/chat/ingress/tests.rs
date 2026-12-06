use super::*;
use crate::chat::moderation::ModerationAction;
use crate::chat::notices::NoticeAction;
use crate::chat::store::{UserHistoryScope, UserHistoryTarget};
use crate::chat::timeline::ChatTimelineEntry;
use crate::chat::users::UserDirectoryUpdate;
use crate::chat::{ChatFeedRequest, FeedEvent, FeedFrame, FeedScope, FEED_CAPACITY};
use crate::emote::cache::{EmoteCache, MultiCache};
use crate::types::MentionAlertMode;

pub(crate) struct FixtureContext {
    pub caches: Vec<EmoteCache>,
    pub badge: Option<Badge>,
    pub recipient: Option<MentionRecipient>,
    pub joined: bool,
}

impl Default for FixtureContext {
    fn default() -> Self {
        Self {
            caches: Vec::new(),
            badge: None,
            recipient: None,
            joined: true,
        }
    }
}

impl IngressContext for FixtureContext {
    fn settings(&self) -> (ChatSettings, EmoteSettings) {
        (ChatSettings::default(), EmoteSettings::default())
    }

    fn emote_cache(
        &self,
        _: &ChatRoomInfo,
        _: &[MessagePart],
        _: &EmoteSettings,
    ) -> Box<dyn EmoteCacheTrait> {
        Box::new(MultiCache::new(self.caches.clone()))
    }

    fn resolve_badge(&self, _: &ChatRoomInfo, _: &IncomingBadge) -> Option<Badge> {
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
    let engine = ChatEngine::new(ChatSettings {
        desktop_mention_notifications: true,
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
            matches!(&snapshot[0].event, FeedEvent::Snapshot { messages }
            if messages.len() == 1 && messages[0].as_chat().unwrap().chatter_user_name == name)
        );
        assert!(
            matches!(&snapshot[0].users, Some(UserDirectoryUpdate::Snapshot { users })
            if users.iter().any(|user| user.user_id == "author-id" && user.display_name == name))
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
    let FeedEvent::Reset { messages } = &frames[0].event else {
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
    assert!(
        matches!(&frame.users, Some(UserDirectoryUpdate::Delta { upserts, .. })
        if upserts.iter().any(|user| user.user_id == "author-id" && user.display_name == name))
    );
}
