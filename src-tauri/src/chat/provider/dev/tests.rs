use super::driver::{DevChannelContext, DevChannelDriver, NoopDevChannelDriver};
use super::ingress::DevIngressContext;
use super::provider::DevChatProvider;
use super::registry::{default_dev_channels, env_enabled, DevChannelEntry};
use super::traffic::{derive_channel_seed, parse_seed_env, SyntheticTrafficDriver, TrafficProfile};
use super::types::{
    DevBadgeSpec, DevChannelCapabilities, DevChannelDescriptor, DevChannelRole, DevMessageInput,
    DevStreamSpec, DevViewerIdentity,
};
use super::{DEV_BROADCASTER_ID_PREFIX, DEV_CHATTER_ID_PREFIX, DEV_PROVIDER_ID};
use crate::badgemanager::{Badge, BadgeManager, BadgeSet};
use crate::badgepersist::MemoryBadgeMetadataStore;
use crate::chat::moderation::{ModerationAction, ModerationEvent, ModerationUser};
use crate::chat::notices::NoticeAction;
use crate::chat::provider::{twitch::TwitchChatProvider, ChatProvider, ProviderRegistry};
use crate::chat::timeline::{
    ChatTimelineEntry, SystemMessageIcon, SystemMessageInput, SystemMessageSegment,
};
use crate::chat::users::UserProfile;
use crate::chat::{
    ChatEngine, ChatFeedRequest, FeedEvent, FeedScope, ProviderId, UserDirectoryPublishEvent,
};
use crate::chat_send::{ChatSendError, ChatSendErrorKind};
use crate::emote::persist::MemoryEmoteMetadataStore;
use crate::emote::providers::GLOBAL_SCOPE_KEY;
use crate::emote::Emote;
use crate::emotemanager::EmoteManager;
use crate::message::Fragment;
use crate::mock_gen::{EmotePoolConfig, EventWeights, MessageConfig, RosterConfig};
use crate::types::{
    BackgroundChatCollection, ChannelCache, ChannelMessageType, ChatSettings, EmoteSettings,
    NotificationSettings, ProviderSettings,
};
use futures::future::BoxFuture;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tauri::async_runtime::JoinHandle;
use time::OffsetDateTime;

const TEST_NOW: u64 = 1_800_000_000;

fn test_viewer() -> DevViewerIdentity {
    DevViewerIdentity {
        user_id: "viewer-42".into(),
        login: "jerod".into(),
        display_name: "jerod".into(),
        profile_image_url: "https://example.com/jerod.png".into(),
    }
}

fn badge_set(set_id: &str, version_id: &str, url: &str) -> BadgeSet {
    BadgeSet {
        set_id: set_id.into(),
        versions: vec![Arc::new(Badge {
            set_id: set_id.into(),
            id: version_id.into(),
            image_url_1x: url.into(),
            image_url_2x: url.into(),
            image_url_4x: url.into(),
            title: set_id.into(),
            description: set_id.into(),
        })],
    }
}

fn test_emote(name: &str, id: &str) -> Emote {
    Emote {
        id: id.into(),
        name: name.into(),
        provider: "Dev".into(),
        scope: "Channel".into(),
        ..Default::default()
    }
}

fn setup_managers() -> (BadgeManager, EmoteManager) {
    let badge_store = MemoryBadgeMetadataStore::new(TEST_NOW);
    badge_store.insert(
        GLOBAL_SCOPE_KEY,
        vec![
            badge_set("moderator", "1", "https://example.com/mod.png"),
            badge_set("broadcaster", "1", "https://example.com/broadcaster.png"),
        ],
        TEST_NOW,
    );
    let badges = BadgeManager::with_persistence_for_test(badge_store);
    badges.hydrate_global(&ProviderSettings::default());

    let emotes = EmoteManager::with_persistence_for_test(MemoryEmoteMetadataStore::new(TEST_NOW));
    (badges, emotes)
}

fn start_provider_session(
    provider: &DevChatProvider,
    engine: &Arc<ChatEngine>,
    badges: BadgeManager,
    emotes: EmoteManager,
    notices_enabled: Arc<AtomicBool>,
) {
    provider.start_test_session(
        engine,
        test_viewer(),
        move |recipient, active_rooms| {
            DevIngressContext::with_settings_reader(
                Arc::new(|| (NotificationSettings::default(), EmoteSettings::default())),
                badges,
                emotes,
                recipient,
                active_rooms,
            )
        },
        Arc::new(move || notices_enabled.load(Ordering::SeqCst)),
    );
}

fn chat_settings_with_collection(categories: Vec<BackgroundChatCollection>) -> ChatSettings {
    ChatSettings {
        background_collection: categories,
        ..ChatSettings::default()
    }
}

fn noop_dev_channels() -> Vec<DevChannelEntry> {
    let noop: Arc<dyn DevChannelDriver> = Arc::new(NoopDevChannelDriver);
    default_dev_channels()
        .into_iter()
        .map(|mut entry| {
            entry.driver = Arc::clone(&noop);
            entry
        })
        .collect()
}

#[test]
fn env_gating_defaults_enabled_and_honors_false_values() {
    assert!(env_enabled(None));
    assert!(env_enabled(Some("")));
    assert!(env_enabled(Some("1")));
    assert!(env_enabled(Some("true")));
    assert!(env_enabled(Some("TRUE")));
    assert!(env_enabled(Some("yes")));

    assert!(!env_enabled(Some("0")));
    assert!(!env_enabled(Some(" 0 ")));
    assert!(!env_enabled(Some("false")));
    assert!(!env_enabled(Some("  FALSE  ")));
}

