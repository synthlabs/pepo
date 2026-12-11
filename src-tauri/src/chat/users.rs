use super::timeline::{ChatTimelineEntry, SystemMessageSegment};
use crate::{
    message::Fragment,
    types::{BadgeRef, ChatRoomInfo},
};
use serde::Serialize;
use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap};

const USER_LIMIT: usize = 10_000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, specta::Type)]
pub struct ObservedUser {
    pub user_id: String,
    pub login: String,
    pub display_name: String,
    pub color: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, specta::Type)]
pub struct MentionSuggestion {
    pub user: ObservedUser,
    pub in_channel: bool,
}

#[derive(Clone, Debug, Serialize, specta::Type)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum UserDirectoryUpdate {
    Snapshot {
        users: Vec<ObservedUser>,
    },
    Delta {
        upserts: Vec<ObservedUser>,
        removed: Vec<String>,
    },
}

struct Entry {
    user: ObservedUser,
    observed: u64,
    channels: HashMap<String, u64>,
    profile_image_url: Option<String>,
    badges: HashMap<String, Vec<BadgeRef>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CachedUser {
    pub user: ObservedUser,
    pub profile_image_url: Option<String>,
    pub badges: Option<Vec<BadgeRef>>,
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

pub struct UserDirectory {
    users: HashMap<String, Entry>,
    logins: HashMap<String, String>,
    recency: BTreeMap<u64, String>,
    clock: u64,
    limit: usize,
}

impl Default for UserDirectory {
    fn default() -> Self {
        Self {
            users: HashMap::new(),
            logins: HashMap::new(),
            recency: BTreeMap::new(),
            clock: 0,
            limit: USER_LIMIT,
        }
    }
}

impl UserDirectory {
    pub fn clock(&self) -> u64 {
        self.clock
    }

    pub fn get(&self, id: Option<&str>, login: &str, channel: &str) -> Option<CachedUser> {
        let id = id.or_else(|| {
            self.logins
                .get(&login.to_ascii_lowercase())
                .map(String::as_str)
        })?;
        let entry = self.users.get(id)?;
        Some(CachedUser {
            user: entry.user.clone(),
            profile_image_url: entry.profile_image_url.clone(),
            badges: entry.badges.get(channel).cloned(),
        })
    }

    pub fn observe_profile(&mut self, profile: UserProfile, started: u64) -> UserDirectoryUpdate {
        let mut removed = Vec::new();
        let newer = self
            .users
            .get(&profile.user_id)
            .filter(|entry| entry.observed > started);
        let (login, name) = newer
            .map(|entry| (entry.user.login.clone(), entry.user.display_name.clone()))
            .unwrap_or((profile.login, profile.display_name));
        self.record(
            &profile.user_id,
            &login,
            &name,
            None,
            true,
            None,
            &mut removed,
        );
        let entry = self
            .users
            .get_mut(&profile.user_id)
            .expect("profile identity was recorded");
        entry.profile_image_url = profile.profile_image_url;
        UserDirectoryUpdate::Delta {
            upserts: vec![entry.user.clone()],
            removed,
        }
    }

    pub fn snapshot(&self) -> UserDirectoryUpdate {
        UserDirectoryUpdate::Snapshot {
            users: self
                .users
                .values()
                .map(|entry| entry.user.clone())
                .collect(),
        }
    }

    fn by_login(&self, login: &str) -> Option<&ObservedUser> {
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

    pub fn observe_room_broadcaster(&mut self, info: &ChatRoomInfo) -> Option<UserDirectoryUpdate> {
        let mut removed = Vec::new();
        let user = self.record(
            &info.broadcaster_id,
            &info.broadcaster_login,
            &info.broadcaster_name,
            None,
            false,
            Some(&info.broadcaster_id),
            &mut removed,
        );
        removed.retain(|id| !self.users.contains_key(id));
        if user.is_none() && removed.is_empty() {
            return None;
        }
        Some(UserDirectoryUpdate::Delta {
            upserts: user.into_iter().collect(),
            removed,
        })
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
                user: entry.user.clone(),
                in_channel,
            })
            .collect()
    }

    pub fn observe(&mut self, entry: &ChatTimelineEntry) -> Option<UserDirectoryUpdate> {
        let mut changed = HashMap::new();
        let mut removed = Vec::new();
        let mut record = |id: &str,
                          login: &str,
                          name: &str,
                          color: Option<&str>,
                          authoritative: bool,
                          channel_id: Option<&str>| {
            if let Some(user) = self.record(
                id,
                login,
                name,
                color,
                authoritative,
                channel_id,
                &mut removed,
            ) {
                changed.insert(user.user_id.clone(), user);
            }
        };
        match entry {
            ChatTimelineEntry::Chat(message) => {
                let channel_id = Some(message.broadcaster_user_id.as_str());
                record(
                    &message.broadcaster_user_id,
                    &message.broadcaster_user_login,
                    &message.broadcaster_user_name,
                    None,
                    true,
                    channel_id,
                );
                record(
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
                            record(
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
            }
            ChatTimelineEntry::System(message) => {
                let channel_id = Some(message.broadcaster_user_id.as_str());
                record(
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
                        record(user_id, login, display_name, None, false, channel_id);
                    }
                }
            }
        }
        drop(record);
        if let ChatTimelineEntry::Chat(message) = entry {
            if let Some(author) = self.users.get_mut(&message.chatter_user_id) {
                if author.badges.get(&message.broadcaster_user_id) != Some(&message.badges) {
                    author
                        .badges
                        .insert(message.broadcaster_user_id.clone(), message.badges.clone());
                    changed.insert(author.user.user_id.clone(), author.user.clone());
                }
            }
        }
        changed.retain(|id, _| self.users.contains_key(id));
        removed.retain(|id| !self.users.contains_key(id));
        if changed.is_empty() && removed.is_empty() {
            return None;
        }
        Some(UserDirectoryUpdate::Delta {
            upserts: changed.into_values().collect(),
            removed,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn record(
        &mut self,
        id: &str,
        login: &str,
        name: &str,
        color: Option<&str>,
        authoritative: bool,
        channel_id: Option<&str>,
        removed: &mut Vec<String>,
    ) -> Option<ObservedUser> {
        if id.is_empty() || login.is_empty() {
            return None;
        }
        let login = login.to_ascii_lowercase();
        if let Some(owner) = self
            .logins
            .get(&login)
            .filter(|owner| owner.as_str() != id)
            .cloned()
        {
            if let Some(entry) = self.users.remove(&owner) {
                self.recency.remove(&entry.observed);
                removed.push(owner);
            }
            self.logins.remove(&login);
        }
        let previous = self.users.remove(id);
        let old_user = previous.as_ref().map(|entry| entry.user.clone());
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
        let mut user = old_user.clone().unwrap_or_else(|| ObservedUser {
            user_id: id.to_owned(),
            login: login.clone(),
            display_name: login.clone(),
            color: None,
        });
        user.login = login.clone();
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
        let (profile_image_url, badges, mut channels) = match previous {
            Some(entry) => (entry.profile_image_url, entry.badges, entry.channels),
            None => (None, HashMap::new(), HashMap::new()),
        };
        if let Some(channel_id) = channel_id.filter(|ch| !ch.is_empty()) {
            channels.insert(channel_id.to_owned(), self.clock);
        }
        self.users.insert(
            id.to_owned(),
            Entry {
                user: user.clone(),
                observed: self.clock,
                channels,
                profile_image_url,
                badges,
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
                removed.push(evicted);
            }
        }
        (old_user.as_ref() != Some(&user)).then_some(user)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        directory.observe(&ChatTimelineEntry::Chat(first));
        assert_eq!(
            directory.get(Some("1"), "1", "a").unwrap().badges.unwrap()[0].set_id,
            "moderator"
        );
        assert!(directory.get(Some("1"), "1", "b").unwrap().badges.is_none());
        directory.observe(&ChatTimelineEntry::Chat(message("b", "two", "1", "Maya")));
        assert_eq!(
            directory
                .get(Some("1"), "1", "a")
                .unwrap()
                .badges
                .unwrap()
                .len(),
            1
        );
        assert!(directory
            .get(Some("1"), "1", "b")
            .unwrap()
            .badges
            .unwrap()
            .is_empty());
        directory.observe(&ChatTimelineEntry::Chat(message("a", "three", "1", "Maya")));
        assert!(directory
            .get(Some("1"), "1", "a")
            .unwrap()
            .badges
            .unwrap()
            .is_empty());
    }

    #[test]
    fn card_profiles_enrich_identity_without_overwriting_newer_chat_or_badges() {
        let mut directory = UserDirectory::default();
        let started = directory.clock();
        let incoming = message("room", "one", "1", "Newest");
        directory.observe(&ChatTimelineEntry::Chat(incoming));
        directory.observe_profile(
            UserProfile {
                user_id: "1".into(),
                login: "stale".into(),
                display_name: "Stale".into(),
                profile_image_url: Some("https://example.com/avatar.png".into()),
            },
            started,
        );
        let cached = directory.get(Some("1"), "1", "room").unwrap();
        assert_eq!(cached.user.display_name, "Newest");
        assert_eq!(cached.user.color.as_deref(), Some("#123456"));
        assert_eq!(
            cached.profile_image_url.as_deref(),
            Some("https://example.com/avatar.png")
        );
        assert_eq!(cached.badges, Some(vec![]));
        assert!(directory
            .get(Some("1"), "1", "other")
            .unwrap()
            .badges
            .is_none());
    }

    #[test]
    fn card_observations_publish_without_adding_history_and_clear_on_logout() {
        use crate::chat::{ChatEngine, FeedEvent, FeedScope};
        let engine = ChatEngine::new(Default::default());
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
        let frames = feed.poll();
        assert_eq!(frames.len(), 1);
        assert!(matches!(frames[0].event, FeedEvent::Users));
        assert!(frames[0].cursor > 0);
        assert!(engine
            .history_for(crate::chat::ProviderId::TWITCH, "room")
            .is_empty());
        assert_eq!(
            engine
                .cached_user_for(crate::chat::ProviderId::TWITCH, None, "MAYA", "room")
                .unwrap()
                .user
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
            .cached_user_for(crate::chat::ProviderId::TWITCH, None, "maya", "room")
            .is_none());
        assert!(engine
            .cached_user_for(crate::chat::ProviderId::TWITCH, None, "late", "room")
            .is_none());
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
    fn background_metadata_shares_the_message_cursor_without_adding_timeline_entries() {
        use crate::chat::{ChatEngine, FeedEvent, FeedScope};
        let engine = ChatEngine::new(Default::default());
        let foreground = engine.subscribe(FeedScope::Channel("rooma".into()));
        let background = engine.subscribe(FeedScope::Channel("roomb".into()));
        foreground.poll();
        background.poll();
        let incoming = message("roomb", "one", "maya", "마야");
        assert!(engine.insert(incoming.clone()));
        let foreground_frames = foreground.poll();
        let background_frames = background.poll();
        assert_eq!(foreground_frames.len(), 1);
        assert_eq!(background_frames.len(), 1);
        assert!(matches!(foreground_frames[0].event, FeedEvent::Users));
        assert!(matches!(
            background_frames[0].event,
            FeedEvent::Message { .. }
        ));
        assert_eq!(foreground_frames[0].cursor, background_frames[0].cursor);
        assert_eq!(
            foreground_frames[0].cursor,
            engine.history_for(crate::chat::ProviderId::TWITCH, "roomb")[0].index()
        );
        assert!(engine
            .history_for(crate::chat::ProviderId::TWITCH, "rooma")
            .is_empty());
        let Some(UserDirectoryUpdate::Delta { upserts, .. }) = &foreground_frames[0].users else {
            panic!("missing delta")
        };
        assert!(upserts
            .iter()
            .any(|u| u.user_id == "maya" && u.display_name == "마야"));
        let mut duplicate = incoming;
        duplicate.color = "#654321".into();
        assert!(!engine.insert(duplicate));
        assert!(foreground.poll().is_empty());
        assert_eq!(
            engine.state.lock().unwrap().users[&crate::chat::ProviderId::TWITCH]
                .by_login("maya")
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
    fn resets_restore_the_complete_user_directory_after_background_metadata_lag() {
        use crate::chat::{ChatEngine, FeedEvent, FeedScope, FEED_CAPACITY};
        let engine = ChatEngine::new(Default::default());
        let feed = engine.subscribe(FeedScope::Channel("rooma".into()));
        feed.poll();
        for index in 0..=FEED_CAPACITY {
            engine.insert(message(
                "roomb",
                &index.to_string(),
                &format!("viewer{index}"),
                "Viewer",
            ));
        }
        let frames = feed.poll();
        assert_eq!(frames.len(), 1);
        assert!(matches!(&frames[0].event, FeedEvent::Reset { messages } if messages.is_empty()));
        let Some(UserDirectoryUpdate::Snapshot { users }) = &frames[0].users else {
            panic!("missing user snapshot")
        };
        assert_eq!(users.len(), FEED_CAPACITY + 2);
        assert!(users
            .iter()
            .any(|u| u.login == format!("viewer{FEED_CAPACITY}")));
    }

    #[test]
    fn merges_partial_metadata_and_explicit_color_removal() {
        let mut cache = UserDirectory::default();
        let mut removed = vec![];
        cache.record(
            "1",
            "maya",
            "마야",
            Some("#123456"),
            true,
            None,
            &mut removed,
        );
        cache.record("1", "maya", "maya", None, false, None, &mut removed);
        assert_eq!(cache.by_login("MAYA").unwrap().display_name, "마야");
        assert_eq!(
            cache.by_login("maya").unwrap().color.as_deref(),
            Some("#123456")
        );
        cache.record("1", "maya", "Maya", Some(""), true, None, &mut removed);
        assert_eq!(cache.by_login("maya").unwrap().display_name, "Maya");
        assert_eq!(cache.by_login("maya").unwrap().color.as_deref(), Some(""));
    }

    #[test]
    fn evicts_least_recently_observed_and_updates_login_ownership() {
        let mut cache = UserDirectory {
            limit: 2,
            ..Default::default()
        };
        let mut removed = vec![];
        cache.record("1", "one", "One", None, true, None, &mut removed);
        cache.record("2", "two", "Two", None, true, None, &mut removed);
        cache.record("1", "renamed", "Renamed", None, true, None, &mut removed);
        assert!(cache.by_login("one").is_none());
        cache.record("3", "three", "Three", None, true, None, &mut removed);
        assert_eq!(removed, ["2"]);
        assert!(cache.by_login("two").is_none());
        assert_eq!(cache.by_login("RENAMED").unwrap().user_id, "1");
        cache.record("4", "renamed", "Other", None, true, None, &mut removed);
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
        assert!(directory
            .observe(&ChatTimelineEntry::Chat(message(
                "room_a", "7", "maya", "마야",
            )))
            .is_none());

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

        let update = directory.observe_room_broadcaster(&ChatRoomInfo {
            broadcaster_id: "broadcaster_id".into(),
            broadcaster_login: "streamer".into(),
            broadcaster_name: "streamer".into(),
        });
        assert!(update.is_none());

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
        assert!(fresh.is_some());
        let results = directory.search_mentions("new_id", "new", None, None, 10);
        assert_eq!(results.len(), 1);
        assert!(results[0].in_channel);
        assert_eq!(results[0].user.login, "newstreamer");
        assert_eq!(results[0].user.display_name, "NewStreamer");
    }
}
