use super::driver::EmoteNamesReader;
use super::DEV_PROVIDER_ID;
use crate::app_settings;
use crate::badgemanager::{Badge, BadgeManager};
use crate::chat::ingress::{IncomingBadge, IngressContext};
use crate::chat::notifications::MentionRecipient;
use crate::emote::cache::{EmoteCacheTrait, MultiCache};
use crate::emotemanager::EmoteManager;
use crate::message::MessagePart;
use crate::types::{ChatRoomInfo, EmoteSettings, NotificationSettings};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use tauri_svelte_synced_store::StateSyncer;

pub(crate) type DevSettingsReader =
    Arc<dyn Fn() -> (NotificationSettings, EmoteSettings) + Send + Sync>;

pub(crate) struct DevIngressContext {
    settings_reader: DevSettingsReader,
    badges: BadgeManager,
    emotes: EmoteManager,
    recipient: MentionRecipient,
    active_rooms: Arc<Mutex<HashSet<String>>>,
}

impl DevIngressContext {
    pub(crate) fn from_syncer(
        settings: StateSyncer,
        badges: BadgeManager,
        emotes: EmoteManager,
        recipient: MentionRecipient,
        active_rooms: Arc<Mutex<HashSet<String>>>,
    ) -> Self {
        Self::with_settings_reader(
            Arc::new(move || {
                let current = app_settings(&settings);
                (current.notifications, current.emotes)
            }),
            badges,
            emotes,
            recipient,
            active_rooms,
        )
    }

    pub(crate) fn with_settings_reader(
        settings_reader: DevSettingsReader,
        badges: BadgeManager,
        emotes: EmoteManager,
        recipient: MentionRecipient,
        active_rooms: Arc<Mutex<HashSet<String>>>,
    ) -> Self {
        Self {
            settings_reader,
            badges,
            emotes,
            recipient,
            active_rooms,
        }
    }

    pub(crate) fn emote_names_reader(&self) -> EmoteNamesReader {
        let emotes = self.emotes.clone();
        let settings_reader = Arc::clone(&self.settings_reader);
        Arc::new(move |room| {
            let (_, emote_settings) = settings_reader();
            collect_available_emote_names(&emotes, &emote_settings, room)
        })
    }
}

fn collect_available_emote_names(
    emotes: &EmoteManager,
    settings: &EmoteSettings,
    room: &ChatRoomInfo,
) -> Vec<String> {
    let normalized = settings.clone().normalized();
    let mut names = HashSet::new();
    if let Some(ephemeral) = emotes.get_ephemeral_cache(DEV_PROVIDER_ID, &room.broadcaster_id) {
        for emote in ephemeral.emotes() {
            if is_parsable_emote_token(&emote.name) {
                names.insert(emote.name.clone());
            }
        }
    }
    for cache in emotes
        .get_emote_cache(room.broadcaster_id.clone(), &normalized)
        .into_caches()
    {
        for emote in cache.emotes() {
            if is_parsable_emote_token(&emote.name) {
                names.insert(emote.name.clone());
            }
        }
    }
    let mut sorted: Vec<String> = names.into_iter().collect();
    sorted.sort();
    sorted
}

fn is_parsable_emote_token(name: &str) -> bool {
    !name.is_empty() && name.chars().all(char::is_alphanumeric)
}

impl IngressContext for DevIngressContext {
    fn settings(&self) -> (NotificationSettings, EmoteSettings) {
        (self.settings_reader)()
    }

    fn emote_cache(
        &self,
        room: &ChatRoomInfo,
        _parts: &[MessagePart],
        settings: &EmoteSettings,
    ) -> Box<dyn EmoteCacheTrait> {
        let normalized = settings.clone().normalized();
        let mut caches = Vec::new();
        if let Some(ephemeral) = self
            .emotes
            .get_ephemeral_cache(DEV_PROVIDER_ID, &room.broadcaster_id)
        {
            caches.push(ephemeral);
        }
        caches.extend(
            self.emotes
                .get_emote_cache(room.broadcaster_id.clone(), &normalized)
                .into_caches(),
        );
        Box::new(MultiCache::new(caches))
    }

    fn resolve_badge(&self, room: &ChatRoomInfo, badge: &IncomingBadge) -> Option<Arc<Badge>> {
        if let Some(resolved) = self
            .badges
            .get_ephemeral_sync(DEV_PROVIDER_ID, &badge.set_id, &room.broadcaster_id)
            .and_then(|set| set.version(&badge.id))
        {
            return Some(resolved);
        }
        self.badges
            .resolve_version(&badge.set_id, &badge.id, &room.broadcaster_id)
    }

    fn mention_recipient(&self) -> Option<&MentionRecipient> {
        Some(&self.recipient)
    }

    fn room_is_joined(&self, room: &ChatRoomInfo) -> bool {
        self.active_rooms
            .lock()
            .unwrap()
            .contains(&room.broadcaster_login)
    }
}
