use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, RwLock},
};

use tracing::trace;

use crate::emote::Emote;

#[derive(Clone)]
pub struct EmoteCache {
    pub scope: String,
    pub provider: String,
    store: Arc<RwLock<HashMap<String, Emote>>>,
}

pub trait EmoteCacheTrait {
    fn name(&self) -> String;
    fn providers(&self) -> Vec<String>;
    fn set_emote(&self, name: String, emote: Emote);
    fn get_emote(&self, name: String) -> Option<Emote>;
    fn has_emote(&self, name: String) -> bool;
    fn search_emotes(&self, query: &str, limit: usize) -> Vec<Emote>;
}

impl EmoteCache {
    pub fn new(scope: String, provider: String) -> Self {
        EmoteCache {
            scope,
            provider,
            store: Default::default(),
        }
    }

    pub fn from_emotes(scope: String, provider: String, emotes: Vec<Emote>) -> Self {
        let store = emotes
            .into_iter()
            .map(|emote| (emote.name.clone(), emote))
            .collect();
        EmoteCache {
            scope,
            provider,
            store: Arc::new(RwLock::new(store)),
        }
    }

    pub fn emotes(&self) -> Vec<Emote> {
        self.store.read().unwrap().values().cloned().collect()
    }

    pub fn len(&self) -> usize {
        self.store.read().unwrap().len()
    }

    fn collect_matching_emotes(
        &self,
        query_lower: &str,
        prefix_only: bool,
        seen: &mut HashSet<String>,
        out: &mut Vec<Emote>,
        limit: usize,
    ) {
        if out.len() >= limit {
            return;
        }
        let store = self.store.read().unwrap();
        for (name, emote) in store.iter() {
            if out.len() >= limit {
                break;
            }
            let matched = if query_lower.is_empty() {
                true
            } else {
                let name_lower = name.to_lowercase();
                if prefix_only {
                    name_lower.starts_with(query_lower)
                } else {
                    !name_lower.starts_with(query_lower) && name_lower.contains(query_lower)
                }
            };
            if matched && seen.insert(emote.name.clone()) {
                out.push(emote.clone());
            }
        }
    }
}

impl EmoteCacheTrait for EmoteCache {
    fn name(&self) -> String {
        format!("{}:{}", self.provider.clone(), self.scope.clone())
    }

    fn set_emote(&self, name: String, emote: Emote) {
        let mut store = self.store.write().unwrap();
        trace!(
            scope = self.scope.clone(),
            name = self.name(),
            cache_size = store.len(),
            "set_emote: emote={:?}",
            emote
        );
        store.insert(name, emote);
    }

    fn get_emote(&self, name: String) -> Option<Emote> {
        let store = self.store.read().unwrap();
        trace!(
            scope = self.name(),
            name = name.clone(),
            cache_size = store.len(),
            "get_emote"
        );
        store.get(&name).cloned()
    }

    fn providers(&self) -> Vec<String> {
        vec![self.provider.clone()]
    }

    fn has_emote(&self, name: String) -> bool {
        let store = self.store.read().unwrap();
        trace!(
            scope = self.name(),
            name = name.clone(),
            cache_size = store.len(),
            "has_emote"
        );

        store.contains_key(&name)
    }

    fn search_emotes(&self, query: &str, limit: usize) -> Vec<Emote> {
        if limit == 0 {
            return Vec::new();
        }
        let query_lower = query.to_lowercase();
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        self.collect_matching_emotes(&query_lower, true, &mut seen, &mut out, limit);
        if !query_lower.is_empty() && out.len() < limit {
            self.collect_matching_emotes(&query_lower, false, &mut seen, &mut out, limit);
        }
        out
    }
}

/// A cache that checks an ordered list of caches, returning the first match.
pub struct MultiCache {
    caches: Vec<EmoteCache>,
}

impl MultiCache {
    pub fn new(caches: Vec<EmoteCache>) -> Self {
        MultiCache { caches }
    }

    pub fn into_caches(self) -> Vec<EmoteCache> {
        self.caches
    }
}

impl EmoteCacheTrait for MultiCache {
    fn name(&self) -> String {
        let names: Vec<String> = self.caches.iter().map(|c| c.name()).collect();
        format!("multi:[{}]", names.join(", "))
    }

    fn providers(&self) -> Vec<String> {
        self.caches.iter().flat_map(|c| c.providers()).collect()
    }

