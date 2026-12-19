use super::timeline::{ChatTimelineEntry, SystemMessageSegment};
use crate::{
    message::Fragment,
    types::{BadgeRef, ChatRoomInfo},
};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

pub const USER_DIRECTORY_KEY: &str = "user_directory";
const USER_LIMIT: usize = 10_000;

pub type ProfileUrlResolver = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct UserState {
    pub user_id: String,
    pub login: String,
    pub display_name: String,
    pub color: Option<String>,
    pub profile_image_url: Option<String>,
    pub profile_url: Option<String>,
    pub badges: HashMap<String, Vec<BadgeRef>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(default)]
pub struct ProviderUserDirectoryState {
    pub users: HashMap<String, UserState>,
    pub logins: HashMap<String, String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(default)]
pub struct UserDirectoryState {
    pub providers: HashMap<String, ProviderUserDirectoryState>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, specta::Type)]
pub struct MentionUser {
    pub user_id: String,
    pub login: String,
    pub display_name: String,
    pub color: Option<String>,
}

impl From<&UserState> for MentionUser {
    fn from(user: &UserState) -> Self {
        Self {
            user_id: user.user_id.clone(),
            login: user.login.clone(),
            display_name: user.display_name.clone(),
            color: user.color.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, specta::Type)]
pub struct MentionSuggestion {
    pub user: MentionUser,
    pub in_channel: bool,
}

struct Entry {
    user: UserState,
    observed: u64,
    channels: HashMap<String, u64>,
}

#[derive(Clone, Debug)]
pub struct UserProfile {
    pub user_id: String,
    pub login: String,
    pub display_name: String,
    pub profile_image_url: Option<String>,
}

impl From<twitch_api::helix::users::User> for UserProfile {
    fn from(user: twitch_api::helix::users::User) -> Self {
        Self {
            user_id: user.id.to_string(),
            login: user.login.to_string(),
            display_name: user.display_name.to_string(),
            profile_image_url: user.profile_image_url,
        }
    }
}

#[cfg(feature = "memory-diagnostics")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UserDirectoryDiagnostics {
    pub entries: usize,
    pub logins: usize,
    pub recency: usize,
    pub channel_entries: usize,
    pub badge_buckets: usize,
    pub badge_refs: usize,
    pub badge_bytes: usize,
    pub estimated_bytes: usize,
}

#[cfg(feature = "memory-diagnostics")]
impl UserDirectoryDiagnostics {
    pub fn add_assign(&mut self, other: Self) {
        self.entries += other.entries;
        self.logins += other.logins;
        self.recency += other.recency;
        self.channel_entries += other.channel_entries;
        self.badge_buckets += other.badge_buckets;
        self.badge_refs += other.badge_refs;
        self.badge_bytes += other.badge_bytes;
        self.estimated_bytes += other.estimated_bytes;
    }
}

pub struct UserDirectory {
    users: HashMap<String, Entry>,
    logins: HashMap<String, String>,
    recency: BTreeMap<u64, String>,
    clock: u64,
    limit: usize,
    profile_url: Option<ProfileUrlResolver>,
}

impl Default for UserDirectory {
    fn default() -> Self {
        Self {
            users: HashMap::new(),
            logins: HashMap::new(),
            recency: BTreeMap::new(),
            clock: 0,
            limit: USER_LIMIT,
            profile_url: None,
        }
    }
}

impl UserDirectory {
    pub fn set_profile_url_resolver(&mut self, resolver: ProfileUrlResolver) {
        self.profile_url = Some(resolver);
    }

    pub fn clock(&self) -> u64 {
        self.clock
    }