#[test]
fn default_registry_exposes_four_channels_with_wide_metadata_spread_and_no_persistence() {
    let entries = default_dev_channels();
    assert_eq!(entries.len(), 4);

    let by_login: HashMap<&str, &DevChannelEntry> = entries
        .iter()
        .map(|entry| (entry.descriptor.login.as_str(), entry))
        .collect();

    let dev_live = by_login["dev_live"];
    assert_eq!(
        dev_live.descriptor.broadcaster_id,
        format!("{DEV_BROADCASTER_ID_PREFIX}1")
    );
    assert!(dev_live.descriptor.is_partner);
    assert_eq!(
        dev_live.descriptor.capabilities.role,
        DevChannelRole::Viewer
    );
    assert!(dev_live.descriptor.capabilities.viewer_badges.is_empty());
    let live_stream = dev_live.descriptor.stream.as_ref().unwrap();
    assert!(live_stream.viewer_count >= 10_000);
    assert!(live_stream.uptime_secs >= 10 * 3600);
    assert_eq!(live_stream.tags.len(), 5);

    let dev_offline = by_login["dev_offline"];
    assert!(!dev_offline.descriptor.is_live());
    assert!(!dev_offline.descriptor.is_partner);
    assert_eq!(
        dev_offline.descriptor.capabilities.role,
        DevChannelRole::Viewer
    );

    let dev_mod = by_login["dev_mod"];
    assert!(dev_mod.descriptor.is_live());
    assert!(!dev_mod.descriptor.is_partner);
    assert_eq!(
        dev_mod.descriptor.capabilities.role,
        DevChannelRole::Moderator
    );
    assert_eq!(
        dev_mod.descriptor.capabilities.viewer_badges,
        vec![DevBadgeSpec::new("moderator", "1")]
    );
    let mod_stream = dev_mod.descriptor.stream.as_ref().unwrap();
    assert_eq!(mod_stream.language, "ja");
    assert!(mod_stream.is_mature);
    assert!((100..1_000).contains(&mod_stream.viewer_count));
    assert!(mod_stream.uptime_secs >= 3600 && mod_stream.uptime_secs < 10 * 3600);

    let dev_broadcaster = by_login["dev_broadcaster"];
    assert!(dev_broadcaster.descriptor.is_live());
    assert!(dev_broadcaster.descriptor.is_partner);
    assert_eq!(
        dev_broadcaster.descriptor.capabilities.role,
        DevChannelRole::Broadcaster
    );
    assert_eq!(
        dev_broadcaster.descriptor.capabilities.viewer_badges,
        vec![DevBadgeSpec::new("broadcaster", "1")]
    );
    let broadcaster_stream = dev_broadcaster.descriptor.stream.as_ref().unwrap();
    assert!(broadcaster_stream.viewer_count < 100);
    assert!(broadcaster_stream.uptime_secs < 3600);

    let provider = DevChatProvider::with_channels(entries);
    let snapshot = provider.directory_snapshot(&HashSet::new(), OffsetDateTime::UNIX_EPOCH);
    assert!(provider.persist_directory(&snapshot).is_none());
    assert!(!provider.persist_history());
    assert!(TwitchChatProvider.persist_history());

    let registry = ProviderRegistry::new(
        Arc::new(TwitchChatProvider),
        [Arc::new(provider) as Arc<dyn ChatProvider>],
    );
    assert_eq!(
        registry.auto_activate_ids(),
        vec![ProviderId::TWITCH, DEV_PROVIDER_ID]
    );

    let live_cache = ChannelCache {
        providers: HashMap::from([
            (ProviderId::TWITCH.as_str().into(), snapshot.clone()),
            (DEV_PROVIDER_ID.as_str().into(), snapshot),
        ]),
    };
    let persisted = registry.persistable_directory(&live_cache);
    assert!(persisted
        .providers
        .contains_key(ProviderId::TWITCH.as_str()));
    assert!(!persisted.providers.contains_key(DEV_PROVIDER_ID.as_str()));
}

struct LifecycleSpyDriver {
    joins: Arc<AtomicUsize>,
    leaves: Arc<Mutex<Vec<String>>>,
    started: Arc<tokio::sync::Notify>,
    dropped: Arc<tokio::sync::Notify>,
}

impl DevChannelDriver for LifecycleSpyDriver {
    fn on_join(&self, _ctx: DevChannelContext) -> Option<JoinHandle<()>> {
        self.joins.fetch_add(1, Ordering::SeqCst);
        let started = Arc::clone(&self.started);
        let dropped = Arc::clone(&self.dropped);
        Some(tauri::async_runtime::spawn(async move {
            struct DropGuard(Arc<tokio::sync::Notify>);
            impl Drop for DropGuard {
                fn drop(&mut self) {
                    self.0.notify_one();
                }
            }
            let _guard = DropGuard(dropped);
            started.notify_one();
            std::future::pending::<()>().await;
        }))
    }

    fn on_leave(&self, broadcaster_id: &str) {
        self.leaves.lock().unwrap().push(broadcaster_id.to_owned());
    }
}

