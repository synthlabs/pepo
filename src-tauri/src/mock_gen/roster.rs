use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};

use rand::rngs::StdRng;
use rand::RngExt;

use super::names::{generate_identity, pick_badges};
use super::{BadgeSpec, ChatterConfig, GeneratedChatter, RosterConfig};

const DEFAULT_USER_ID_PREFIX: &str = "mock-user-";
const MAX_RETIRED_LOOKUP: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ChatterIdentity {
    pub user_id: String,
    pub login: String,
    pub display_name: String,
    pub color: String,
}

struct ChatterPoolInner {
    user_id_prefix: String,
    next_user_id: u64,
    identities: Vec<ChatterIdentity>,
    reserved_user_ids: HashSet<String>,
    reserved_logins: HashSet<String>,
}

pub(crate) struct ChatterPool {
    inner: Mutex<ChatterPoolInner>,
}

impl ChatterPool {
    pub fn default_isolated() -> Self {
        Self::with_reserved(
            DEFAULT_USER_ID_PREFIX,
            std::iter::empty::<String>(),
            std::iter::empty::<String>(),
        )
    }

    pub fn with_reserved(
        user_id_prefix: impl Into<String>,
        reserved_user_ids: impl IntoIterator<Item = String>,
        reserved_logins: impl IntoIterator<Item = String>,
    ) -> Self {
        let mut ids = HashSet::new();
        for id in reserved_user_ids {
            let trimmed = id.trim();
            if !trimmed.is_empty() {
                ids.insert(trimmed.to_owned());
            }
        }
        let mut logins = HashSet::new();
        for login in reserved_logins {
            let normalized = login.trim().to_ascii_lowercase();
            if !normalized.is_empty() {
                logins.insert(normalized);
            }
        }
        Self {
            inner: Mutex::new(ChatterPoolInner {
                user_id_prefix: user_id_prefix.into(),
                next_user_id: 1,
                identities: Vec::new(),
                reserved_user_ids: ids,
                reserved_logins: logins,
            }),
        }
    }

    pub fn acquire_or_mint(
        &self,
        exclude_user_ids: &HashSet<String>,
        reuse_chance: f64,
        chatter_config: &ChatterConfig,
        rng: &mut StdRng,
    ) -> ChatterIdentity {
        let mut inner = self.inner.lock().unwrap();
        let reuse_chance = reuse_chance.clamp(0.0, 1.0);
        if reuse_chance > 0.0 && !inner.identities.is_empty() {
            let eligible: Vec<usize> = inner
                .identities
                .iter()
                .enumerate()
                .filter_map(|(idx, identity)| {
                    (!exclude_user_ids.contains(&identity.user_id)).then_some(idx)
                })
                .collect();
            if !eligible.is_empty() && rng.random_bool(reuse_chance) {
                let idx = eligible[rng.random_range(0..eligible.len())];
                return inner.identities[idx].clone();
            }
        }

        let user_id = loop {
            let candidate = format!("{}{}", inner.user_id_prefix, inner.next_user_id);
            inner.next_user_id += 1;
            if !inner.reserved_user_ids.contains(&candidate) {
                break candidate;
            }
        };

        let identity = generate_identity(user_id, &inner.reserved_logins, chatter_config, rng);
        inner.reserved_user_ids.insert(identity.user_id.clone());
        inner.reserved_logins.insert(identity.login.clone());
        inner.identities.push(identity.clone());
        identity
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.inner.lock().unwrap().identities.len()
    }
}

#[derive(Clone, Debug)]
pub(crate) struct RecordedMessage {
    pub message_id: String,
    pub author_id: String,
    pub author_login: String,
    pub author_name: String,
}

#[derive(Clone, Debug)]
pub(crate) struct MentionTarget {
    pub login: String,
    pub user_id: Option<String>,
    pub display_name: Option<String>,
}

