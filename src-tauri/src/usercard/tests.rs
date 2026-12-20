use super::*;

#[cfg(target_os = "windows")]
mod native;

fn target(id: Option<&str>, login: &str, channel: &str) -> UserCardTarget {
    UserCardTarget {
        provider: "twitch".into(),
        user_id: id.map(str::to_owned),
        login: login.into(),
        display_name: login.into(),
        channel_id: channel.into(),
        channel_login: channel.into(),
        anchor: CardAnchor::default(),
    }
}

fn insert(registry: &mut Registry, label: &str, target: UserCardTarget, activation: u64) {
    let (ready_signal, _) = watch::channel(false);
    registry.cards.insert(
        label.into(),
        Card {
            provider: Arc::new(crate::chat::provider::twitch::TwitchChatProvider),
            state: UserCardState {
                provider: target.provider.clone(),
                user_id: target.user_id.clone(),
                login: target.login.clone(),
                display_name: target.display_name.clone(),
                color: None,
                profile_image_url: None,
                profile_url: None,
                badges: None,
                channel_id: target.channel_id.clone(),
                channel_login: target.channel_login.clone(),
                profile_status: ProfileStatus::Loading,
                error: None,
                pinned: false,
                chrome: UserCardChrome::Compact,
                native_frame: cfg!(target_os = "macos"),
                revision: 0,
            },
            target,
            activation,
            armed: false,
            native_ready: false,
            ready_signal,
            shown: false,
            manual_resized: false,
            expected_inner_size: None,
            initial_placement: None,
            request: 0,
            tasks: Vec::new(),
        },
    );
}

#[test]
fn native_title_preserves_display_name_and_falls_back_to_login() {
    assert_eq!(
        user_card_title("MayaPlays", "maya", "speedruns"),
        "MayaPlays #speedruns"
    );
    assert_eq!(user_card_title("마야", "maya", "art"), "마야 #art");
    assert_eq!(user_card_title("", "maya", "speedruns"), "maya #speedruns");
}

#[test]
fn deduplicates_known_and_unresolved_references_without_conflating_login_owners() {
    let mut registry = Registry::default();
    insert(&mut registry, "one", target(None, "maya", "a"), 1);
    assert_eq!(
        registry
            .find(ProviderId::TWITCH, &target(Some("1"), "MAYA", "b"))
            .as_deref(),
        Some("one")
    );
    registry.resolve("one", "1", "maya");
    assert_eq!(
        registry
            .find(ProviderId::TWITCH, &target(Some("1"), "renamed", "b"))
            .as_deref(),
        Some("one")
    );
    assert!(registry
        .find(ProviderId::TWITCH, &target(Some("2"), "maya", "b"))
        .is_none());
}

#[test]
fn matching_users_in_different_providers_keep_separate_cards() {
    let mut registry = Registry::default();
    insert(
        &mut registry,
        "twitch-card",
        target(Some("1"), "maya", "room"),
        1,
    );
    insert(
        &mut registry,
        "fixture-card",
        target(None, "maya", "room"),
        2,
    );
    let card = registry.cards.get_mut("fixture-card").unwrap();
    card.provider = Arc::new(crate::chat::provider::FixtureProvider);
    let fixture = card.provider.id();

    assert_eq!(
        registry
            .find(fixture, &target(None, "maya", "room"))
            .as_deref(),
        Some("fixture-card")
    );
    assert_eq!(
        registry.resolve("fixture-card", "1", "maya").as_deref(),
        Some("fixture-card")
    );
    assert_eq!(
        registry
            .find(ProviderId::TWITCH, &target(Some("1"), "maya", "room"))
            .as_deref(),
        Some("twitch-card")
    );
    assert_eq!(registry.cards.len(), 2);
}

#[test]
fn blur_policy_is_armed_by_focus_and_respects_pin_and_current_setting() {
    let mut registry = Registry::default();
    insert(&mut registry, "one", target(Some("1"), "maya", "a"), 1);
    assert!(!registry.focus("one", false, false, true));
    assert!(!registry.focus("one", true, false, true));
    assert!(registry.focus("one", false, false, true));
    registry.cards.get_mut("one").unwrap().state.pinned = true;
    assert!(!registry.focus("one", false, false, true));
    registry.cards.get_mut("one").unwrap().state.pinned = false;
    assert!(!registry.focus("one", false, false, false));
}

#[test]
fn webview_blur_while_native_window_is_active_keeps_card_open() {
    for chrome in [UserCardChrome::Compact, UserCardChrome::Native] {
        let mut registry = Registry::default();
        insert(&mut registry, "one", target(Some("1"), "maya", "a"), 1);
        registry.cards.get_mut("one").unwrap().state.chrome = chrome;
        assert!(!registry.focus("one", true, true, true));
        assert!(!registry.focus("one", false, true, true));
        assert!(!registry.focus("one", true, true, true));
        assert!(registry.focus("one", false, false, true));
    }
}