#[tokio::test]
async fn reconcile_and_stop_honor_collection_policies_and_abort_driver_tasks() {
    let joins = Arc::new(AtomicUsize::new(0));
    let leaves = Arc::new(Mutex::new(Vec::new()));
    let started = Arc::new(tokio::sync::Notify::new());
    let dropped = Arc::new(tokio::sync::Notify::new());
    let spy = Arc::new(LifecycleSpyDriver {
        joins: Arc::clone(&joins),
        leaves: Arc::clone(&leaves),
        started: Arc::clone(&started),
        dropped: Arc::clone(&dropped),
    });

    let mut entries = default_dev_channels();
    entries[0].driver = spy;
    let provider = DevChatProvider::with_channels(entries);

    // Live-only policy: live dev channels join in background, offline stays inactive.
    let engine = ChatEngine::new(chat_settings_with_collection(vec![
        BackgroundChatCollection::Live,
    ]));
    let (badges, emotes) = setup_managers();
    start_provider_session(
        &provider,
        &engine,
        badges,
        emotes,
        Arc::new(AtomicBool::new(true)),
    );

    let report = provider.reconcile_once(&engine).unwrap();
    assert_eq!(report.active.len(), 3);
    assert!(report.active.contains("dev_live"));
    assert!(report.active.contains("dev_mod"));
    assert!(report.active.contains("dev_broadcaster"));
    assert!(!report.active.contains("dev_offline"));
    assert_eq!(joins.load(Ordering::SeqCst), 1);
    tokio::time::timeout(std::time::Duration::from_secs(2), started.notified())
        .await
        .expect("spy driver task should start");

    // Switch to Recent-only: background live channels leave, aborting spy task.
    engine.configure(chat_settings_with_collection(vec![
        BackgroundChatCollection::Recent,
    ]));
    let report = provider.reconcile_once(&engine).unwrap();
    assert!(report.active.is_empty());
    assert!(report.left.contains(&"dev_live".to_owned()));
    assert_eq!(leaves.lock().unwrap().as_slice(), &["pepo-dev-1"]);
    tokio::time::timeout(std::time::Duration::from_secs(2), dropped.notified())
        .await
        .expect("spy driver task should abort on leave");

    // Open dev_offline, then close it under Recent policy: it lingers and stays active.
    let req = ChatFeedRequest {
        epoch: engine.feed_context("main").epoch,
        revision: 1,
    };
    assert!(engine.begin_request("main", &req));
    let feed = engine.subscribe_provider(DEV_PROVIDER_ID, FeedScope::Channel("dev_offline".into()));
    assert!(engine.attach_room(DEV_PROVIDER_ID, "main", &req, "dev_offline".into(), feed.id,));
    let report = provider.reconcile_once(&engine).unwrap();
    assert!(report.active.contains("dev_offline"));

    engine.detach("main", &req);
    let report = provider.reconcile_once(&engine).unwrap();
    assert!(
        report.active.contains("dev_offline"),
        "dev_offline should linger under Recent policy"
    );

    // Switch to open-only: lingering dev_offline deactivates immediately.
    engine.configure(chat_settings_with_collection(Vec::new()));
    let report = provider.reconcile_once(&engine).unwrap();
    assert!(report.active.is_empty());

    // Re-enable live so spy joins again, then verify stop_active_session cleans up.
    engine.configure(chat_settings_with_collection(vec![
        BackgroundChatCollection::Live,
    ]));
    let report = provider.reconcile_once(&engine).unwrap();
    assert!(report.active.contains("dev_live"));
    assert_eq!(joins.load(Ordering::SeqCst), 2);
    tokio::time::timeout(std::time::Duration::from_secs(2), started.notified())
        .await
        .expect("spy driver task should restart");

    provider.stop_active_session();
    tokio::time::timeout(std::time::Duration::from_secs(2), dropped.notified())
        .await
        .expect("spy driver task should abort on session stop");
    assert_eq!(leaves.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn default_send_parses_ephemeral_emotes_resolves_role_badges_and_isolates_from_twitch() {
    let provider = DevChatProvider::with_channels(noop_dev_channels());
    let engine = ChatEngine::new(chat_settings_with_collection(vec![
        BackgroundChatCollection::Live,
    ]));
    let (badges, emotes) = setup_managers();
    badges.register_ephemeral_channel(
        DEV_PROVIDER_ID,
        "pepo-dev-3".into(),
        vec![badge_set(
            "dev_custom",
            "1",
            "https://example.com/custom.png",
        )],
    );
    emotes.register_ephemeral_channel(
        DEV_PROVIDER_ID,
        "pepo-dev-3".into(),
        vec![test_emote("PepoDev", "dev-emote-1")],
    );
    start_provider_session(
        &provider,
        &engine,
        badges,
        emotes,
        Arc::new(AtomicBool::new(true)),
    );
    provider.reconcile_once(&engine).unwrap();

    // Send inside dev_mod: gets moderator/1 resolved from global badges + ephemeral emote parsed.
    provider
        .send_for_session(&engine, "pepo-dev-3", "hello PepoDev world", None)
        .await
        .unwrap();

    // Send inside dev_broadcaster: gets broadcaster/1 badge.
    provider
        .send_for_session(&engine, "pepo-dev-4", "broadcaster check", None)
        .await
        .unwrap();

    // Send inside dev_live: viewer has no role badges.
    provider
        .send_for_session(&engine, "pepo-dev-1", "viewer check", None)
        .await
        .unwrap();

    let mod_history = engine.history_for(DEV_PROVIDER_ID, "dev_mod");
    assert_eq!(mod_history.len(), 1);
    let ChatTimelineEntry::Chat(mod_msg) = &mod_history[0] else {
        panic!("expected chat message");
    };
    assert_eq!(mod_msg.badges.len(), 1);
    assert_eq!(mod_msg.badges[0].set_id, "moderator");
    assert_eq!(
        mod_msg.badges[0].badge.image_url_4x,
        "https://example.com/mod.png"
    );
    assert!(mod_msg.fragments.iter().any(|fragment| matches!(
        fragment,
        Fragment::Emote(emote) if emote.emote.name == "PepoDev"
    )));

    let broadcaster_history = engine.history_for(DEV_PROVIDER_ID, "dev_broadcaster");
    let ChatTimelineEntry::Chat(b_msg) = &broadcaster_history[0] else {
        panic!("expected chat message");
    };
    assert_eq!(b_msg.badges.len(), 1);
    assert_eq!(b_msg.badges[0].set_id, "broadcaster");
    assert_eq!(
        b_msg.badges[0].badge.image_url_4x,
        "https://example.com/broadcaster.png"
    );

    let live_history = engine.history_for(DEV_PROVIDER_ID, "dev_live");
    let ChatTimelineEntry::Chat(l_msg) = &live_history[0] else {
        panic!("expected chat message");
    };
    assert!(l_msg.badges.is_empty());

    // Verify full ProviderId isolation against ProviderId::TWITCH.
    assert!(engine.history_for(ProviderId::TWITCH, "dev_mod").is_empty());
    assert!(engine
        .history_for(ProviderId::TWITCH, "dev_live")
        .is_empty());
    assert!(engine
        .cached_user_for(ProviderId::TWITCH, Some("viewer-42"), "jerod")
        .is_none());
    assert!(engine
        .cached_user_for(DEV_PROVIDER_ID, Some("viewer-42"), "jerod")
        .is_some());
}

#[tokio::test]
async fn sink_emits_mentions_moderation_notices_and_system_isolated_to_dev() {
    let provider = DevChatProvider::with_channels(noop_dev_channels());
    let engine = ChatEngine::new(chat_settings_with_collection(vec![
        BackgroundChatCollection::Live,
    ]));
    let (badges, emotes) = setup_managers();
    let notices_enabled = Arc::new(AtomicBool::new(true));
    start_provider_session(
        &provider,
        &engine,
        badges,
        emotes,
        Arc::clone(&notices_enabled),
    );
    provider.reconcile_once(&engine).unwrap();

    let dev_feed =
        engine.subscribe_provider(DEV_PROVIDER_ID, FeedScope::Channel("dev_live".into()));
    let twitch_feed =
        engine.subscribe_provider(ProviderId::TWITCH, FeedScope::Channel("dev_live".into()));
    let _ = dev_feed.poll();
    let _ = twitch_feed.poll();

    let ctx = provider.context_for_login("dev_live").unwrap();

    // 1. Mention message from another chatter records a DEV mention and never leaks to Twitch.
    assert!(ctx.sink.emit_message(DevMessageInput {
        message_id: Some("dev-msg-mention".into()),
        ts: Some("2026-12-24T12:00:00Z".into()),
        chatter_user_id: "chatter-99".into(),
        chatter_user_login: "botfriend".into(),
        chatter_user_name: "BotFriend".into(),
        text: "hey @jerod welcome to dev mode".into(),
        parts: Vec::new(),
        message_type: ChannelMessageType::Text,
        badges: Vec::new(),
        color: "#00FFAA".into(),
    }));
    assert_eq!(engine.mention_notifications_for(DEV_PROVIDER_ID).len(), 1);
    assert!(engine
        .mention_notifications_for(ProviderId::TWITCH)
        .is_empty());

    // 2. Moderation event publishes FeedEvent::Moderation on DEV only.
    assert!(ctx.sink.emit_moderation(ModerationEvent {
        notification_id: "dev-mod-1".into(),
        ts: "2026-12-24T12:00:01Z".into(),
        broadcaster_user_id: "pepo-dev-1".into(),
        broadcaster_user_login: "dev_live".into(),
        broadcaster_user_name: "DevLive".into(),
        action: ModerationAction::MessageDeleted {
            target: ModerationUser {
                user_id: "chatter-99".into(),
                login: "botfriend".into(),
                display_name: "BotFriend".into(),
            },
            message_id: "dev-msg-mention".into(),
        },
    }));
    let frames = dev_feed.poll();
    assert!(frames
        .iter()
        .any(|frame| matches!(frame.event, FeedEvent::Moderation { .. })));
    assert!(twitch_feed.poll().is_empty());

    // 3. Notice respects moderation_notices_enabled and bypasses IRC roster checks.
    assert!(ctx.sink.emit_notice(NoticeAction::ChatCleared));
    notices_enabled.store(false, Ordering::SeqCst);
    assert!(!ctx.sink.emit_notice(NoticeAction::UserBanned {
        user_id: "chatter-99".into(),
        login: "botfriend".into(),
    }));

    // 4. System message inserts into DEV timeline only.
    assert!(ctx
        .sink
        .emit_system(SystemMessageInput {
            message_id: "dev-sys-1".into(),
            ts: "2026-12-24T12:00:02Z".into(),
            segments: vec![SystemMessageSegment::Text {
                text: "Dev system notice".into(),
            }],
            icon: Some(SystemMessageIcon::Info),
        })
        .unwrap());
    assert!(engine
        .history_for(ProviderId::TWITCH, "dev_live")
        .is_empty());
    assert!(engine.history_for(DEV_PROVIDER_ID, "dev_live").len() >= 3);
}

struct RejectingDriver;

impl DevChannelDriver for RejectingDriver {
    fn on_send_message<'a>(
        &'a self,
        _ctx: &'a DevChannelContext,
        _message: String,
    ) -> BoxFuture<'a, Result<(), ChatSendError>> {
        Box::pin(std::future::ready(Err(ChatSendError {
            kind: ChatSendErrorKind::SlowMode,
            message: "Slow mode active".into(),
            details: "synthetic slow mode rejection".into(),
            attempt_id: None,
            retry_after_ms: Some(5000),
        })))
    }

    fn lookup_user<'a>(
        &'a self,
        _ctx: &'a DevChannelContext,
        _user_id: Option<&'a str>,
        login: &'a str,
    ) -> BoxFuture<'a, Result<Option<UserProfile>, String>> {
        let profile = (login == "synthetic_bot").then(|| UserProfile {
            user_id: "dev-bot-1".into(),
            login: "synthetic_bot".into(),
            display_name: "SyntheticBot".into(),
            profile_image_url: None,
        });
        Box::pin(std::future::ready(Ok(profile)))
    }
}