    #[cfg(feature = "memory-diagnostics")]
    pub fn diagnostics(&self) -> UserDirectoryDiagnostics {
        let mut stats = UserDirectoryDiagnostics {
            entries: self.users.len(),
            logins: self.logins.len(),
            recency: self.recency.len(),
            ..Default::default()
        };
        let mut estimated = self.users.capacity()
            * (std::mem::size_of::<String>() + std::mem::size_of::<Entry>())
            + self.logins.capacity() * (2 * std::mem::size_of::<String>())
            + self.recency.len() * (std::mem::size_of::<u64>() + std::mem::size_of::<String>());

        for (login, user_id) in &self.logins {
            estimated += login.capacity() + user_id.capacity();
        }
        for user_id in self.recency.values() {
            estimated += user_id.capacity();
        }
        for (user_id, entry) in &self.users {
            let user = &entry.user;
            estimated += user_id.capacity()
                + user.user_id.capacity()
                + user.login.capacity()
                + user.display_name.capacity()
                + user.color.as_ref().map_or(0, String::capacity)
                + user.profile_image_url.as_ref().map_or(0, String::capacity)
                + user.profile_url.as_ref().map_or(0, String::capacity)
                + entry.channels.capacity()
                    * (std::mem::size_of::<String>() + std::mem::size_of::<u64>())
                + user.badges.capacity()
                    * (std::mem::size_of::<String>() + std::mem::size_of::<Vec<BadgeRef>>());
            stats.channel_entries += entry.channels.len();
            for channel_id in entry.channels.keys() {
                estimated += channel_id.capacity();
            }
            stats.badge_buckets += user.badges.len();
            for (channel_id, badges) in &user.badges {
                estimated += channel_id.capacity();
                let badge_bytes =
                    super::store::estimated_badge_vec_bytes(badges, badges.capacity());
                stats.badge_refs += badges.len();
                stats.badge_bytes += badge_bytes;
                estimated += badge_bytes;
            }
        }
        stats.estimated_bytes = estimated;
        stats
    }

    pub fn get(&self, id: Option<&str>, login: &str) -> Option<UserState> {
        let id = id.or_else(|| {
            self.logins
                .get(&login.to_ascii_lowercase())
                .map(String::as_str)
        })?;
        self.users.get(id).map(|entry| entry.user.clone())
    }

    pub fn observe_profile(&mut self, profile: UserProfile, started: u64) -> bool {
        let newer = self
            .users
            .get(&profile.user_id)
            .filter(|entry| entry.observed > started);
        let (login, name) = newer
            .map(|entry| (entry.user.login.clone(), entry.user.display_name.clone()))
            .unwrap_or((profile.login, profile.display_name));
        let mut changed = self.record(&profile.user_id, &login, &name, None, true, None);
        if let Some(entry) = self.users.get_mut(&profile.user_id) {
            if entry.user.profile_image_url != profile.profile_image_url {
                entry.user.profile_image_url = profile.profile_image_url;
                changed = true;
            }
        }
        changed
    }

    pub fn snapshot_state(&self) -> ProviderUserDirectoryState {
        ProviderUserDirectoryState {
            users: self
                .users
                .iter()
                .map(|(id, entry)| (id.clone(), entry.user.clone()))
                .collect(),
            logins: self.logins.clone(),
        }
    }

    fn by_login(&self, login: &str) -> Option<&UserState> {
        self.logins
            .get(&login.to_ascii_lowercase())
            .and_then(|id| self.users.get(id))
            .map(|entry| &entry.user)
    }

    pub fn enrich(&self, entry: &mut ChatTimelineEntry) {
        let ChatTimelineEntry::Chat(message) = entry else {
            return;
        };
        for fragment in &mut message.fragments {
            let Fragment::Mention(mention) = fragment else {
                continue;
            };
            if mention.user_id.is_none() {
                if !message.chatter_user_login.is_empty()
                    && mention
                        .login
                        .eq_ignore_ascii_case(&message.chatter_user_login)
                {
                    mention.user_id = Some(message.chatter_user_id.clone());
                    mention.display_name = Some(message.chatter_user_name.clone());
                } else if let Some(user) = self.by_login(&mention.login) {
                    mention.user_id = Some(user.user_id.clone());
                    mention.display_name = Some(user.display_name.clone());
                }
            }
        }
    }

