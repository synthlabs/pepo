use crate::types::ChatCollectionPolicy;
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

pub const STEADY_ROOMS: usize = 50;
pub const MAX_ROOMS: usize = STEADY_ROOMS + 1;

#[derive(Clone, Default)]
pub struct Membership {
    pub followed: HashMap<String, bool>,
    pub lingering: HashSet<String>,
    pub foreground: HashSet<String>,
    pub selected: HashSet<String>,
    pub unavailable: HashSet<String>,
    opened: HashMap<String, u64>,
    recent: VecDeque<String>,
    sequence: u64,
}

impl Membership {
    pub fn open(&mut self, login: &str) {
        if self.foreground.insert(login.to_owned()) {
            self.sequence += 1;
            self.opened.insert(login.to_owned(), self.sequence);
            self.recent.retain(|room| room != login);
            self.lingering.remove(login);
        }
    }

    pub fn close(&mut self, login: &str, record_recent: bool, recent_limit: Option<usize>) {
        if self.foreground.remove(login) {
            self.opened.remove(login);
            if record_recent {
                self.recent.retain(|room| room != login);
                self.recent.push_front(login.to_owned());
                self.lingering.insert(login.to_owned());
                while recent_limit.is_some_and(|limit| self.recent.len() > limit) {
                    if let Some(expired) = self.recent.pop_back() {
                        self.lingering.remove(&expired);
                    }
                }
            }
        }
    }

    pub fn clear_recent(&mut self) {
        self.recent.clear();
        self.lingering.clear();
    }

    pub fn intended(&self, policy: ChatCollectionPolicy) -> HashSet<String> {
        let mut candidates = self.foreground.clone();
        if policy.recent {
            candidates.extend(self.lingering.iter().cloned());
        }
        if policy.live || policy.offline {
            candidates.extend(
                self.followed
                    .iter()
                    .filter(|(_, live)| (**live && policy.live) || (!**live && policy.offline))
                    .map(|(login, _)| login.clone()),
            );
        }
        candidates
    }

    pub fn ranked(&self, policy: ChatCollectionPolicy) -> Vec<String> {
        let mut candidates = self.intended(policy);
        candidates.retain(|login| !self.unavailable.contains(login));
        let mut candidates: Vec<_> = candidates.into_iter().collect();
        candidates.sort_by_key(|login| {
            let (priority, recency) = if self.foreground.contains(login) {
                (0u8, u64::MAX - self.opened.get(login).copied().unwrap_or(0))
            } else if policy.recent && self.lingering.contains(login) {
                (
                    1u8,
                    self.recent
                        .iter()
                        .position(|room| room == login)
                        .unwrap_or(usize::MAX) as u64,
                )
            } else if policy.live && self.followed.get(login).copied() == Some(true) {
                (2u8, 0)
            } else {
                (3u8, 0)
            };
            (
                priority,
                recency,
                !self.selected.contains(login),
                login.clone(),
            )
        });
        candidates
    }

    pub fn displaced(&mut self, login: &str) {
        self.selected.remove(login);
    }

    pub fn would_admit(&self, login: &str, policy: ChatCollectionPolicy, limit: usize) -> bool {
        self.ranked(policy)
            .iter()
            .take(limit)
            .any(|candidate| candidate == login)
    }
}

#[derive(Default)]
pub struct JoinLimiter {
    attempts: VecDeque<Instant>,
}