#[tokio::test]
async fn custom_driver_overrides_and_default_user_profile_lookups() {
    let custom_entry = DevChannelEntry {
        descriptor: DevChannelDescriptor {
            broadcaster_id: format!("{DEV_BROADCASTER_ID_PREFIX}99"),
            login: "dev_custom".into(),
            display_name: "DevCustom".into(),
            profile_image_url: "https://example.com/dev-custom.png".into(),
            is_partner: false,
            stream: Some(DevStreamSpec {
                title: "Custom driver room".into(),
                game_id: "1".into(),
                game_name: "Testing".into(),
                language: "en".into(),
                tags: vec!["DevMode".into()],
                viewer_count: 10,
                is_mature: false,
                uptime_secs: 60,
            }),
            capabilities: DevChannelCapabilities::viewer(),
            custom_badges: Vec::new(),
            custom_emotes: Vec::new(),
        },
        driver: Arc::new(RejectingDriver),
    };
    let mut entries = noop_dev_channels();
    entries.push(custom_entry);

    let provider = DevChatProvider::with_channels(entries);
    let engine = ChatEngine::new(chat_settings_with_collection(vec![
        BackgroundChatCollection::Live,
    ]));
    let (badges, emotes) = setup_managers();
    start_provider_session(
        &provider,
        &engine,
        badges,
        emotes,
        Arc::new(AtomicBool::new(true)),
    );
    provider.reconcile_once(&engine).unwrap();

    // Custom driver send rejection surfaces ChatSendError with attempt_id populated.
    let err = provider
        .send_for_session(&engine, "pepo-dev-99", "blocked", None)
        .await
        .unwrap_err();
    assert_eq!(err.kind, ChatSendErrorKind::SlowMode);
    assert_eq!(err.retry_after_ms, Some(5000));
    assert!(err.attempt_id.is_some());

    // Lookup logged-in viewer (with refreshed avatar).
    let viewer = provider
        .lookup_profile(
            Some("viewer-42"),
            "jerod",
            Some("https://example.com/fresh-avatar.png".into()),
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(viewer.user_id, "viewer-42");
    assert_eq!(
        viewer.profile_image_url.as_deref(),
        Some("https://example.com/fresh-avatar.png")
    );

    // Lookup dev broadcaster.
    let broadcaster = provider
        .lookup_profile(Some("pepo-dev-1"), "dev_live", None)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(broadcaster.display_name, "DevLive");

    // Observe a chatter in DEV history, then resolve via UserDirectory.
    let live_ctx = provider.context_for_login("dev_live").unwrap();
    assert!(live_ctx.sink.emit_message(DevMessageInput {
        message_id: Some("dev-msg-chatter".into()),
        ts: Some("2026-12-24T12:05:00Z".into()),
        chatter_user_id: "chatter-7".into(),
        chatter_user_login: "regular_viewer".into(),
        chatter_user_name: "RegularViewer".into(),
        text: "hi".into(),
        parts: Vec::new(),
        message_type: ChannelMessageType::Text,
        badges: Vec::new(),
        color: String::new(),
    }));
    let chatter = provider
        .lookup_profile(Some("chatter-7"), "regular_viewer", None)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(chatter.display_name, "RegularViewer");

    // Lookup custom driver synthetic user.
    let bot = provider
        .lookup_profile(None, "synthetic_bot", None)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(bot.display_name, "SyntheticBot");

    // Unknown user returns Ok(None) without error.
    assert!(provider
        .lookup_profile(None, "nobody_here", None)
        .await
        .unwrap()
        .is_none());

    // Capabilities can_send_messages = false rejects cleanly via default driver.
    let mut muted_entry = DevChannelEntry {
        descriptor: default_dev_channels()[0].descriptor.clone(),
        driver: Arc::new(NoopDevChannelDriver),
    };
    muted_entry.descriptor.capabilities.can_send_messages = false;
    let muted_provider = DevChatProvider::with_channels(vec![muted_entry]);
    let (badges2, emotes2) = setup_managers();
    start_provider_session(
        &muted_provider,
        &engine,
        badges2,
        emotes2,
        Arc::new(AtomicBool::new(true)),
    );
    let err = muted_provider
        .send_for_session(&engine, "pepo-dev-1", "cannot send", None)
        .await
        .unwrap_err();
    assert_eq!(err.kind, ChatSendErrorKind::PermissionDenied);
}

#[test]
fn seed_env_parsing_and_channel_derivation_are_deterministic() {
    assert_eq!(parse_seed_env(None), None);
    assert_eq!(parse_seed_env(Some("")), None);
    assert_eq!(parse_seed_env(Some("   ")), None);
    assert_eq!(parse_seed_env(Some("42")), Some(42));
    assert_eq!(parse_seed_env(Some(" 123456 ")), Some(123_456));
    assert_eq!(parse_seed_env(Some("not-a-number")), None);
    assert_eq!(parse_seed_env(Some("-1")), None);

    let live_a = derive_channel_seed(42, "pepo-dev-1");
    let live_b = derive_channel_seed(42, "pepo-dev-1");
    let mod_seed = derive_channel_seed(42, "pepo-dev-3");
    assert_eq!(live_a, live_b);
    assert_ne!(live_a, mod_seed);
}

async fn wait_until(timeout_ms: u64, mut predicate: impl FnMut() -> bool) -> bool {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(timeout_ms);
    loop {
        if predicate() {
            return true;
        }
        if tokio::time::Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(std::time::Duration::from_millis(15)).await;
    }
}

#[tokio::test]
async fn synthetic_driver_backfills_once_keeps_offline_quiet_and_resolves_chatter_profiles() {
    let mut entries = noop_dev_channels();
    let mut fast_profile = TrafficProfile::dev_live();
    fast_profile.backfill_count = 8;
    fast_profile.live_interval_min_ms = 2_000;
    fast_profile.live_interval_max_ms = 2_500;
    entries[0].driver = Arc::new(SyntheticTrafficDriver::with_seed(fast_profile, 42));

    let provider = DevChatProvider::with_channels(entries);
    let engine = ChatEngine::new(chat_settings_with_collection(vec![
        BackgroundChatCollection::Live,
        BackgroundChatCollection::Offline,
    ]));
    let (badges, emotes) = setup_managers();
    start_provider_session(
        &provider,
        &engine,
        badges,
        emotes,
        Arc::new(AtomicBool::new(true)),
    );
    provider.reconcile_once(&engine).unwrap();

    assert!(
        wait_until(2_000, || engine
            .history_for(DEV_PROVIDER_ID, "dev_live")
            .len()
            >= 8)
        .await,
        "expected immediate backfill messages on dev_live"
    );

    let history = engine.history_for(DEV_PROVIDER_ID, "dev_live");
    assert_eq!(history.len(), 8);
    assert!(engine
        .history_for(DEV_PROVIDER_ID, "dev_offline")
        .is_empty());
    assert!(engine.mention_notifications_for(DEV_PROVIDER_ID).is_empty());

    // Backfill timestamps are monotonically non-decreasing and not in the future.
    let now = jiff::Timestamp::now();
    let mut prev_ts: Option<jiff::Timestamp> = None;
    let mut first_author: Option<(String, String, String)> = None;
    for entry in &history {
        let ChatTimelineEntry::Chat(chat) = entry else {
            panic!("expected chat entry in backfill");
        };
        let ts: jiff::Timestamp = chat.ts.parse().expect("valid RFC3339 timestamp");
        assert!(ts <= now, "backfill timestamp {ts} should not exceed {now}");
        if let Some(prev) = prev_ts {
            assert!(ts >= prev, "backfill timestamps should be ascending");
        }
        prev_ts = Some(ts);
        if first_author.is_none() {
            first_author = Some((
                chat.chatter_user_id.clone(),
                chat.chatter_user_login.clone(),
                chat.chatter_user_name.clone(),
            ));
        }
    }

    // Generated chatters are immediately resolvable via UserDirectory profile lookup.
    let (uid, login, display) = first_author.expect("backfill chatter");
    let resolved = provider
        .lookup_profile(Some(&uid), &login, None)
        .await
        .unwrap()
        .expect("resolved synthetic chatter");
    assert_eq!(resolved.user_id, uid);
    assert_eq!(resolved.display_name, display);

    // Leave and rejoin dev_live: existing history skips re-backfilling.
    engine.configure(chat_settings_with_collection(Vec::new()));
    provider.reconcile_once(&engine).unwrap();
    engine.configure(chat_settings_with_collection(vec![
        BackgroundChatCollection::Live,
    ]));
    provider.reconcile_once(&engine).unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(60)).await;
    assert_eq!(engine.history_for(DEV_PROVIDER_ID, "dev_live").len(), 8);

    provider.stop_active_session();
}