    pub fn observe_room_broadcaster(&mut self, info: &ChatRoomInfo) -> bool {
        self.record(
            &info.broadcaster_id,
            &info.broadcaster_login,
            &info.broadcaster_name,
            None,
            false,
            Some(&info.broadcaster_id),
        )
    }

    pub fn search_mentions(
        &self,
        channel_id: &str,
        query: &str,
        exclude_user_id: Option<&str>,
        exclude_login: Option<&str>,
        limit: usize,
    ) -> Vec<MentionSuggestion> {
        let query_lower = query.to_lowercase();
        if query_lower.is_empty() || limit == 0 {
            return Vec::new();
        }
        let exclude_user_id = exclude_user_id.filter(|id| !id.is_empty());
        let exclude_login = exclude_login.filter(|login| !login.is_empty());

        let mut matches: Vec<(&Entry, bool, u8, u64)> = self
            .users
            .values()
            .filter_map(|entry| {
                if exclude_user_id.is_some_and(|id| entry.user.user_id == id)
                    || exclude_login
                        .is_some_and(|login| entry.user.login.eq_ignore_ascii_case(login))
                {
                    return None;
                }
                let display_lower = entry.user.display_name.to_lowercase();
                let match_tier = if entry.user.login.starts_with(&query_lower)
                    || display_lower.starts_with(&query_lower)
                {
                    0
                } else if entry.user.login.contains(&query_lower)
                    || display_lower.contains(&query_lower)
                {
                    1
                } else {
                    return None;
                };
                let channel_recency = (!channel_id.is_empty())
                    .then(|| entry.channels.get(channel_id).copied())
                    .flatten();
                let in_channel = channel_recency.is_some();
                let recency = channel_recency.unwrap_or(entry.observed);
                Some((entry, in_channel, match_tier, recency))
            })
            .collect();

        matches.sort_by(
            |(a_entry, a_in, a_tier, a_recency), (b_entry, b_in, b_tier, b_recency)| {
                (
                    !*a_in,
                    *a_tier,
                    Reverse(*a_recency),
                    a_entry.user.login.as_str(),
                )
                    .cmp(&(
                        !*b_in,
                        *b_tier,
                        Reverse(*b_recency),
                        b_entry.user.login.as_str(),
                    ))
            },
        );
        matches.truncate(limit);
        matches
            .into_iter()
            .map(|(entry, in_channel, _, _)| MentionSuggestion {
                user: MentionUser::from(&entry.user),
                in_channel,
            })
            .collect()
    }

    pub fn observe(&mut self, entry: &ChatTimelineEntry) -> bool {
        let mut changed = false;
        match entry {
            ChatTimelineEntry::Chat(message) => {
                let channel_id = Some(message.broadcaster_user_id.as_str());
                changed |= self.record(
                    &message.broadcaster_user_id,
                    &message.broadcaster_user_login,
                    &message.broadcaster_user_name,
                    None,
                    true,
                    channel_id,
                );
                changed |= self.record(
                    &message.chatter_user_id,
                    &message.chatter_user_login,
                    &message.chatter_user_name,
                    Some(&message.color),
                    true,
                    channel_id,
                );
                for fragment in &message.fragments {
                    if let Fragment::Mention(mention) = fragment {
                        if let Some(id) = &mention.user_id {
                            changed |= self.record(
                                id,
                                &mention.login,
                                mention.display_name.as_deref().unwrap_or(""),
                                None,
                                true,
                                channel_id,
                            );
                        }
                    }
                }
                if let Some(author) = self.users.get_mut(&message.chatter_user_id) {
                    if author.user.badges.get(&message.broadcaster_user_id) != Some(&message.badges)
                    {
                        author
                            .user
                            .badges
                            .insert(message.broadcaster_user_id.clone(), message.badges.clone());
                        changed = true;
                    }
                }
            }
            ChatTimelineEntry::System(message) => {
                let channel_id = Some(message.broadcaster_user_id.as_str());
                changed |= self.record(
                    &message.broadcaster_user_id,
                    &message.broadcaster_user_login,
                    &message.broadcaster_user_name,
                    None,
                    true,
                    channel_id,
                );
                for segment in &message.segments {
                    if let SystemMessageSegment::User {
                        user_id,
                        login,
                        display_name,
                    } = segment
                    {
                        changed |=
                            self.record(user_id, login, display_name, None, false, channel_id);
                    }
                }
            }
        }
        changed
    }