#[test]
fn initial_height_fits_content_and_monitor_after_native_frame_is_removed() {
    assert_eq!(fit_height(172.2, Some(800.0)).unwrap(), 173.0);
    assert_eq!(fit_height(80.0, Some(800.0)).unwrap(), MIN_CARD_HEIGHT);
    assert_eq!(fit_height(1500.0, Some(740.0)).unwrap(), 740.0);
    assert_eq!(fit_height(240.0, None).unwrap(), 240.0);
    for height in [f64::NAN, f64::INFINITY, -1.0, 0.0] {
        assert!(fit_height(height, None).is_err());
    }
}

#[test]
fn lookup_alias_merge_keeps_latest_channel_and_pin() {
    let mut registry = Registry::default();
    insert(&mut registry, "known", target(Some("1"), "old", "a"), 1);
    insert(&mut registry, "lookup", target(None, "maya", "b"), 2);
    registry.cards.get_mut("lookup").unwrap().state.pinned = true;
    assert_eq!(
        registry.resolve("lookup", "1", "maya").as_deref(),
        Some("known")
    );
    assert_eq!(registry.cards.len(), 1);
    assert_eq!(registry.cards["known"].target.channel_id, "b");
    assert!(registry.cards["known"].state.pinned);
}

#[test]
fn placement_clamps_to_negative_monitor_origins_and_small_work_areas() {
    assert_eq!(
        fit_position(-2200.0, 1200.0, 360.0, 240.0, (-1920.0, 0.0, 0.0, 1040.0)),
        (-1920, 800)
    );
    assert_eq!(
        fit_position(500.0, 500.0, 360.0, 240.0, (0.0, 0.0, 300.0, 200.0)),
        (0, 0)
    );
}

#[test]
fn auto_height_caps_at_default_maximum_and_respects_smaller_monitors() {
    assert_eq!(fit_auto_height(172.2, Some(800.0)).unwrap(), 173.0);
    assert_eq!(fit_auto_height(80.0, Some(800.0)).unwrap(), MIN_CARD_HEIGHT);
    assert_eq!(
        fit_auto_height(900.0, Some(800.0)).unwrap(),
        DEFAULT_MAX_AUTO_HEIGHT
    );
    assert_eq!(fit_auto_height(900.0, Some(300.0)).unwrap(), 300.0);
    assert_eq!(
        fit_auto_height(900.0, None).unwrap(),
        DEFAULT_MAX_AUTO_HEIGHT
    );
    for height in [f64::NAN, f64::INFINITY, -1.0, 0.0] {
        assert!(fit_auto_height(height, None).is_err());
    }
}

#[test]
fn manual_resize_detection_ignores_pre_show_and_hidpi_programmatic_tolerance() {
    let mut registry = Registry::default();
    insert(&mut registry, "one", target(Some("1"), "maya", "a"), 1);
    assert!(!registry.resized("one", (720, 480)));
    assert!(!registry.cards["one"].manual_resized);

    {
        let card = registry.cards.get_mut("one").unwrap();
        card.shown = true;
        card.expected_inner_size = Some(tauri::PhysicalSize::new(720, 360));
    }
    assert!(!registry.resized("one", (721, 359)));
    assert!(!registry.cards["one"].manual_resized);
    assert!(registry.resized("one", (720, 500)));
    assert!(registry.cards["one"].manual_resized);
}

#[test]
fn standby_lifecycle_claims_matching_ready_window_and_invalidates_stale_builds() {
    let mut registry = Registry::default();
    let gen = registry.begin_standby_schedule().unwrap();
    assert!(registry.begin_standby_schedule().is_none());

    assert!(registry.begin_standby_build(gen, "user-card-standby".into(), UserCardChrome::Compact));
    assert!(registry.is_standby("user-card-standby"));
    // Unready standby is not claimed and is ignored by active card queries/events.
    assert_eq!(
        registry.claim_standby(UserCardChrome::Compact),
        StandbyClaim::None
    );
    assert!(registry
        .find(ProviderId::TWITCH, &target(Some("1"), "maya", "room"))
        .is_none());
    assert!(!registry.focus("user-card-standby", false, false, true));
    assert!(!registry.resized("user-card-standby", (400, 400)));

    assert!(registry.finish_standby_build(gen, "user-card-standby"));
    assert_eq!(
        registry.claim_standby(UserCardChrome::Compact),
        StandbyClaim::Ready("user-card-standby".into())
    );
    assert!(!registry.is_standby("user-card-standby"));

    // Chrome mismatch discards the stale standby.
    let gen2 = registry.begin_standby_schedule().unwrap();
    assert!(registry.begin_standby_build(gen2, "user-card-2".into(), UserCardChrome::Compact));
    assert!(registry.finish_standby_build(gen2, "user-card-2"));
    assert_eq!(
        registry.claim_standby(UserCardChrome::Native),
        StandbyClaim::Mismatch("user-card-2".into())
    );
    assert!(!registry.is_standby("user-card-2"));

    // Invalidating during an in-flight build rejects completion.
    let gen3 = registry.begin_standby_schedule().unwrap();
    assert!(registry.begin_standby_build(gen3, "user-card-3".into(), UserCardChrome::Native));
    assert_eq!(
        registry.invalidate_standby().as_deref(),
        Some("user-card-3")
    );
    assert!(!registry.finish_standby_build(gen3, "user-card-3"));

    // Chrome settings change invalidates a mismatched standby and requests rescheduling.
    let gen4 = registry.begin_standby_schedule().unwrap();
    assert!(registry.begin_standby_build(gen4, "user-card-4".into(), UserCardChrome::Compact));
    assert!(registry.finish_standby_build(gen4, "user-card-4"));
    assert_eq!(
        registry.invalidate_standby_for_chrome(UserCardChrome::Compact),
        (None, false)
    );
    assert_eq!(
        registry.invalidate_standby_for_chrome(UserCardChrome::Native),
        (Some("user-card-4".into()), true)
    );
}