#[tokio::test]
async fn synthetic_driver_pairs_moderation_and_notices_and_respects_notice_setting() {
    let mut entries = noop_dev_channels();
    let mut mod_profile = TrafficProfile::dev_mod();
    mod_profile.backfill_count = 4;
    mod_profile.live_interval_min_ms = 5;
    mod_profile.live_interval_max_ms = 10;
    mod_profile.events = EventWeights {
        chat: 20,
        moderation_delete: 0,
        moderation_clear_user: 0,
        moderation_clear_chat: 0,
        notice_timeout: 40,
        notice_ban: 25,
        notice_clear_chat: 15,
    };
    entries[2].driver = Arc::new(SyntheticTrafficDriver::with_seed(mod_profile.clone(), 99));

    let provider = DevChatProvider::with_channels(entries);
    let engine = ChatEngine::new(chat_settings_with_collection(vec![
        BackgroundChatCollection::Live,
    ]));
    let (badges, emotes) = setup_managers();
    let notices_enabled = Arc::new(AtomicBool::new(true));
    start_provider_session(
        &provider,
        &engine,
        badges,
        emotes,
        Arc::clone(&notices_enabled),
    );
    let dev_feed = engine.subscribe_provider(DEV_PROVIDER_ID, FeedScope::Channel("dev_mod".into()));
    let _ = dev_feed.poll();

    provider.reconcile_once(&engine).unwrap();

    let mut saw_paired_mod = false;
    let mut saw_system_notice = false;
    assert!(
        wait_until(2_000, || {
            for frame in dev_feed.poll() {
                match &frame.event {
                    FeedEvent::Moderation { event }
                        if matches!(
                            event.action,
                            ModerationAction::UserMessagesCleared { .. }
                                | ModerationAction::ChatCleared
                        ) =>
                    {
                        saw_paired_mod = true;
                    }
                    FeedEvent::Message {
                        message: ChatTimelineEntry::System(_),
                    } => {
                        saw_system_notice = true;
                    }
                    _ => {}
                }
            }
            saw_paired_mod && saw_system_notice
        })
        .await,
        "expected paired ModerationEvent + System notice on dev_mod"
    );

    // Disable notices: paired ModerationEvent continues while new system notices stop.
    notices_enabled.store(false, Ordering::SeqCst);
    tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    let _ = dev_feed.poll();

    let mut saw_mod_while_disabled = false;
    let mut saw_notice_while_disabled = false;
    assert!(
        wait_until(2_000, || {
            for frame in dev_feed.poll() {
                match frame.event {
                    FeedEvent::Moderation { .. } => saw_mod_while_disabled = true,
                    FeedEvent::Message {
                        message: ChatTimelineEntry::System(_),
                    } => saw_notice_while_disabled = true,
                    _ => {}
                }
            }
            saw_mod_while_disabled
        })
        .await,
        "expected ModerationEvent to still emit when moderation_notices_enabled is false"
    );
    assert!(!saw_notice_while_disabled);

    provider.stop_active_session();
}