pub(crate) struct ChatterRoster {
    pool: Arc<ChatterPool>,
    chatters: Vec<GeneratedChatter>,
    retired_chatters: HashMap<String, GeneratedChatter>,
    retired_order: VecDeque<String>,
    seen_user_ids: HashSet<String>,
    active_logins: HashSet<String>,
    recent_messages: VecDeque<RecordedMessage>,
}

impl ChatterRoster {
    pub fn new(
        pool: Arc<ChatterPool>,
        roster_config: &RosterConfig,
        chatter_config: &ChatterConfig,
        badge_pool: &[BadgeSpec],
        rng: &mut StdRng,
    ) -> Self {
        let initial = roster_config.initial_size.max(1);
        let mut roster = Self {
            pool,
            chatters: Vec::with_capacity(initial),
            retired_chatters: HashMap::new(),
            retired_order: VecDeque::new(),
            seen_user_ids: HashSet::with_capacity(initial),
            active_logins: HashSet::with_capacity(initial),
            recent_messages: VecDeque::with_capacity(roster_config.recent_message_capacity),
        };
        for _ in 0..initial {
            roster.spawn_chatter(roster_config, chatter_config, badge_pool, rng);
        }
        roster
    }

    #[allow(dead_code, reason = "inspection API for tests and callers")]
    pub fn chatters(&self) -> &[GeneratedChatter] {
        &self.chatters
    }

    pub fn chatter_by_id(&self, user_id: &str) -> Option<&GeneratedChatter> {
        self.chatters
            .iter()
            .find(|c| c.user_id == user_id)
            .or_else(|| self.retired_chatters.get(user_id))
    }

    fn spawn_chatter(
        &mut self,
        roster_config: &RosterConfig,
        chatter_config: &ChatterConfig,
        badge_pool: &[BadgeSpec],
        rng: &mut StdRng,
    ) -> &GeneratedChatter {
        let identity = self.pool.acquire_or_mint(
            &self.seen_user_ids,
            roster_config.shared_pool_reuse_chance,
            chatter_config,
            rng,
        );
        let badges = pick_badges(badge_pool, chatter_config, rng);
        let chatter = GeneratedChatter {
            user_id: identity.user_id,
            login: identity.login,
            display_name: identity.display_name,
            color: identity.color,
            badges,
        };
        self.seen_user_ids.insert(chatter.user_id.clone());
        self.active_logins.insert(chatter.login.clone());
        self.chatters.push(chatter);
        self.chatters.last().expect("just pushed chatter")
    }

    pub fn pick_speaker(
        &mut self,
        roster_config: &RosterConfig,
        chatter_config: &ChatterConfig,
        badge_pool: &[BadgeSpec],
        rng: &mut StdRng,
    ) -> GeneratedChatter {
        let max_size = roster_config.max_size.max(1);
        let new_chance = roster_config.new_chatter_chance.clamp(0.0, 1.0);
        if self.chatters.is_empty()
            || (self.chatters.len() < max_size && new_chance > 0.0 && rng.random_bool(new_chance))
        {
            return self
                .spawn_chatter(roster_config, chatter_config, badge_pool, rng)
                .clone();
        }

        let len = self.chatters.len();
        if len == 1 {
            return self.chatters[0].clone();
        }

        let regulars = (len / 4).max(1).min(len - 1);
        let bias = roster_config.regular_bias.clamp(0.0, 1.0);
        let idx = if rng.random_bool(bias) {
            rng.random_range(0..regulars)
        } else {
            rng.random_range(regulars..len)
        };
        self.chatters[idx].clone()
    }

    pub fn record_message(
        &mut self,
        message_id: &str,
        speaker: &GeneratedChatter,
        capacity: usize,
    ) {
        if capacity == 0 {
            return;
        }
        while self.recent_messages.len() >= capacity {
            self.recent_messages.pop_front();
        }
        self.recent_messages.push_back(RecordedMessage {
            message_id: message_id.to_owned(),
            author_id: speaker.user_id.clone(),
            author_login: speaker.login.clone(),
            author_name: speaker.display_name.clone(),
        });
    }