#[test]
fn apply_cached_user_populates_channel_scoped_metadata_and_detects_changes() {
    let provider = crate::chat::provider::twitch::TwitchChatProvider;
    let mut state = UserCardState {
        provider: "twitch".into(),
        user_id: None,
        login: "maya".into(),
        display_name: "maya".into(),
        color: None,
        profile_image_url: None,
        profile_url: None,
        badges: None,
        channel_id: "room-a".into(),
        channel_login: "rooma".into(),
        profile_status: ProfileStatus::Loading,
        error: None,
        pinned: false,
        chrome: UserCardChrome::Compact,
        native_frame: false,
        revision: 0,
    };
    let badge = Arc::new(BadgeRef {
        set_id: "moderator".into(),
        id: "1".into(),
        info: String::new(),
        badge: Default::default(),
    });
    let mut badges = HashMap::new();
    badges.insert("room-a".into(), vec![badge.clone()]);
    let cached = UserState {
        user_id: "42".into(),
        login: "maya".into(),
        display_name: "마야".into(),
        color: Some("#9146ff".into()),
        profile_image_url: Some("https://example.com/maya.png".into()),
        profile_url: None,
        badges,
    };

    assert!(apply_cached_user(&mut state, &provider, &cached, "room-a"));
    assert_eq!(state.user_id.as_deref(), Some("42"));
    assert_eq!(state.display_name, "마야");
    assert_eq!(state.color.as_deref(), Some("#9146ff"));
    assert_eq!(
        state.profile_image_url.as_deref(),
        Some("https://example.com/maya.png")
    );
    assert_eq!(
        state.profile_url.as_deref(),
        Some("https://www.twitch.tv/maya")
    );
    assert_eq!(state.badges.as_deref(), Some(&[badge][..]));
    // Identical repeat is a no-op.
    assert!(!apply_cached_user(&mut state, &provider, &cached, "room-a"));
    // Switching channel clears badges when unobserved in the new channel.
    assert!(apply_cached_user(&mut state, &provider, &cached, "room-b"));
    assert!(state.badges.is_none());
}

#[cfg(feature = "memory-diagnostics")]
#[test]
fn user_card_runtime_diagnostics_tracks_cards_standby_and_badges() {
    let runtime = UserCardRuntime::default();
    {
        let mut registry = runtime.registry.lock().unwrap();
        insert(
            &mut registry,
            "user-card-1",
            target(Some("1"), "alice", "room-a"),
            1,
        );
        let card = registry.cards.get_mut("user-card-1").unwrap();
        card.shown = true;
        card.state.pinned = true;
        card.state.badges = Some(vec![Arc::new(BadgeRef {
            set_id: "moderator".into(),
            id: "1".into(),
            info: String::new(),
            badge: Default::default(),
        })]);
        let gen = registry.begin_standby_schedule().unwrap();
        assert!(registry.begin_standby_build(gen, "user-card-2".into(), UserCardChrome::Compact));
        assert!(registry.finish_standby_build(gen, "user-card-2"));
    }

    let stats = runtime.diagnostics();
    assert_eq!(stats.tracked, 1);
    assert_eq!(stats.shown, 1);
    assert_eq!(stats.pinned, 1);
    assert!(stats.standby);
    assert!(stats.standby_ready);
    assert_eq!(stats.flights, 0);
    assert_eq!(stats.badge_refs, 1);
    assert_eq!(stats.badge_bytes, std::mem::size_of::<Arc<BadgeRef>>());
}

#[test]
fn pinned_channels_tracks_open_cards_and_ignores_standby_window() {
    let runtime = UserCardRuntime::default();
    {
        let mut registry = runtime.registry.lock().unwrap();
        insert(
            &mut registry,
            "user-card-1",
            target(Some("1"), "alice", "RoomA"),
            1,
        );
        let gen = registry.begin_standby_schedule().unwrap();
        assert!(registry.begin_standby_build(
            gen,
            "user-card-standby".into(),
            UserCardChrome::Compact
        ));
        assert!(registry.finish_standby_build(gen, "user-card-standby"));
    }

    let pinned = runtime.pinned_channels();
    let (ids, logins) = pinned.get(&ProviderId::TWITCH).unwrap();
    assert!(ids.contains("RoomA"));
    assert!(logins.contains("rooma"));
    assert_eq!(ids.len(), 1);

    runtime.registry.lock().unwrap().cards.remove("user-card-1");
    assert!(runtime.pinned_channels().is_empty());
}