#[tokio::test]
async fn synthetic_driver_pulls_sorted_alphanumeric_emotes_and_parses_into_fragments() {
    let mut entries = noop_dev_channels();
    let mut emote_profile = TrafficProfile::dev_live();
    emote_profile.backfill_count = 6;
    emote_profile.live_interval_min_ms = 2_000;
    emote_profile.live_interval_max_ms = 2_500;
    emote_profile.messages = MessageConfig {
        emote_chance: 1.0,
        ..MessageConfig::default()
    };
    entries[0].driver = Arc::new(SyntheticTrafficDriver::with_seed(emote_profile, 555));

    let provider = DevChatProvider::with_channels(entries);
    let engine = ChatEngine::new(chat_settings_with_collection(vec![
        BackgroundChatCollection::Live,
    ]));
    let (badges, emotes) = setup_managers();
    emotes.register_ephemeral_channel(
        DEV_PROVIDER_ID,
        "pepo-dev-1".into(),
        vec![
            test_emote("ZetaEmote", "e-1"),
            test_emote("AlphaEmote", "e-2"),
            test_emote("not-valid!", "e-3"),
            test_emote(":)", "e-4"),
        ],
    );
    start_provider_session(
        &provider,
        &engine,
        badges,
        emotes,
        Arc::new(AtomicBool::new(true)),
    );

    let ctx = provider.context_for_login("dev_live").unwrap();
    assert_eq!(
        ctx.sink.available_emote_names(),
        vec!["AlphaEmote".to_owned(), "ZetaEmote".to_owned()]
    );

    // Ensure EmotePoolConfig::CustomWithFallback uses the returned list.
    assert_eq!(
        EmotePoolConfig::CustomWithFallback(ctx.sink.available_emote_names()).resolve(),
        vec!["AlphaEmote".to_owned(), "ZetaEmote".to_owned()]
    );

    provider.reconcile_once(&engine).unwrap();
    assert!(
        wait_until(2_000, || engine
            .history_for(DEV_PROVIDER_ID, "dev_live")
            .len()
            >= 6)
        .await
    );

    let history = engine.history_for(DEV_PROVIDER_ID, "dev_live");
    assert!(history.iter().any(|entry| matches!(
        entry,
        ChatTimelineEntry::Chat(msg)
            if msg.fragments.iter().any(|fragment| matches!(
                fragment,
                Fragment::Emote(emote)
                    if emote.emote.name == "AlphaEmote" || emote.emote.name == "ZetaEmote"
            ))
    )));

    provider.stop_active_session();
}