    fn record(
        &mut self,
        id: &str,
        login: &str,
        name: &str,
        color: Option<&str>,
        authoritative: bool,
        channel_id: Option<&str>,
    ) -> bool {
        if id.is_empty() || login.is_empty() {
            return false;
        }
        let mut changed = false;
        let login = login.to_ascii_lowercase();
        if let Some(owner) = self
            .logins
            .get(&login)
            .filter(|owner| owner.as_str() != id)
            .cloned()
        {
            if let Some(entry) = self.users.remove(&owner) {
                self.recency.remove(&entry.observed);
                changed = true;
            }
            self.logins.remove(&login);
        }
        let previous = self.users.remove(id);
        let old_user = previous.as_ref().map(|entry| entry.user.clone());
        let old_login = old_user.as_ref().map(|user| user.login.clone());
        if let Some(entry) = &previous {
            self.recency.remove(&entry.observed);
            if self
                .logins
                .get(&entry.user.login)
                .is_some_and(|owner| owner == id)
            {
                self.logins.remove(&entry.user.login);
            }
        }
        let mut user = old_user.clone().unwrap_or_else(|| UserState {
            user_id: id.to_owned(),
            login: login.clone(),
            display_name: login.clone(),
            color: None,
            profile_image_url: None,
            profile_url: None,
            badges: HashMap::new(),
        });
        user.login = login.clone();
        if let Some(resolve) = &self.profile_url {
            if previous.is_none()
                || old_login.as_deref() != Some(login.as_str())
                || user.profile_url.is_none()
            {
                user.profile_url = resolve(&login);
            }
        }
        if !name.trim().is_empty()
            && (authoritative
                || !name.eq_ignore_ascii_case(&login)
                || user.display_name.eq_ignore_ascii_case(&login)
                || previous.is_none())
        {
            user.display_name = name.to_owned();
        }
        if let Some(color) = color {
            user.color = Some(color.to_owned());
        }
        self.clock += 1;
        self.recency.insert(self.clock, id.to_owned());
        self.logins.insert(login, id.to_owned());
        let mut channels = previous.map_or_else(HashMap::new, |entry| entry.channels);
        if let Some(channel_id) = channel_id.filter(|ch| !ch.is_empty()) {
            channels.insert(channel_id.to_owned(), self.clock);
        }
        if old_user.as_ref() != Some(&user) {
            changed = true;
        }
        self.users.insert(
            id.to_owned(),
            Entry {
                user,
                observed: self.clock,
                channels,
            },
        );
        while self.users.len() > self.limit {
            let Some((_, evicted)) = self.recency.pop_first() else {
                break;
            };
            if let Some(entry) = self.users.remove(&evicted) {
                if self.logins.get(&entry.user.login) == Some(&evicted) {
                    self.logins.remove(&entry.user.login);
                }
                changed = true;
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn badge_observations_are_channel_scoped_and_replace_the_complete_previous_set() {
        let mut directory = UserDirectory::default();
        let mut first = message("a", "one", "1", "Maya");
        first.badges = vec![BadgeRef {
            set_id: "moderator".into(),
            id: "1".into(),
            info: String::new(),
            badge: Default::default(),
        }];
        assert!(directory.observe(&ChatTimelineEntry::Chat(first.clone())));
        // Identical repeat message suppresses no-op update.
        assert!(!directory.observe(&ChatTimelineEntry::Chat(first)));
        assert_eq!(
            directory.get(Some("1"), "1").unwrap().badges["a"][0].set_id,
            "moderator"
        );
        assert!(!directory
            .get(Some("1"), "1")
            .unwrap()
            .badges
            .contains_key("b"));
        assert!(directory.observe(&ChatTimelineEntry::Chat(message("b", "two", "1", "Maya"))));
        assert_eq!(directory.get(Some("1"), "1").unwrap().badges["a"].len(), 1);
        assert!(directory.get(Some("1"), "1").unwrap().badges["b"].is_empty());
        assert!(directory.observe(&ChatTimelineEntry::Chat(message("a", "three", "1", "Maya"))));
        assert!(directory.get(Some("1"), "1").unwrap().badges["a"].is_empty());
    }

    #[test]
    fn card_profiles_enrich_identity_without_overwriting_newer_chat_or_badges() {
        let mut directory = UserDirectory::default();
        directory.set_profile_url_resolver(Arc::new(|login| {
            Some(format!("https://www.twitch.tv/{login}"))
        }));
        let started = directory.clock();
        let incoming = message("room", "one", "1", "Newest");
        assert!(directory.observe(&ChatTimelineEntry::Chat(incoming)));
        assert!(directory.observe_profile(
            UserProfile {
                user_id: "1".into(),
                login: "stale".into(),
                display_name: "Stale".into(),
                profile_image_url: Some("https://example.com/avatar.png".into()),
            },
            started,
        ));
        // Repeat identical profile observation is a no-op.
        assert!(!directory.observe_profile(
            UserProfile {
                user_id: "1".into(),
                login: "stale".into(),
                display_name: "Stale".into(),
                profile_image_url: Some("https://example.com/avatar.png".into()),
            },
            started,
        ));
        let cached = directory.get(Some("1"), "1").unwrap();
        assert_eq!(cached.display_name, "Newest");
        assert_eq!(cached.color.as_deref(), Some("#123456"));
        assert_eq!(
            cached.profile_image_url.as_deref(),
            Some("https://example.com/avatar.png")
        );
        assert_eq!(
            cached.profile_url.as_deref(),
            Some("https://www.twitch.tv/1")
        );
        assert_eq!(cached.badges.get("room"), Some(&vec![]));
        assert!(!cached.badges.contains_key("other"));
    }

    #[test]
    fn card_observations_publish_immediately_without_adding_history_and_clear_on_logout() {
        use crate::chat::{ChatEngine, FeedScope};
        let published = Arc::new(Mutex::new(Vec::<UserDirectoryState>::new()));
        let sink = published.clone();
        let engine = ChatEngine::with_user_publisher(
            Default::default(),
            Some(Arc::new(move |snapshot| {
                sink.lock().unwrap().push(snapshot);
            })),
        );
        engine.register_provider_profile_url(
            crate::chat::ProviderId::TWITCH,
            Arc::new(|login| Some(format!("https://www.twitch.tv/{login}"))),
        );
        let feed = engine.subscribe(FeedScope::Channel("room".into()));
        feed.poll();
        engine.observe_user_profile_for(
            crate::chat::ProviderId::TWITCH,
            UserProfile {
                user_id: "1".into(),
                login: "maya".into(),
                display_name: "마야".into(),
                profile_image_url: Some("avatar".into()),
            },
            0,
        );
        // No feed frames or history entries are emitted for profile observations.
        assert!(feed.poll().is_empty());
        assert!(engine
            .history_for(crate::chat::ProviderId::TWITCH, "room")
            .is_empty());
        {
            let snapshots = published.lock().unwrap();
            assert_eq!(snapshots.len(), 1);
            let twitch = &snapshots[0].providers["twitch"];
            assert_eq!(twitch.users["1"].display_name, "마야");
            assert_eq!(
                twitch.users["1"].profile_url.as_deref(),
                Some("https://www.twitch.tv/maya")
            );
            assert_eq!(twitch.logins.get("maya").map(String::as_str), Some("1"));
        }
        assert_eq!(
            engine
                .cached_user_for(crate::chat::ProviderId::TWITCH, None, "MAYA")
                .unwrap()
                .user_id,
            "1"
        );
        engine.shutdown();
        engine.observe_user_profile_for(
            crate::chat::ProviderId::TWITCH,
            UserProfile {
                user_id: "2".into(),
                login: "late".into(),
                display_name: "Late".into(),
                profile_image_url: None,
            },
            0,
        );
        assert!(engine
            .cached_user_for(crate::chat::ProviderId::TWITCH, None, "maya")
            .is_none());
        assert!(engine
            .cached_user_for(crate::chat::ProviderId::TWITCH, None, "late")
            .is_none());
        let snapshots = published.lock().unwrap();
        assert_eq!(snapshots.len(), 2);
        assert!(snapshots[1].providers.is_empty());
    }

    fn message(channel: &str, id: &str, author: &str, name: &str) -> crate::types::ChannelMessage {
        serde_json::from_value(serde_json::json!({
            "ts": "2026-11-21T00:00:00Z", "broadcaster_user_id": channel,
            "broadcaster_user_login": channel, "broadcaster_user_name": channel,
            "chatter_user_id": author, "chatter_user_login": author, "chatter_user_name": name,
            "message_id": id, "text": "Hi", "fragments": [], "message_type": "text",
            "badges": [], "color": "#123456", "translation": null, "index": 0, "channel_sequence": 0
        }))
        .unwrap()
    }

    #[test]
    fn background_messages_update_shared_directory_without_emitting_frames_to_other_rooms() {
        use crate::chat::{ChatEngine, FeedEvent, FeedScope};
        let published = Arc::new(Mutex::new(Vec::<UserDirectoryState>::new()));
        let sink = published.clone();
        let engine = ChatEngine::with_user_publisher(
            Default::default(),
            Some(Arc::new(move |snapshot| {
                sink.lock().unwrap().push(snapshot);
            })),
        );
        let foreground = engine.subscribe(FeedScope::Channel("rooma".into()));
        let background = engine.subscribe(FeedScope::Channel("roomb".into()));
        foreground.poll();
        background.poll();
        let incoming = message("roomb", "one", "maya", "마야");
        assert!(engine.insert(incoming.clone()));
        assert!(foreground.poll().is_empty());
        let background_frames = background.poll();
        assert_eq!(background_frames.len(), 1);
        assert!(matches!(
            background_frames[0].event,
            FeedEvent::Message { .. }
        ));
        assert!(engine
            .history_for(crate::chat::ProviderId::TWITCH, "rooma")
            .is_empty());

        engine.flush_users();
        {
            let snapshots = published.lock().unwrap();
            assert_eq!(snapshots.len(), 1);
            assert_eq!(
                snapshots[0].providers["twitch"].users["maya"].display_name,
                "마야"
            );
        }

        // Duplicate message is rejected and does not dirty or overwrite metadata.
        let mut duplicate = incoming;
        duplicate.color = "#654321".into();
        assert!(!engine.insert(duplicate));
        engine.flush_users();
        assert_eq!(published.lock().unwrap().len(), 1);
        assert_eq!(
            engine
                .cached_user_for(crate::chat::ProviderId::TWITCH, None, "maya")
                .unwrap()
                .color
                .as_deref(),
            Some("#123456")
        );

        let mut mention = message("rooma", "two", "viewer", "Viewer");
        mention.fragments = vec![
            Fragment::Text(crate::message::TextFragment {
                index: 0,
                text: "Hello ".into(),
            }),
            Fragment::Mention(crate::message::MentionFragment {
                index: 1,
                text: "@MAYA".into(),
                login: "maya".into(),
                user_id: None,
                display_name: None,
            }),
        ];
        assert!(engine.insert(mention));
        let history = engine.history_for(crate::chat::ProviderId::TWITCH, "rooma");
        let Fragment::Mention(mention) = &history[0].as_chat().unwrap().fragments[1] else {
            panic!("missing mention")
        };
        assert_eq!(mention.user_id.as_deref(), Some("maya"));
        assert_eq!(mention.display_name.as_deref(), Some("마야"));
        engine.shutdown();
        assert!(engine.state.lock().unwrap().users.is_empty());
    }

    #[test]
    fn merges_partial_metadata_and_explicit_color_removal() {
        let mut cache = UserDirectory::default();
        assert!(cache.record("1", "maya", "마야", Some("#123456"), true, None));
        assert!(!cache.record("1", "maya", "maya", None, false, None));
        assert_eq!(cache.by_login("MAYA").unwrap().display_name, "마야");
        assert_eq!(
            cache.by_login("maya").unwrap().color.as_deref(),
            Some("#123456")
        );
        assert!(cache.record("1", "maya", "Maya", Some(""), true, None));
        assert_eq!(cache.by_login("maya").unwrap().display_name, "Maya");
        assert_eq!(cache.by_login("maya").unwrap().color.as_deref(), Some(""));
    }

    #[test]
    fn evicts_least_recently_observed_and_updates_login_ownership_and_profile_url() {
        let mut cache = UserDirectory {
            limit: 2,
            profile_url: Some(Arc::new(|login| {
                Some(format!("https://www.twitch.tv/{login}"))
            })),
            ..Default::default()
        };
        assert!(cache.record("1", "one", "One", None, true, None));
        assert_eq!(
            cache.by_login("one").unwrap().profile_url.as_deref(),
            Some("https://www.twitch.tv/one")
        );
        assert!(cache.record("2", "two", "Two", None, true, None));
        assert!(cache.record("1", "renamed", "Renamed", None, true, None));
        assert!(cache.by_login("one").is_none());
        assert_eq!(
            cache.by_login("renamed").unwrap().profile_url.as_deref(),
            Some("https://www.twitch.tv/renamed")
        );
        assert!(cache.record("3", "three", "Three", None, true, None));
        assert!(cache.by_login("two").is_none());
        assert_eq!(cache.by_login("RENAMED").unwrap().user_id, "1");
        assert!(cache.record("4", "renamed", "Other", None, true, None));
        assert_eq!(cache.by_login("renamed").unwrap().user_id, "4");
    }

    #[test]
    fn mention_search_ranks_channel_prefix_substring_recency_and_excludes_self() {
        let mut directory = UserDirectory::default();
        // Other channel prefix + substring
        directory.observe(&ChatTimelineEntry::Chat(message(
            "room_b", "1", "malory", "Malory",
        )));
        directory.observe(&ChatTimelineEntry::Chat(message(
            "room_b", "2", "amara", "Amara",
        )));
        // Current channel: older prefix, substring, then newer prefix, then repeat message by older prefix
        directory.observe(&ChatTimelineEntry::Chat(message(
            "room_a", "3", "maya", "마야",
        )));
        directory.observe(&ChatTimelineEntry::Chat(message(
            "room_a", "4", "zema", "Zema",
        )));
        directory.observe(&ChatTimelineEntry::Chat(message(
            "room_a", "5", "mark", "Mark",
        )));
        // Self user in current channel
        directory.observe(&ChatTimelineEntry::Chat(message(
            "room_a", "6", "max", "Max",
        )));
        // Repeat message by maya updates channel recency even though metadata did not change
        assert!(!directory.observe(&ChatTimelineEntry::Chat(message(
            "room_a", "7", "maya", "마야",
        ))));

        let results = directory.search_mentions("room_a", "MA", Some("max"), Some("max"), 10);
        let summary: Vec<(&str, bool)> = results
            .iter()
            .map(|item| (item.user.login.as_str(), item.in_channel))
            .collect();
        assert_eq!(
            summary,
            vec![
                ("maya", true),
                ("mark", true),
                ("zema", true),
                ("malory", false),
                ("amara", false),
            ]
        );

        // Localized display name matching
        let korean = directory.search_mentions("room_a", "마", None, None, 10);
        assert_eq!(korean.len(), 1);
        assert_eq!(korean[0].user.login, "maya");
        assert!(korean[0].in_channel);

        // Self exclusion by login even when user_id is None
        let exclude_by_login = directory.search_mentions("room_a", "max", None, Some("MAX"), 10);
        assert!(exclude_by_login.is_empty());

        // Limit cap and empty query
        assert_eq!(
            directory
                .search_mentions("room_a", "ma", Some("max"), None, 2)
                .len(),
            2
        );
        assert!(directory
            .search_mentions("room_a", "", None, None, 10)
            .is_empty());
    }

    #[test]
    fn room_broadcaster_seeds_current_channel_without_overwriting_chat_metadata() {
        let mut directory = UserDirectory::default();
        let mut msg = message("other", "1", "broadcaster_id", "CustomName");
        msg.chatter_user_login = "streamer".into();
        msg.color = "#abcdef".into();
        directory.observe(&ChatTimelineEntry::Chat(msg));

        let changed = directory.observe_room_broadcaster(&ChatRoomInfo {
            broadcaster_id: "broadcaster_id".into(),
            broadcaster_login: "streamer".into(),
            broadcaster_name: "streamer".into(),
        });
        assert!(!changed);

        let results = directory.search_mentions("broadcaster_id", "str", None, None, 10);
        assert_eq!(results.len(), 1);
        assert!(results[0].in_channel);
        assert_eq!(results[0].user.display_name, "CustomName");
        assert_eq!(results[0].user.color.as_deref(), Some("#abcdef"));

        // Fresh room broadcaster before anyone speaks
        let fresh = directory.observe_room_broadcaster(&ChatRoomInfo {
            broadcaster_id: "new_id".into(),
            broadcaster_login: "newstreamer".into(),
            broadcaster_name: "NewStreamer".into(),
        });
        assert!(fresh);
        let results = directory.search_mentions("new_id", "new", None, None, 10);
        assert_eq!(results.len(), 1);
        assert!(results[0].in_channel);
        assert_eq!(results[0].user.login, "newstreamer");
        assert_eq!(results[0].user.display_name, "NewStreamer");
    }

    #[cfg(feature = "memory-diagnostics")]
    #[test]
    fn user_directory_diagnostics_counts_entries_and_badge_bytes() {
        let mut directory = UserDirectory::default();
        let mut msg = message("room-1", "1", "user-1", "Alice");
        msg.badges = vec![BadgeRef {
            set_id: "moderator".into(),
            id: "1".into(),
            info: String::new(),
            badge: crate::badgemanager::Badge {
                set_id: "moderator".into(),
                id: "1".into(),
                image_url_1x: "https://static-cdn.jtvnw.net/badges/v1/mod/1".into(),
                image_url_2x: "https://static-cdn.jtvnw.net/badges/v1/mod/2".into(),
                image_url_4x: "https://static-cdn.jtvnw.net/badges/v1/mod/3".into(),
                title: "Moderator".into(),
                description: "Channel Moderator".into(),
            },
        }];
        directory.observe(&ChatTimelineEntry::Chat(msg));

        let stats = directory.diagnostics();
        assert_eq!(stats.entries, 2); // broadcaster + chatter
        assert_eq!(stats.logins, 2);
        assert_eq!(stats.recency, 2);
        assert_eq!(stats.badge_buckets, 1);
        assert_eq!(stats.badge_refs, 1);
        assert!(stats.badge_bytes > std::mem::size_of::<BadgeRef>());
        assert!(stats.estimated_bytes > stats.badge_bytes);
    }
}