    pub fn pick_mention_target(
        &self,
        speaker_id: &str,
        viewer_login: Option<&str>,
        viewer_chance: f64,
        rng: &mut StdRng,
    ) -> Option<MentionTarget> {
        let viewer_chance = viewer_chance.clamp(0.0, 1.0);
        if let Some(viewer) = viewer_login.filter(|login| !login.trim().is_empty()) {
            if viewer_chance > 0.0 && rng.random_bool(viewer_chance) {
                return Some(MentionTarget {
                    login: viewer.trim().to_ascii_lowercase(),
                    user_id: None,
                    display_name: None,
                });
            }
        }

        let recent_candidates: Vec<&RecordedMessage> = self
            .recent_messages
            .iter()
            .filter(|m| m.author_id != speaker_id && self.active_logins.contains(&m.author_login))
            .collect();
        if !recent_candidates.is_empty() {
            let pick = recent_candidates[rng.random_range(0..recent_candidates.len())];
            return Some(MentionTarget {
                login: pick.author_login.clone(),
                user_id: Some(pick.author_id.clone()),
                display_name: Some(pick.author_name.clone()),
            });
        }

        let roster_candidates: Vec<&GeneratedChatter> = self
            .chatters
            .iter()
            .filter(|c| c.user_id != speaker_id)
            .collect();
        if !roster_candidates.is_empty() {
            let pick = roster_candidates[rng.random_range(0..roster_candidates.len())];
            return Some(MentionTarget {
                login: pick.login.clone(),
                user_id: Some(pick.user_id.clone()),
                display_name: Some(pick.display_name.clone()),
            });
        }

        viewer_login
            .filter(|login| !login.trim().is_empty())
            .map(|viewer| MentionTarget {
                login: viewer.trim().to_ascii_lowercase(),
                user_id: None,
                display_name: None,
            })
    }

    pub fn take_deletable_message(&mut self, rng: &mut StdRng) -> Option<RecordedMessage> {
        if self.recent_messages.is_empty() {
            return None;
        }
        let idx = rng.random_range(0..self.recent_messages.len());
        self.recent_messages.remove(idx)
    }

    pub fn pick_moderation_target(&self, rng: &mut StdRng) -> Option<GeneratedChatter> {
        let recent_ids: Vec<&str> = self
            .recent_messages
            .iter()
            .map(|m| m.author_id.as_str())
            .collect();
        if !recent_ids.is_empty() {
            let chosen_id = recent_ids[rng.random_range(0..recent_ids.len())];
            if let Some(chatter) = self.chatters.iter().find(|c| c.user_id == chosen_id) {
                return Some(chatter.clone());
            }
        }
        if self.chatters.is_empty() {
            return None;
        }
        let idx = rng.random_range(0..self.chatters.len());
        Some(self.chatters[idx].clone())
    }

    pub fn record_user_cleared(&mut self, user_id: &str) {
        self.recent_messages.retain(|m| m.author_id != user_id);
    }

    pub fn record_user_banned(&mut self, user_id: &str) {
        self.recent_messages.retain(|m| m.author_id != user_id);
        if let Some(pos) = self.chatters.iter().position(|c| c.user_id == user_id) {
            let removed = self.chatters.swap_remove(pos);
            self.active_logins.remove(&removed.login);
            self.retired_order.push_back(removed.user_id.clone());
            self.retired_chatters
                .insert(removed.user_id.clone(), removed);
            while self.retired_order.len() > MAX_RETIRED_LOOKUP {
                if let Some(expired) = self.retired_order.pop_front() {
                    self.retired_chatters.remove(&expired);
                }
            }
        }
    }

    pub fn record_chat_cleared(&mut self) {
        self.recent_messages.clear();
    }
}