#[tokio::test]
async fn concurrent_dev_channels_share_immutable_chatter_identities_without_mutations() {
    let mut entries = noop_dev_channels();
    for (idx, seed) in [(0usize, 11u64), (2, 22), (3, 33)] {
        let mut profile = match idx {
            0 => TrafficProfile::dev_live(),
            2 => TrafficProfile::dev_mod(),
            _ => TrafficProfile::dev_broadcaster(),
        };
        profile.backfill_count = 10;
        profile.live_interval_min_ms = 5;
        profile.live_interval_max_ms = 12;
        profile.roster.shared_pool_reuse_chance = 0.65;
        entries[idx].driver = Arc::new(SyntheticTrafficDriver::with_seed(profile, seed));
    }

    let published = Arc::new(Mutex::new(Vec::<UserDirectoryPublishEvent>::new()));
    let publish_sink = Arc::clone(&published);
    let engine = ChatEngine::with_user_publisher(
        chat_settings_with_collection(vec![BackgroundChatCollection::Live]),
        Some(Arc::new(move |event| {
            publish_sink.lock().unwrap().push(event);
            Default::default()
        })),
    );
    let provider = DevChatProvider::with_channels(entries);
    let (badges, emotes) = setup_managers();
    start_provider_session(
        &provider,
        &engine,
        badges,
        emotes,
        Arc::new(AtomicBool::new(true)),
    );
    provider.reconcile_once(&engine).unwrap();

    assert!(
        wait_until(3_000, || {
            engine.history_for(DEV_PROVIDER_ID, "dev_live").len() >= 25
                && engine.history_for(DEV_PROVIDER_ID, "dev_mod").len() >= 25
                && engine.history_for(DEV_PROVIDER_ID, "dev_broadcaster").len() >= 25
        })
        .await,
        "expected concurrent traffic across all three live dev channels"
    );

    provider.stop_active_session();
    engine.flush_users();

    let mut id_to_identity: HashMap<String, (String, String, String)> = HashMap::new();
    let mut login_to_id: HashMap<String, String> = HashMap::new();
    let mut channels_by_user: HashMap<String, HashSet<&'static str>> = HashMap::new();
    let reserved_logins = [
        "jerod",
        "dev_live",
        "dev_offline",
        "dev_mod",
        "dev_broadcaster",
    ];

    for channel in ["dev_live", "dev_mod", "dev_broadcaster"] {
        for entry in engine.history_for(DEV_PROVIDER_ID, channel) {
            let ChatTimelineEntry::Chat(msg) = entry else {
                continue;
            };
            assert!(
                msg.chatter_user_id.starts_with(DEV_CHATTER_ID_PREFIX),
                "unexpected synthetic chatter id {:?}",
                msg.chatter_user_id
            );
            assert_ne!(msg.chatter_user_id, "viewer-42");
            assert!(
                !reserved_logins.contains(&msg.chatter_user_login.as_str()),
                "synthetic chatter collided with reserved login {:?}",
                msg.chatter_user_login
            );

            let identity = (
                msg.chatter_user_login.clone(),
                msg.chatter_user_name.clone(),
                msg.color.clone(),
            );
            if let Some(prev) = id_to_identity.insert(msg.chatter_user_id.clone(), identity.clone())
            {
                assert_eq!(
                    prev, identity,
                    "chatter {} identity mutated across messages",
                    msg.chatter_user_id
                );
            }
            if let Some(prev_id) =
                login_to_id.insert(msg.chatter_user_login.clone(), msg.chatter_user_id.clone())
            {
                assert_eq!(
                    prev_id, msg.chatter_user_id,
                    "login {} claimed by two user_ids ({} vs {})",
                    msg.chatter_user_login, prev_id, msg.chatter_user_id
                );
            }
            channels_by_user
                .entry(msg.chatter_user_id.clone())
                .or_default()
                .insert(channel);
        }
    }

    assert!(
        channels_by_user.values().any(|rooms| rooms.len() >= 2),
        "expected at least one shared chatter to appear across multiple dev channels"
    );

    // Zero login-takeover removals in UserDirectory across the entire concurrent run.
    for event in published.lock().unwrap().iter() {
        if let UserDirectoryPublishEvent::Delta(changes) = event {
            assert!(
                changes.removed.is_empty(),
                "unexpected UserDirectory removal (login collision): {:?}",
                changes.removed
            );
        }
    }

    // Verify synced UserDirectory entries still match every chatter's immutable login & color.
    let keys: Vec<String> = id_to_identity
        .keys()
        .map(|id| format!("{}:{id}", DEV_PROVIDER_ID.as_str()))
        .collect();
    let key_refs: Vec<&str> = keys.iter().map(String::as_str).collect();
    let synced = engine.synced_users_many(&key_refs);
    for (uid, (login, _display, color)) in &id_to_identity {
        let state = synced
            .get(&format!("{}:{uid}", DEV_PROVIDER_ID.as_str()))
            .expect("synthetic chatter missing from UserDirectory");
        assert_eq!(&state.login, login);
        assert_eq!(state.color.as_deref(), Some(color.as_str()));
    }
}