impl JoinLimiter {
    pub fn acquire(&mut self, now: Instant) -> bool {
        while self
            .attempts
            .front()
            .is_some_and(|t| now.duration_since(*t) >= Duration::from_secs(10))
        {
            self.attempts.pop_front();
        }
        if self.attempts.len() >= 20 {
            return false;
        }
        self.attempts.push_back(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collection_combinations_rank_with_fixed_priority_and_deduplicate_overlaps() {
        let mut m = Membership::default();
        m.followed.insert("live_followed".into(), true);
        m.followed.insert("offline_followed".into(), false);
        m.followed.insert("recent_offline_followed".into(), false);
        m.followed.insert("recent_live_followed".into(), true);
        m.followed.insert("open_live".into(), true);

        m.open("recent_offline_followed");
        m.close("recent_offline_followed", true, Some(STEADY_ROOMS));
        m.open("recent_unfollowed");
        m.close("recent_unfollowed", true, Some(STEADY_ROOMS));
        m.open("recent_live_followed");
        m.close("recent_live_followed", true, Some(STEADY_ROOMS));
        m.open("open_live");

        let policy = |recent, live, offline| ChatCollectionPolicy {
            recent,
            live,
            offline,
        };

        assert_eq!(m.ranked(policy(false, false, false)), ["open_live"]);
        assert_eq!(
            m.ranked(policy(true, false, false)),
            [
                "open_live",
                "recent_live_followed",
                "recent_unfollowed",
                "recent_offline_followed",
            ]
        );
        assert_eq!(
            m.ranked(policy(false, true, false)),
            ["open_live", "live_followed", "recent_live_followed"]
        );
        assert_eq!(
            m.ranked(policy(false, false, true)),
            ["open_live", "offline_followed", "recent_offline_followed"]
        );
        assert_eq!(
            m.ranked(policy(true, true, false)),
            [
                "open_live",
                "recent_live_followed",
                "recent_unfollowed",
                "recent_offline_followed",
                "live_followed",
            ]
        );
        assert_eq!(
            m.ranked(policy(true, false, true)),
            [
                "open_live",
                "recent_live_followed",
                "recent_unfollowed",
                "recent_offline_followed",
                "offline_followed",
            ]
        );
        assert_eq!(
            m.ranked(policy(false, true, true)),
            [
                "open_live",
                "live_followed",
                "recent_live_followed",
                "offline_followed",
                "recent_offline_followed",
            ]
        );
        assert_eq!(
            m.ranked(policy(true, true, true)),
            [
                "open_live",
                "recent_live_followed",
                "recent_unfollowed",
                "recent_offline_followed",
                "live_followed",
                "offline_followed",
            ]
        );

        m.displaced("recent_unfollowed");
        assert!(m
            .intended(policy(true, false, false))
            .contains("recent_unfollowed"));
    }

    #[test]
    fn recent_recording_only_tracks_when_enabled_and_clears_on_disable() {
        let mut m = Membership::default();
        m.open("ignored");
        m.close("ignored", false, Some(STEADY_ROOMS));
        assert!(m.lingering.is_empty());

        m.open("recorded");
        m.close("recorded", true, Some(STEADY_ROOMS));
        assert!(m.lingering.contains("recorded"));

        m.clear_recent();
        assert!(m.lingering.is_empty());
        assert_eq!(m.ranked(ChatCollectionPolicy::ALL), Vec::<String>::new());
    }

    #[test]
    fn live_offline_transitions_update_eligibility_and_priority() {
        let mut m = Membership::default();
        m.followed.insert("alpha".into(), false);
        m.followed.insert("beta".into(), true);

        let live_only = ChatCollectionPolicy {
            recent: false,
            live: true,
            offline: false,
        };
        assert_eq!(m.ranked(live_only), ["beta"]);
        assert_eq!(m.ranked(ChatCollectionPolicy::ALL), ["beta", "alpha"]);

        m.followed.insert("alpha".into(), true);
        m.followed.insert("beta".into(), false);
        assert_eq!(m.ranked(live_only), ["alpha"]);
        assert_eq!(m.ranked(ChatCollectionPolicy::ALL), ["alpha", "beta"]);
    }

    #[test]
    fn newest_openings_win_and_shared_opens_keep_their_position() {
        let mut m = Membership::default();
        for i in 0..51 {
            m.open(&format!("room{i:03}"));
        }
        m.open("room000");
        let rooms = m.ranked(ChatCollectionPolicy::OPEN_ONLY);
        assert_eq!(rooms[0], "room050");
        assert!(!m.would_admit("room000", ChatCollectionPolicy::OPEN_ONLY, STEADY_ROOMS));
        assert!(m.would_admit("room050", ChatCollectionPolicy::OPEN_ONLY, STEADY_ROOMS));
        assert_eq!(STEADY_ROOMS * ROOM_STREAMS + 1, 251);
        assert_eq!(MAX_ROOMS * ROOM_STREAMS + 1, 256);
    }
    const ROOM_STREAMS: usize = 5;

    #[test]
    fn recent_closed_records_are_bounded_and_keep_latest_closing_first() {
        let mut m = Membership::default();
        let recent_only = ChatCollectionPolicy {
            recent: true,
            live: false,
            offline: false,
        };
        for i in 0..60 {
            let login = format!("room{i:03}");
            m.open(&login);
            m.close(&login, true, Some(STEADY_ROOMS));
        }
        assert_eq!(m.lingering.len(), 50);
        assert_eq!(m.ranked(recent_only)[0], "room059");
        assert!(!m.lingering.contains("room009"));
        m.open("room010");
        m.close("room010", true, Some(STEADY_ROOMS));
        assert_eq!(m.ranked(recent_only)[0], "room010");
    }

    #[test]
    fn foreground_and_recent_preempt_followed_tiers_and_existing_members_win_same_tier_ties() {
        let mut m = Membership::default();
        for i in 0..60 {
            m.followed.insert(format!("live{i:03}"), true);
            m.followed.insert(format!("offline{i:03}"), false);
        }
        m.selected.insert("live059".into());
        m.selected.insert("offline059".into());
        m.open("recent_visitor");
        m.close("recent_visitor", true, Some(STEADY_ROOMS));
        m.open("open_visitor");
        let rooms: Vec<_> = m
            .ranked(ChatCollectionPolicy::ALL)
            .into_iter()
            .take(STEADY_ROOMS)
            .collect();
        assert_eq!(rooms[0], "open_visitor");
        assert_eq!(rooms[1], "recent_visitor");
        assert_eq!(rooms[2], "live059");
        assert_eq!(rooms.len(), 50);
        assert!(!rooms.contains(&"offline059".to_owned()));

        let offline_only = ChatCollectionPolicy {
            recent: false,
            live: false,
            offline: true,
        };
        let offline_rooms = m.ranked(offline_only);
        assert_eq!(offline_rooms[0], "open_visitor");
        assert_eq!(offline_rooms[1], "offline059");
    }

    #[test]
    fn unavailable_rooms_release_admission_priority_without_erasing_recency() {
        let mut m = Membership::default();
        let recent_only = ChatCollectionPolicy {
            recent: true,
            live: false,
            offline: false,
        };
        for i in 0..51 {
            let login = format!("room{i:03}");
            m.open(&login);
            m.close(&login, true, Some(STEADY_ROOMS));
        }
        m.unavailable.insert("room050".into());
        assert_eq!(m.ranked(recent_only).len(), 49);
        assert!(m.intended(recent_only).contains("room050"));
        m.unavailable.clear();
        assert_eq!(m.ranked(recent_only)[0], "room050");
    }

    #[test]
    fn sliding_window_includes_retries_and_reconnects() {
        let mut limiter = JoinLimiter::default();
        let start = Instant::now();
        for _ in 0..20 {
            assert!(limiter.acquire(start));
        }
        assert!(!limiter.acquire(start + Duration::from_millis(9999)));
        assert!(limiter.acquire(start + Duration::from_secs(10)));
    }
}
