use super::timeline::{ChatTimelineEntry, SystemMessageSegment};
use crate::{
    message::Fragment,
    types::{BadgeRef, ChatRoomInfo},
};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use tauri_svelte_synced_store::MapChangeSet;

pub const USER_DIRECTORY_KEY: &str = "user_directory";
const USER_LIMIT: usize = 10_000;

pub type ProfileUrlResolver = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// Slim projection of `UserState` synced on demand to the main window via `SyncedMap`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct SyncedUserState {
    pub user_id: String,
    pub login: String,
    pub display_name: String,
    pub color: Option<String>,
}

impl From<&UserState> for SyncedUserState {
    fn from(user: &UserState) -> Self {
        Self {
            user_id: user.user_id.clone(),
            login: user.login.clone(),
            display_name: user.display_name.clone(),
            color: user.color.clone(),
        }
    }
}

pub fn format_map_key(provider: &str, user_id: &str) -> String {
    format!("{provider}:{user_id}")
}

pub fn format_alias_key(provider: &str, login_lower: &str) -> String {
    format!("{provider}:{login_lower}")
}

pub fn parse_scoped_key(key: &str) -> Option<(&str, &str)> {
    let (provider, rest) = key.split_once(':')?;
    if provider.is_empty() || rest.is_empty() {
        return None;
    }
    Some((provider, rest))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ObserveChange {
    pub any: bool,
    pub synced: bool,
}

impl ObserveChange {
    pub fn merge(&mut self, other: Self) {
        self.any |= other.any;
        self.synced |= other.synced;
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct UserState {
    pub user_id: String,
    pub login: String,
    pub display_name: String,
    pub color: Option<String>,
    pub profile_image_url: Option<String>,
    pub profile_url: Option<String>,
    pub badges: HashMap<String, Vec<Arc<BadgeRef>>>,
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
    pending_upserts: HashSet<String>,
    pending_removed: HashSet<String>,
    pending_aliases: HashMap<String, Option<String>>,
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
            pending_upserts: HashSet::new(),
            pending_removed: HashSet::new(),
            pending_aliases: HashMap::new(),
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
                    * (std::mem::size_of::<String>() + std::mem::size_of::<Vec<Arc<BadgeRef>>>());
            stats.channel_entries += entry.channels.len();
            for channel_id in entry.channels.keys() {
                estimated += channel_id.capacity();
            }
            stats.badge_buckets += user.badges.len();
            for (channel_id, badges) in &user.badges {
                estimated += channel_id.capacity();
                let badge_bytes = super::store::estimated_badge_vec_bytes(badges.capacity());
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

    pub fn observe_profile(&mut self, profile: UserProfile, started: u64) -> ObserveChange {
        let newer = self
            .users
            .get(&profile.user_id)
            .filter(|entry| entry.observed > started);
        let (login, name) = newer
            .map(|entry| (entry.user.login.clone(), entry.user.display_name.clone()))
            .unwrap_or((profile.login, profile.display_name));
        let mut outcome = self.record(&profile.user_id, &login, &name, None, true, None);
        if let Some(entry) = self.users.get_mut(&profile.user_id) {
            if entry.user.profile_image_url != profile.profile_image_url {
                entry.user.profile_image_url = profile.profile_image_url;
                outcome.any = true;
            }
        }
        outcome
    }

    pub fn get_synced(&self, user_id: &str) -> Option<SyncedUserState> {
        self.users
            .get(user_id)
            .map(|entry| SyncedUserState::from(&entry.user))
    }

    pub fn resolve_login(&self, login_lower: &str) -> Option<&str> {
        self.logins.get(login_lower).map(String::as_str)
    }

    pub fn drain_pending_changes(&mut self, provider: &str, out: &mut MapChangeSet) {
        out.upserted.reserve(self.pending_upserts.len());
        for user_id in self.pending_upserts.drain() {
            out.upserted.push(format_map_key(provider, &user_id));
        }
        out.removed.reserve(self.pending_removed.len());
        for user_id in self.pending_removed.drain() {
            out.removed.push(format_map_key(provider, &user_id));
        }
        out.aliases.reserve(self.pending_aliases.len());
        for (login, target) in self.pending_aliases.drain() {
            out.aliases.push((
                format_alias_key(provider, &login),
                target.map(|id| format_map_key(provider, &id)),
            ));
        }
    }

    fn note_upserted(&mut self, user_id: &str) {
        self.pending_removed.remove(user_id);
        self.pending_upserts.insert(user_id.to_owned());
    }

    fn note_removed(&mut self, user_id: &str) {
        self.pending_upserts.remove(user_id);
        self.pending_removed.insert(user_id.to_owned());
    }

    fn note_alias_bound(&mut self, login_lower: &str, user_id: &str) {
        self.pending_aliases
            .insert(login_lower.to_owned(), Some(user_id.to_owned()));
    }

    fn note_alias_removed(&mut self, login_lower: &str) {
        self.pending_aliases.insert(login_lower.to_owned(), None);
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

    pub fn observe_room_broadcaster(&mut self, info: &ChatRoomInfo) -> ObserveChange {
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

    pub fn observe(&mut self, entry: &ChatTimelineEntry) -> ObserveChange {
        let mut outcome = ObserveChange::default();
        match entry {
            ChatTimelineEntry::Chat(message) => {
                let channel_id = Some(message.broadcaster_user_id.as_str());
                outcome.merge(self.record(
                    &message.broadcaster_user_id,
                    &message.broadcaster_user_login,
                    &message.broadcaster_user_name,
                    None,
                    true,
                    channel_id,
                ));
                outcome.merge(self.record(
                    &message.chatter_user_id,
                    &message.chatter_user_login,
                    &message.chatter_user_name,
                    Some(&message.color),
                    true,
                    channel_id,
                ));
                for fragment in &message.fragments {
                    if let Fragment::Mention(mention) = fragment {
                        if let Some(id) = &mention.user_id {
                            outcome.merge(self.record(
                                id,
                                &mention.login,
                                mention.display_name.as_deref().unwrap_or(""),
                                None,
                                true,
                                channel_id,
                            ));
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
                        outcome.any = true;
                    }
                }
            }
            ChatTimelineEntry::System(message) => {
                let channel_id = Some(message.broadcaster_user_id.as_str());
                outcome.merge(self.record(
                    &message.broadcaster_user_id,
                    &message.broadcaster_user_login,
                    &message.broadcaster_user_name,
                    None,
                    true,
                    channel_id,
                ));
                for segment in &message.segments {
                    if let SystemMessageSegment::User {
                        user_id,
                        login,
                        display_name,
                    } = segment
                    {
                        outcome.merge(self.record(
                            user_id,
                            login,
                            display_name,
                            None,
                            false,
                            channel_id,
                        ));
                    }
                }
            }
        }
        outcome
    }

    fn record(
        &mut self,
        id: &str,
        login: &str,
        name: &str,
        color: Option<&str>,
        authoritative: bool,
        channel_id: Option<&str>,
    ) -> ObserveChange {
        if id.is_empty() || login.is_empty() {
            return ObserveChange::default();
        }
        let mut outcome = ObserveChange::default();
        let login_lower = login.to_ascii_lowercase();
        if let Some(owner) = self
            .logins
            .get(&login_lower)
            .filter(|owner| owner.as_str() != id)
            .cloned()
        {
            if let Some(entry) = self.users.remove(&owner) {
                self.recency.remove(&entry.observed);
                self.note_removed(&owner);
                outcome.any = true;
                outcome.synced = true;
            }
            self.logins.remove(&login_lower);
            self.note_alias_removed(&login_lower);
        }

        self.clock += 1;
        let now = self.clock;
        let channel_id = channel_id.filter(|ch| !ch.is_empty());

        if let Some(entry) = self.users.get_mut(id) {
            self.recency.remove(&entry.observed);
            entry.observed = now;
            self.recency.insert(now, id.to_owned());

            if let Some(ch) = channel_id {
                if let Some(slot) = entry.channels.get_mut(ch) {
                    *slot = now;
                } else {
                    entry.channels.insert(ch.to_owned(), now);
                }
            }

            let mut entry_synced = false;
            let login_changed = entry.user.login != login_lower;
            if login_changed {
                let old_login = std::mem::replace(&mut entry.user.login, login_lower.clone());
                if self.logins.get(&old_login).is_some_and(|owner| owner == id) {
                    self.logins.remove(&old_login);
                    self.pending_aliases.insert(old_login, None);
                }
                self.logins.insert(login_lower.clone(), id.to_owned());
                self.pending_aliases
                    .insert(login_lower.clone(), Some(id.to_owned()));
                outcome.any = true;
                entry_synced = true;
            } else if !self.logins.contains_key(&login_lower) {
                self.logins.insert(login_lower.clone(), id.to_owned());
                self.pending_aliases
                    .insert(login_lower.clone(), Some(id.to_owned()));
            }

            if let Some(resolve) = &self.profile_url {
                if login_changed || entry.user.profile_url.is_none() {
                    let next_url = resolve(&entry.user.login);
                    if entry.user.profile_url != next_url {
                        entry.user.profile_url = next_url;
                        outcome.any = true;
                    }
                }
            }

            if !name.trim().is_empty()
                && (authoritative
                    || !name.eq_ignore_ascii_case(&entry.user.login)
                    || entry
                        .user
                        .display_name
                        .eq_ignore_ascii_case(&entry.user.login))
                && entry.user.display_name != name
            {
                entry.user.display_name = name.to_owned();
                outcome.any = true;
                entry_synced = true;
            }

            if let Some(color) = color {
                if entry.user.color.as_deref() != Some(color) {
                    entry.user.color = Some(color.to_owned());
                    outcome.any = true;
                    entry_synced = true;
                }
            }

            if entry_synced {
                outcome.synced = true;
                self.note_upserted(id);
            }
        } else {
            let display_name = if !name.trim().is_empty() {
                name.to_owned()
            } else {
                login_lower.clone()
            };
            let profile_url = self
                .profile_url
                .as_ref()
                .and_then(|resolve| resolve(&login_lower));
            let mut channels = HashMap::new();
            if let Some(ch) = channel_id {
                channels.insert(ch.to_owned(), now);
            }
            self.recency.insert(now, id.to_owned());
            self.logins.insert(login_lower.clone(), id.to_owned());
            self.users.insert(
                id.to_owned(),
                Entry {
                    user: UserState {
                        user_id: id.to_owned(),
                        login: login_lower.clone(),
                        display_name,
                        color: color.map(str::to_owned),
                        profile_image_url: None,
                        profile_url,
                        badges: HashMap::new(),
                    },
                    observed: now,
                    channels,
                },
            );
            self.note_upserted(id);
            self.note_alias_bound(&login_lower, id);
            outcome.any = true;
            outcome.synced = true;
        }

        while self.users.len() > self.limit {
            let Some((_, evicted)) = self.recency.pop_first() else {
                break;
            };
            if let Some(entry) = self.users.remove(&evicted) {
                if self.logins.get(&entry.user.login) == Some(&evicted) {
                    self.logins.remove(&entry.user.login);
                    self.note_alias_removed(&entry.user.login);
                }
                self.note_removed(&evicted);
                outcome.any = true;
                outcome.synced = true;
            }
        }
        outcome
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
        first.badges = vec![Arc::new(BadgeRef {
            set_id: "moderator".into(),
            id: "1".into(),
            info: String::new(),
            badge: Default::default(),
        })];
        let initial = directory.observe(&ChatTimelineEntry::Chat(first.clone()));
        assert!(initial.any);
        assert!(initial.synced);
        // Identical repeat message suppresses no-op update.
        assert_eq!(
            directory.observe(&ChatTimelineEntry::Chat(first)),
            ObserveChange::default()
        );
        assert_eq!(
            directory.get(Some("1"), "1").unwrap().badges["a"][0].set_id,
            "moderator"
        );
        assert!(!directory
            .get(Some("1"), "1")
            .unwrap()
            .badges
            .contains_key("b"));
        // New channel introduces broadcaster "b" (synced) and updates chatter's badges for channel "b".
        let second = directory.observe(&ChatTimelineEntry::Chat(message("b", "two", "1", "Maya")));
        assert!(second.any);
        assert!(second.synced);
        assert_eq!(directory.get(Some("1"), "1").unwrap().badges["a"].len(), 1);
        assert!(directory.get(Some("1"), "1").unwrap().badges["b"].is_empty());

        // Badge-only change on already-known broadcaster & chatter notifies user cards (`any`),
        // without producing a main-window synced delta (`!synced`).
        let mut drained = MapChangeSet::default();
        directory.drain_pending_changes("twitch", &mut drained);
        let badge_only =
            directory.observe(&ChatTimelineEntry::Chat(message("a", "three", "1", "Maya")));
        assert!(badge_only.any);
        assert!(!badge_only.synced);
        let mut after_badge_only = MapChangeSet::default();
        directory.drain_pending_changes("twitch", &mut after_badge_only);
        assert!(after_badge_only.is_empty());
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
        assert!(directory.observe(&ChatTimelineEntry::Chat(incoming)).any);
        let profile_change = directory.observe_profile(
            UserProfile {
                user_id: "1".into(),
                login: "stale".into(),
                display_name: "Stale".into(),
                profile_image_url: Some("https://example.com/avatar.png".into()),
            },
            started,
        );
        // Avatar-only enrichment updates user cards (`any`) without emitting a slim synced delta.
        assert!(profile_change.any);
        assert!(!profile_change.synced);
        // Repeat identical profile observation is a no-op.
        assert_eq!(
            directory.observe_profile(
                UserProfile {
                    user_id: "1".into(),
                    login: "stale".into(),
                    display_name: "Stale".into(),
                    profile_image_url: Some("https://example.com/avatar.png".into()),
                },
                started,
            ),
            ObserveChange::default()
        );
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
        use crate::chat::{ChatEngine, FeedScope, UserDirectoryPublishEvent};
        let published = Arc::new(Mutex::new(Vec::<UserDirectoryPublishEvent>::new()));
        let sink = published.clone();
        let engine = ChatEngine::with_user_publisher(
            Default::default(),
            Some(Arc::new(move |event| {
                sink.lock().unwrap().push(event);
                Default::default()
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
            let events = published.lock().unwrap();
            assert_eq!(events.len(), 1);
            match &events[0] {
                UserDirectoryPublishEvent::Delta(changes) => {
                    assert_eq!(changes.upserted, vec!["twitch:1".to_string()]);
                    assert!(changes.removed.is_empty());
                    assert_eq!(
                        changes.aliases,
                        vec![("twitch:maya".to_string(), Some("twitch:1".to_string()))]
                    );
                }
                other => panic!("expected Delta, got {other:?}"),
            }
        }
        let synced = engine.synced_users_many(&["twitch:1"]);
        assert_eq!(synced["twitch:1"].display_name, "마야");
        assert_eq!(
            engine.resolve_user_aliases(&["twitch:MAYA"]),
            HashMap::from([("twitch:MAYA".to_string(), "twitch:1".to_string())])
        );
        assert_eq!(
            engine
                .cached_user_for(crate::chat::ProviderId::TWITCH, None, "MAYA")
                .unwrap()
                .profile_url
                .as_deref(),
            Some("https://www.twitch.tv/maya")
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
        let events = published.lock().unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[1], UserDirectoryPublishEvent::Reset);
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
        use crate::chat::{ChatEngine, FeedEvent, FeedScope, UserDirectoryPublishEvent};
        let published = Arc::new(Mutex::new(Vec::<UserDirectoryPublishEvent>::new()));
        let sink = published.clone();
        let engine = ChatEngine::with_user_publisher(
            Default::default(),
            Some(Arc::new(move |event| {
                sink.lock().unwrap().push(event);
                Default::default()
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
            let events = published.lock().unwrap();
            assert_eq!(events.len(), 1);
            match &events[0] {
                UserDirectoryPublishEvent::Delta(changes) => {
                    assert!(changes.upserted.contains(&"twitch:maya".to_string()));
                    assert!(changes.upserted.contains(&"twitch:roomb".to_string()));
                }
                other => panic!("expected Delta, got {other:?}"),
            }
            assert_eq!(
                engine.synced_users_many(&["twitch:maya"])["twitch:maya"].display_name,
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
        assert!(
            cache
                .record("1", "maya", "마야", Some("#123456"), true, None)
                .synced
        );
        assert_eq!(
            cache.record("1", "maya", "maya", None, false, None),
            ObserveChange::default()
        );
        assert_eq!(cache.by_login("MAYA").unwrap().display_name, "마야");
        assert_eq!(
            cache.by_login("maya").unwrap().color.as_deref(),
            Some("#123456")
        );
        assert!(
            cache
                .record("1", "maya", "Maya", Some(""), true, None)
                .synced
        );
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
        assert!(cache.record("1", "one", "One", None, true, None).synced);
        assert_eq!(
            cache.by_login("one").unwrap().profile_url.as_deref(),
            Some("https://www.twitch.tv/one")
        );
        assert!(cache.record("2", "two", "Two", None, true, None).synced);
        let mut drained = MapChangeSet::default();
        cache.drain_pending_changes("twitch", &mut drained);

        // Login rename emits old alias removal + new alias binding + upsert.
        assert!(
            cache
                .record("1", "renamed", "Renamed", None, true, None)
                .synced
        );
        let mut rename_delta = MapChangeSet::default();
        cache.drain_pending_changes("twitch", &mut rename_delta);
        assert_eq!(rename_delta.upserted, vec!["twitch:1".to_string()]);
        assert!(rename_delta.removed.is_empty());
        let alias_map: HashMap<_, _> = rename_delta.aliases.into_iter().collect();
        assert_eq!(alias_map.get("twitch:one"), Some(&None));
        assert_eq!(
            alias_map.get("twitch:renamed"),
            Some(&Some("twitch:1".to_string()))
        );
        assert!(cache.by_login("one").is_none());
        assert_eq!(
            cache.by_login("renamed").unwrap().profile_url.as_deref(),
            Some("https://www.twitch.tv/renamed")
        );

        // Exceeding limit evicts user 2 + unlinks alias "two".
        assert!(cache.record("3", "three", "Three", None, true, None).synced);
        let mut evict_delta = MapChangeSet::default();
        cache.drain_pending_changes("twitch", &mut evict_delta);
        assert_eq!(evict_delta.upserted, vec!["twitch:3".to_string()]);
        assert_eq!(evict_delta.removed, vec!["twitch:2".to_string()]);
        let alias_map: HashMap<_, _> = evict_delta.aliases.into_iter().collect();
        assert_eq!(alias_map.get("twitch:two"), Some(&None));
        assert_eq!(
            alias_map.get("twitch:three"),
            Some(&Some("twitch:3".to_string()))
        );
        assert!(cache.by_login("two").is_none());
        assert_eq!(cache.by_login("RENAMED").unwrap().user_id, "1");

        // Login takeover removes previous owner "1" and rebinds "renamed" to "4".
        assert!(
            cache
                .record("4", "renamed", "Other", None, true, None)
                .synced
        );
        let mut takeover_delta = MapChangeSet::default();
        cache.drain_pending_changes("twitch", &mut takeover_delta);
        assert_eq!(takeover_delta.upserted, vec!["twitch:4".to_string()]);
        assert_eq!(takeover_delta.removed, vec!["twitch:1".to_string()]);
        let alias_map: HashMap<_, _> = takeover_delta.aliases.into_iter().collect();
        assert_eq!(
            alias_map.get("twitch:renamed"),
            Some(&Some("twitch:4".to_string()))
        );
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
        assert_eq!(
            directory.observe(&ChatTimelineEntry::Chat(message(
                "room_a", "7", "maya", "마야",
            ))),
            ObserveChange::default()
        );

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
        assert_eq!(changed, ObserveChange::default());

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
        assert!(fresh.synced);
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
        msg.badges = vec![Arc::new(BadgeRef {
            set_id: "moderator".into(),
            id: "1".into(),
            info: String::new(),
            badge: Arc::new(crate::badgemanager::Badge {
                set_id: "moderator".into(),
                id: "1".into(),
                image_url_1x: "https://static-cdn.jtvnw.net/badges/v1/mod/1".into(),
                image_url_2x: "https://static-cdn.jtvnw.net/badges/v1/mod/2".into(),
                image_url_4x: "https://static-cdn.jtvnw.net/badges/v1/mod/3".into(),
                title: "Moderator".into(),
                description: "Channel Moderator".into(),
            }),
        })];
        directory.observe(&ChatTimelineEntry::Chat(msg));

        let stats = directory.diagnostics();
        assert_eq!(stats.entries, 2); // broadcaster + chatter
        assert_eq!(stats.logins, 2);
        assert_eq!(stats.recency, 2);
        assert_eq!(stats.badge_buckets, 1);
        assert_eq!(stats.badge_refs, 1);
        assert_eq!(stats.badge_bytes, std::mem::size_of::<Arc<BadgeRef>>());
        assert!(stats.estimated_bytes > stats.badge_bytes);
    }
}
