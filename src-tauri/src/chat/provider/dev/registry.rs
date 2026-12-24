use super::driver::{DevChannelDriver, NoopDevChannelDriver};
use super::traffic::{SyntheticTrafficDriver, TrafficProfile};
use super::types::{DevChannelCapabilities, DevChannelDescriptor, DevStreamSpec};
use super::DEV_BROADCASTER_ID_PREFIX;
use std::collections::HashSet;
use std::sync::Arc;

pub const PEPO_DEV_CHANNELS_ENV: &str = "PEPO_DEV_CHANNELS";

#[derive(Clone)]
pub struct DevChannelEntry {
    pub descriptor: DevChannelDescriptor,
    pub driver: Arc<dyn DevChannelDriver>,
}

pub fn env_enabled(value: Option<&str>) -> bool {
    !matches!(
        value.map(str::trim),
        Some(raw) if raw.eq_ignore_ascii_case("0") || raw.eq_ignore_ascii_case("false")
    )
}

pub fn valid_dev_login(login: &str) -> bool {
    !login.is_empty()
        && login.len() <= 25
        && login
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

pub fn validate_entries(entries: &[DevChannelEntry]) {
    let mut ids = HashSet::new();
    let mut logins = HashSet::new();
    for entry in entries {
        let descriptor = &entry.descriptor;
        assert!(
            descriptor
                .broadcaster_id
                .starts_with(DEV_BROADCASTER_ID_PREFIX),
            "dev channel broadcaster_id {:?} must start with {:?}",
            descriptor.broadcaster_id,
            DEV_BROADCASTER_ID_PREFIX
        );
        assert!(
            valid_dev_login(&descriptor.login),
            "dev channel login {:?} must be 1-25 lowercase ASCII alphanumeric/underscore chars",
            descriptor.login
        );
        assert!(
            ids.insert(descriptor.broadcaster_id.as_str()),
            "duplicate dev channel broadcaster_id {:?}",
            descriptor.broadcaster_id
        );
        assert!(
            logins.insert(descriptor.login.as_str()),
            "duplicate dev channel login {:?}",
            descriptor.login
        );
    }
}

pub fn default_dev_channels() -> Vec<DevChannelEntry> {
    let entries = vec![
        DevChannelEntry {
            descriptor: DevChannelDescriptor {
                broadcaster_id: format!("{DEV_BROADCASTER_ID_PREFIX}1"),
                login: "dev_live".into(),
                display_name: "DevLive".into(),
                profile_image_url: String::new(),
                is_partner: true,
                stream: Some(DevStreamSpec {
                    title: "Late night marathon — building Pepo chat virtualization, debugging WebView2 memory, and testing long stream titles".into(),
                    game_id: "1469308723".into(),
                    game_name: "Software and Game Development".into(),
                    language: "en".into(),
                    tags: vec![
                        "DevMode".into(),
                        "Rust".into(),
                        "Svelte".into(),
                        "LongStream".into(),
                        "Testing".into(),
                    ],
                    viewer_count: 14_823,
                    is_mature: false,
                    uptime_secs: 12 * 3600 + 34 * 60 + 15,
                }),
                capabilities: DevChannelCapabilities::viewer(),
                custom_badges: Vec::new(),
                custom_emotes: Vec::new(),
            },
            driver: Arc::new(SyntheticTrafficDriver::new(TrafficProfile::dev_live())),
        },
        DevChannelEntry {
            descriptor: DevChannelDescriptor {
                broadcaster_id: format!("{DEV_BROADCASTER_ID_PREFIX}2"),
                login: "dev_offline".into(),
                display_name: "DevOffline".into(),
                profile_image_url: String::new(),
                is_partner: false,
                stream: None,
                capabilities: DevChannelCapabilities::viewer(),
                custom_badges: Vec::new(),
                custom_emotes: Vec::new(),
            },
            driver: Arc::new(NoopDevChannelDriver),
        },
        DevChannelEntry {
            descriptor: DevChannelDescriptor {
                broadcaster_id: format!("{DEV_BROADCASTER_ID_PREFIX}3"),
                login: "dev_mod".into(),
                display_name: "DevMod".into(),
                profile_image_url: String::new(),
                is_partner: false,
                stream: Some(DevStreamSpec {
                    title: "Ranked grind & chat moderation stress test".into(),
                    game_id: "509658".into(),
                    game_name: "Just Chatting".into(),
                    language: "ja".into(),
                    tags: vec!["DevMode".into(), "Moderation".into(), "Chill".into()],
                    viewer_count: 642,
                    is_mature: true,
                    uptime_secs: 2 * 3600 + 17 * 60 + 40,
                }),
                capabilities: DevChannelCapabilities::moderator(),
                custom_badges: Vec::new(),
                custom_emotes: Vec::new(),
            },
            driver: Arc::new(SyntheticTrafficDriver::new(TrafficProfile::dev_mod())),
        },
        DevChannelEntry {
            descriptor: DevChannelDescriptor {
                broadcaster_id: format!("{DEV_BROADCASTER_ID_PREFIX}4"),
                login: "dev_broadcaster".into(),
                display_name: "DevBroadcaster".into(),
                profile_image_url: String::new(),
                is_partner: true,
                stream: Some(DevStreamSpec {
                    title: "Quick dev stream".into(),
                    game_id: "509670".into(),
                    game_name: "Science & Technology".into(),
                    language: "en".into(),
                    tags: vec!["DevMode".into()],
                    viewer_count: 27,
                    is_mature: false,
                    uptime_secs: 4 * 60 + 12,
                }),
                capabilities: DevChannelCapabilities::broadcaster(),
                custom_badges: Vec::new(),
                custom_emotes: Vec::new(),
            },
            driver: Arc::new(SyntheticTrafficDriver::new(TrafficProfile::dev_broadcaster())),
        },
    ];
    validate_entries(&entries);
    entries
}