#[tokio::test]
async fn synthetic_driver_persists_roster_across_leave_and_rejoin_and_resets_on_session_stop() {
    let mut entries = noop_dev_channels();
    let mut profile = TrafficProfile::dev_live();
    profile.backfill_count = 6;
    profile.live_interval_min_ms = 10;
    profile.live_interval_max_ms = 15;
    profile.roster = RosterConfig {
        initial_size: 5,
        max_size: 5,
        new_chatter_chance: 0.0,
        recent_message_capacity: 32,
        regular_bias: 0.5,
        shared_pool_reuse_chance: 0.0,
    };
    profile.events = EventWeights {
        chat: 1000,
        moderation_delete: 0,
        moderation_clear_user: 0,
        moderation_clear_chat: 0,
        notice_timeout: 0,
        notice_ban: 0,
        notice_clear_chat: 0,
    };
    entries[0].driver = Arc::new(SyntheticTrafficDriver::with_seed(profile, 777));

    let provider = DevChatProvider::with_channels(entries);
    let engine = ChatEngine::new(chat_settings_with_collection(vec![
        BackgroundChatCollection::Live,
    ]));
    let (badges, emotes) = setup_managers();
    start_provider_session(
        &provider,
        &engine,
        badges,
        emotes,
        Arc::new(AtomicBool::new(true)),
    );
    provider.reconcile_once(&engine).unwrap();

    assert!(
        wait_until(2_000, || engine
            .history_for(DEV_PROVIDER_ID, "dev_live")
            .len()
            >= 12)
        .await
    );

    // Leave and immediately rejoin within the same dev session.
    engine.configure(chat_settings_with_collection(Vec::new()));
    provider.reconcile_once(&engine).unwrap();
    let before_rejoin = engine.history_for(DEV_PROVIDER_ID, "dev_live");
    let count_before_rejoin = before_rejoin.len();

    let mut initial_identities: HashMap<String, (String, String, String)> = HashMap::new();
    for entry in &before_rejoin {
        if let ChatTimelineEntry::Chat(msg) = entry {
            initial_identities.insert(
                msg.chatter_user_id.clone(),
                (
                    msg.chatter_user_login.clone(),
                    msg.chatter_user_name.clone(),
                    msg.color.clone(),
                ),
            );
        }
    }
    assert!(initial_identities.len() <= 5);

    engine.configure(chat_settings_with_collection(vec![
        BackgroundChatCollection::Live,
    ]));
    provider.reconcile_once(&engine).unwrap();

    assert!(
        wait_until(2_000, || {
            engine.history_for(DEV_PROVIDER_ID, "dev_live").len() >= count_before_rejoin + 8
        })
        .await,
        "expected live messages to resume after rejoin"
    );

    let after_rejoin = engine.history_for(DEV_PROVIDER_ID, "dev_live");
    let mut all_ids_after_rejoin = HashSet::new();
    for entry in &after_rejoin {
        if let ChatTimelineEntry::Chat(msg) = entry {
            all_ids_after_rejoin.insert(msg.chatter_user_id.clone());
            if let Some(prev) = initial_identities.get(&msg.chatter_user_id) {
                assert_eq!(
                    prev,
                    &(
                        msg.chatter_user_login.clone(),
                        msg.chatter_user_name.clone(),
                        msg.color.clone(),
                    ),
                    "chatter {} identity mutated after leave/rejoin",
                    msg.chatter_user_id
                );
            }
        }
    }
    // Because max_size == initial_size == 5 and the roster persisted, total unique chatters stays <= 5.
    assert!(
        all_ids_after_rejoin.len() <= 5,
        "expected persisted 5-chatter roster across rejoin, saw {} distinct users",
        all_ids_after_rejoin.len()
    );

    // Stopping the session resets driver state so a fresh session backfills cleanly with a fresh pool.
    provider.stop_active_session();
    let fresh_engine = ChatEngine::new(chat_settings_with_collection(vec![
        BackgroundChatCollection::Live,
    ]));
    let (badges2, emotes2) = setup_managers();
    start_provider_session(
        &provider,
        &fresh_engine,
        badges2,
        emotes2,
        Arc::new(AtomicBool::new(true)),
    );
    provider.reconcile_once(&fresh_engine).unwrap();

    assert!(
        wait_until(2_000, || fresh_engine
            .history_for(DEV_PROVIDER_ID, "dev_live")
            .len()
            >= 6)
        .await,
        "expected fresh session to backfill dev_live after session stop"
    );
    provider.stop_active_session();
}

#[test]
fn dev_provider_registers_static_moderation_capabilities_for_role_channels() {
    use crate::chat::moderation::{
        ChannelModerationRole, DetailedModerationAuthState, ModerationRoleSource,
    };

    let provider = DevChatProvider::with_channels(default_dev_channels());
    let engine = ChatEngine::new(ChatSettings::default());
    let (badges, emotes) = setup_managers();
    start_provider_session(
        &provider,
        &engine,
        badges,
        emotes,
        Arc::new(AtomicBool::new(true)),
    );

    let live = engine
        .channel_moderation_capabilities(DEV_PROVIDER_ID, &format!("{DEV_BROADCASTER_ID_PREFIX}1"));
    assert_eq!(live.role, ChannelModerationRole::Viewer);
    assert_eq!(live.role_source, ModerationRoleSource::ProviderStatic);
    assert!(!live.can_delete_messages);
    assert!(!live.can_ban_and_timeout);
    assert!(!live.can_manage_chat_settings);
    assert!(!live.can_subscribe_detailed_moderation);
    assert_eq!(
        live.detailed_ingestion,
        DetailedModerationAuthState::IneligibleRole
    );

    let offline = engine
        .channel_moderation_capabilities(DEV_PROVIDER_ID, &format!("{DEV_BROADCASTER_ID_PREFIX}2"));
    assert_eq!(offline.role, ChannelModerationRole::Viewer);
    assert!(!offline.can_delete_messages);

    let mod_room = engine
        .channel_moderation_capabilities(DEV_PROVIDER_ID, &format!("{DEV_BROADCASTER_ID_PREFIX}3"));
    assert_eq!(mod_room.role, ChannelModerationRole::Moderator);
    assert_eq!(mod_room.role_source, ModerationRoleSource::ProviderStatic);
    assert!(mod_room.can_delete_messages);
    assert!(mod_room.can_ban_and_timeout);
    assert!(mod_room.can_manage_chat_settings);
    assert!(mod_room.can_subscribe_detailed_moderation);
    assert_eq!(
        mod_room.detailed_ingestion,
        DetailedModerationAuthState::Eligible
    );

    let broadcaster_room = engine
        .channel_moderation_capabilities(DEV_PROVIDER_ID, &format!("{DEV_BROADCASTER_ID_PREFIX}4"));
    assert_eq!(broadcaster_room.role, ChannelModerationRole::Broadcaster);
    assert!(broadcaster_room.can_delete_messages);
    assert!(broadcaster_room.can_ban_and_timeout);
    assert!(broadcaster_room.can_manage_chat_settings);
    assert!(broadcaster_room.can_subscribe_detailed_moderation);
    assert_eq!(
        broadcaster_room.detailed_ingestion,
        DetailedModerationAuthState::Eligible
    );

    provider.stop_active_session();
}