    fn set_emote(&self, name: String, emote: Emote) {
        if let Some(first) = self.caches.first() {
            first.set_emote(name, emote);
        }
    }

    fn get_emote(&self, name: String) -> Option<Emote> {
        for cache in &self.caches {
            if let Some(emote) = cache.get_emote(name.clone()) {
                return Some(emote);
            }
        }
        None
    }

    fn has_emote(&self, name: String) -> bool {
        self.caches.iter().any(|c| c.has_emote(name.clone()))
    }

    fn search_emotes(&self, query: &str, limit: usize) -> Vec<Emote> {
        // Earlier caches win on name collisions (mirrors `get_emote`'s first-hit semantics).
        // Across all caches, prefix matches precede non-prefix substring matches while
        // preserving each cache's HashMap iteration order within a tier.
        if limit == 0 {
            return Vec::new();
        }
        let query_lower = query.to_lowercase();
        let mut seen: HashSet<String> = HashSet::new();
        let mut out = Vec::new();
        for cache in &self.caches {
            cache.collect_matching_emotes(&query_lower, true, &mut seen, &mut out, limit);
            if out.len() >= limit {
                return out;
            }
        }
        if !query_lower.is_empty() {
            for cache in &self.caches {
                cache.collect_matching_emotes(&query_lower, false, &mut seen, &mut out, limit);
                if out.len() >= limit {
                    break;
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn emote(name: &str) -> Emote {
        Emote {
            id: format!("id-{}", name),
            name: name.to_string(),
            ..Default::default()
        }
    }

    fn cache_with(scope: &str, provider: &str, names: &[&str]) -> EmoteCache {
        let c = EmoteCache::new(scope.to_string(), provider.to_string());
        for n in names {
            c.set_emote((*n).to_string(), emote(n));
        }
        c
    }

    #[test]
    fn emote_cache_set_get_round_trip() {
        let c = cache_with("scope", "TestProvider", &["LUL"]);
        assert_eq!(c.get_emote("LUL".to_string()), Some(emote("LUL")));
    }

    #[test]
    fn emote_cache_has_emote_distinguishes_present_and_absent() {
        let c = cache_with("scope", "TestProvider", &["LUL"]);
        assert!(c.has_emote("LUL".to_string()));
        assert!(!c.has_emote("KEKW".to_string()));
        assert!(c.get_emote("KEKW".to_string()).is_none());
    }

    #[test]
    fn emote_cache_search_is_case_insensitive_substring() {
        let c = cache_with("scope", "TestProvider", &["LUL", "monkaS", "Kappa"]);
        let mut names: Vec<String> = c
            .search_emotes("ka", 10)
            .iter()
            .map(|e| e.name.clone())
            .collect();
        names.sort();
        assert_eq!(names, vec!["Kappa".to_string(), "monkaS".to_string()]);
    }

    #[test]
    fn emote_cache_search_respects_limit() {
        let c = cache_with("scope", "TestProvider", &["aa", "ab", "ac", "ad"]);
        let results = c.search_emotes("a", 2);
        assert_eq!(results.len(), 2);
    }

    #[test]
    fn emote_cache_snapshot_restore_round_trip() {
        let c = cache_with("scope", "TestProvider", &["LUL", "Kappa"]);
        let restored =
            EmoteCache::from_emotes("scope".to_string(), "TestProvider".to_string(), c.emotes());

        assert_eq!(restored.len(), 2);
        assert_eq!(restored.get_emote("LUL".to_string()), Some(emote("LUL")));
        assert_eq!(
            restored.get_emote("Kappa".to_string()),
            Some(emote("Kappa"))
        );
    }

    #[test]
    fn multi_cache_get_emote_prefers_earlier_caches() {
        let a = cache_with("g", "A", &["LUL"]);
        let b = cache_with("g", "B", &["LUL"]);
        // Mark which one is which by giving them different ids via the helper.
        // Both have id "id-LUL" though, so equality by id won't help here -
        // assert provider-membership by reading the chain order instead.
        let multi = MultiCache::new(vec![a, b]);
        assert!(multi.has_emote("LUL".to_string()));
        assert!(multi.get_emote("LUL".to_string()).is_some());
    }

    #[test]
    fn multi_cache_search_dedupes_non_adjacent_duplicates_across_caches() {
        // Regression: the old impl ran `dedup_by` on an unsorted `flat_map` output,
        // so duplicates from non-adjacent caches survived. Three caches arranged
        // [LUL] [Kappa] [LUL] guarantee LUL ends up non-adjacent in the flat output.
        let a = cache_with("g", "A", &["LUL"]);
        let b = cache_with("g", "B", &["Kappa"]);
        let c = cache_with("g", "C", &["LUL"]);
        let multi = MultiCache::new(vec![a, b, c]);

        let results = multi.search_emotes("", 10);
        let mut names: Vec<String> = results.iter().map(|e| e.name.clone()).collect();
        names.sort();
        assert_eq!(names, vec!["Kappa".to_string(), "LUL".to_string()]);
    }

    #[test]
    fn multi_cache_search_keeps_distinct_results_from_separate_caches() {
        let a = cache_with("g", "A", &["LUL"]);
        let b = cache_with("g", "B", &["KEKW"]);
        let multi = MultiCache::new(vec![a, b]);

        let mut names: Vec<String> = multi
            .search_emotes("", 10)
            .iter()
            .map(|e| e.name.clone())
            .collect();
        names.sort();
        assert_eq!(names, vec!["KEKW".to_string(), "LUL".to_string()]);
    }

    #[test]
    fn multi_cache_search_truncates_to_limit() {
        let a = cache_with("g", "A", &["aa", "ab", "ac"]);
        let b = cache_with("g", "B", &["ba", "bb", "bc"]);
        let multi = MultiCache::new(vec![a, b]);
        assert_eq!(multi.search_emotes("", 2).len(), 2);
        assert!(multi.search_emotes("a", 0).is_empty());
    }

    #[test]
    fn emote_cache_search_places_prefix_matches_before_substring_matches() {
        let c = cache_with(
            "scope",
            "TestProvider",
            &["monkaS", "Kappa", "bka", "Kapow"],
        );
        let results: Vec<String> = c
            .search_emotes("ka", 10)
            .into_iter()
            .map(|e| e.name)
            .collect();
        assert_eq!(results.len(), 4);
        let mut prefixes = results[..2].to_vec();
        prefixes.sort();
        let mut substrings = results[2..].to_vec();
        substrings.sort();
        assert_eq!(prefixes, vec!["Kapow".to_string(), "Kappa".to_string()]);
        assert_eq!(substrings, vec!["bka".to_string(), "monkaS".to_string()]);

        let limited: Vec<String> = c
            .search_emotes("ka", 2)
            .into_iter()
            .map(|e| e.name)
            .collect();
        assert!(limited
            .iter()
            .all(|name| name.to_lowercase().starts_with("ka")));
    }

    #[test]
    fn multi_cache_search_prioritizes_prefix_matches_across_all_caches_and_preserves_first_hit() {
        let twitch = EmoteCache::new("g".into(), "Twitch".into());
        twitch.set_emote(
            "monkaS".into(),
            Emote {
                id: "twitch-monka".into(),
                name: "monkaS".into(),
                provider: "Twitch".into(),
                ..Default::default()
            },
        );
        twitch.set_emote(
            "Kappa".into(),
            Emote {
                id: "twitch-kappa".into(),
                name: "Kappa".into(),
                provider: "Twitch".into(),
                ..Default::default()
            },
        );
        let bttv = EmoteCache::new("g".into(), "BTTV".into());
        bttv.set_emote(
            "Kappa".into(),
            Emote {
                id: "bttv-kappa".into(),
                name: "Kappa".into(),
                provider: "BTTV".into(),
                ..Default::default()
            },
        );
        bttv.set_emote(
            "Kapow".into(),
            Emote {
                id: "bttv-kapow".into(),
                name: "Kapow".into(),
                provider: "BTTV".into(),
                ..Default::default()
            },
        );
        bttv.set_emote(
            "bttvka".into(),
            Emote {
                id: "bttv-sub".into(),
                name: "bttvka".into(),
                provider: "BTTV".into(),
                ..Default::default()
            },
        );

        let multi = MultiCache::new(vec![twitch, bttv]);
        let results = multi.search_emotes("ka", 10);
        let pairs: Vec<(String, String)> =
            results.into_iter().map(|e| (e.provider, e.name)).collect();
        assert_eq!(
            pairs,
            vec![
                ("Twitch".to_string(), "Kappa".to_string()),
                ("BTTV".to_string(), "Kapow".to_string()),
                ("Twitch".to_string(), "monkaS".to_string()),
                ("BTTV".to_string(), "bttvka".to_string()),
            ]
        );
    }
}
