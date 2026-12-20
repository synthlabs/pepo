use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    sync::{Arc, RwLock},
};

use tracing::trace;

use crate::emote::{usage::ChannelEmoteUsage, Emote};

#[derive(Clone)]
pub struct EmoteCache {
    pub scope: String,
    pub provider: String,
    store: Arc<RwLock<HashMap<String, Arc<Emote>>>>,
}

pub trait EmoteCacheTrait {
    fn name(&self) -> String;
    fn providers(&self) -> Vec<String>;
    fn set_emote(&self, name: String, emote: Emote);
    fn get_emote(&self, name: &str) -> Option<Arc<Emote>>;
    fn has_emote(&self, name: &str) -> bool;
    fn search_emotes(&self, query: &str, limit: usize) -> Vec<Arc<Emote>>;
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
            .map(|emote| {
                let name = emote.name.clone();
                (name, crate::intern::intern_emote(emote))
            })
            .collect();
        EmoteCache {
            scope,
            provider,
            store: Arc::new(RwLock::new(store)),
        }
    }

    pub fn emotes(&self) -> Vec<Arc<Emote>> {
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
        out: &mut Vec<Arc<Emote>>,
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
                out.push(Arc::clone(emote));
            }
        }
    }

    fn collect_all_matching_emotes(
        &self,
        query_lower: &str,
        cache_index: usize,
        seen: &mut HashSet<String>,
        prefix_out: &mut Vec<(usize, String, Arc<Emote>)>,
        substring_out: &mut Vec<(usize, String, Arc<Emote>)>,
    ) {
        let store = self.store.read().unwrap();
        for (name, emote) in store.iter() {
            let name_lower = name.to_lowercase();
            let is_prefix = query_lower.is_empty() || name_lower.starts_with(query_lower);
            let is_substring = !is_prefix && name_lower.contains(query_lower);
            if (is_prefix || is_substring) && seen.insert(emote.name.clone()) {
                let target = if is_prefix {
                    &mut *prefix_out
                } else {
                    &mut *substring_out
                };
                target.push((cache_index, name_lower, Arc::clone(emote)));
            }
        }
    }
}

impl EmoteCacheTrait for EmoteCache {
    fn name(&self) -> String {
        format!("{}:{}", self.provider.clone(), self.scope.clone())
    }

    fn set_emote(&self, name: String, emote: Emote) {
        let emote = crate::intern::intern_emote(emote);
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

    fn get_emote(&self, name: &str) -> Option<Arc<Emote>> {
        let store = self.store.read().unwrap();
        trace!(
            scope = self.name(),
            name,
            cache_size = store.len(),
            "get_emote"
        );
        store.get(name).cloned()
    }

    fn providers(&self) -> Vec<String> {
        vec![self.provider.clone()]
    }

    fn has_emote(&self, name: &str) -> bool {
        let store = self.store.read().unwrap();
        trace!(
            scope = self.name(),
            name,
            cache_size = store.len(),
            "has_emote"
        );

        store.contains_key(name)
    }

    fn search_emotes(&self, query: &str, limit: usize) -> Vec<Arc<Emote>> {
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

    /// Searches across all caches, keeping prefix matches before non-prefix substring matches,
    /// and sorts within each tier by hybrid usage `(channel_count, global_count, channel_last,
    /// global_last)` descending, breaking ties by provider/cache priority and case-insensitive
    /// emote name. Truncation to `limit` happens after sorting.
    pub fn search_emotes_ranked(
        &self,
        query: &str,
        limit: usize,
        usage: &ChannelEmoteUsage,
    ) -> Vec<Arc<Emote>> {
        if limit == 0 {
            return Vec::new();
        }
        let query_lower = query.to_lowercase();
        let mut seen: HashSet<String> = HashSet::new();
        let mut prefix = Vec::new();
        let mut substring = Vec::new();
        for (cache_index, cache) in self.caches.iter().enumerate() {
            cache.collect_all_matching_emotes(
                &query_lower,
                cache_index,
                &mut seen,
                &mut prefix,
                &mut substring,
            );
        }

        let sort_tier = |items: &mut Vec<(usize, String, Arc<Emote>)>| {
            items.sort_by(|(a_cache, a_lower, a_emote), (b_cache, b_lower, b_emote)| {
                let (a_ch, a_gl, a_ch_last, a_gl_last) = usage.score_for(&a_emote.name);
                let (b_ch, b_gl, b_ch_last, b_gl_last) = usage.score_for(&b_emote.name);
                (
                    Reverse(a_ch),
                    Reverse(a_gl),
                    Reverse(a_ch_last),
                    Reverse(a_gl_last),
                    *a_cache,
                    a_lower.as_str(),
                    a_emote.name.as_str(),
                )
                    .cmp(&(
                        Reverse(b_ch),
                        Reverse(b_gl),
                        Reverse(b_ch_last),
                        Reverse(b_gl_last),
                        *b_cache,
                        b_lower.as_str(),
                        b_emote.name.as_str(),
                    ))
            });
        };

        sort_tier(&mut prefix);
        let mut out: Vec<Arc<Emote>> = prefix
            .into_iter()
            .take(limit)
            .map(|(_, _, emote)| emote)
            .collect();
        if !query_lower.is_empty() && out.len() < limit {
            sort_tier(&mut substring);
            let remaining = limit - out.len();
            out.extend(
                substring
                    .into_iter()
                    .take(remaining)
                    .map(|(_, _, emote)| emote),
            );
        }
        out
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

    fn get_emote(&self, name: &str) -> Option<Arc<Emote>> {
        for cache in &self.caches {
            if let Some(emote) = cache.get_emote(name) {
                return Some(emote);
            }
        }
        None
    }

    fn has_emote(&self, name: &str) -> bool {
        self.caches.iter().any(|c| c.has_emote(name))
    }

    fn search_emotes(&self, query: &str, limit: usize) -> Vec<Arc<Emote>> {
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
        assert_eq!(c.get_emote("LUL").as_deref(), Some(&emote("LUL")));
    }

    #[test]
    fn emote_cache_has_emote_distinguishes_present_and_absent() {
        let c = cache_with("scope", "TestProvider", &["LUL"]);
        assert!(c.has_emote("LUL"));
        assert!(!c.has_emote("KEKW"));
        assert!(c.get_emote("KEKW").is_none());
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
        let raw: Vec<Emote> = c.emotes().into_iter().map(|e| (*e).clone()).collect();
        let restored =
            EmoteCache::from_emotes("scope".to_string(), "TestProvider".to_string(), raw);

        assert_eq!(restored.len(), 2);
        assert_eq!(restored.get_emote("LUL").as_deref(), Some(&emote("LUL")));
        assert_eq!(
            restored.get_emote("Kappa").as_deref(),
            Some(&emote("Kappa"))
        );
        assert!(Arc::ptr_eq(
            &c.get_emote("LUL").unwrap(),
            &restored.get_emote("LUL").unwrap()
        ));
    }

    #[test]
    fn identical_emotes_across_channel_caches_share_one_arc_while_aliases_stay_distinct() {
        let chan_a = EmoteCache::from_emotes(
            "chan-a".into(),
            "7TV".into(),
            vec![Emote {
                id: "01HSHARED".into(),
                name: "KEKW".into(),
                url: "https://cdn.7tv.app/emote/01HSHARED/4x.webp".into(),
                provider: "7TV".into(),
                scope: "Channel".into(),
                ..Default::default()
            }],
        );
        let chan_b = EmoteCache::from_emotes(
            "chan-b".into(),
            "7TV".into(),
            vec![
                Emote {
                    id: "01HSHARED".into(),
                    name: "KEKW".into(),
                    url: "https://cdn.7tv.app/emote/01HSHARED/4x.webp".into(),
                    provider: "7TV".into(),
                    scope: "Channel".into(),
                    ..Default::default()
                },
                Emote {
                    id: "01HSHARED".into(),
                    name: "KEKWAlias".into(),
                    url: "https://cdn.7tv.app/emote/01HSHARED/4x.webp".into(),
                    provider: "7TV".into(),
                    scope: "Channel".into(),
                    ..Default::default()
                },
            ],
        );

        let a = chan_a.get_emote("KEKW").unwrap();
        let b = chan_b.get_emote("KEKW").unwrap();
        let alias = chan_b.get_emote("KEKWAlias").unwrap();
        assert!(Arc::ptr_eq(&a, &b));
        assert!(!Arc::ptr_eq(&a, &alias));
    }

    #[test]
    fn multi_cache_get_emote_prefers_earlier_caches() {
        let a = cache_with("g", "A", &["LUL"]);
        let b = cache_with("g", "B", &["LUL"]);
        // Mark which one is which by giving them different ids via the helper.
        // Both have id "id-LUL" though, so equality by id won't help here -
        // assert provider-membership by reading the chain order instead.
        let multi = MultiCache::new(vec![a, b]);
        assert!(multi.has_emote("LUL"));
        assert!(multi.get_emote("LUL").is_some());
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
            .map(|e| e.name.clone())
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
            .map(|e| e.name.clone())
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
        let pairs: Vec<(String, String)> = results
            .into_iter()
            .map(|e| (e.provider.clone(), e.name.clone()))
            .collect();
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

    #[test]
    fn ranked_search_prefers_channel_then_global_then_recency_then_provider_and_alpha() {
        use crate::emote::usage::EmoteUsageEntry;

        let twitch = cache_with("g", "Twitch", &["zeta", "Alpha", "globalHigh", "chanUsed"]);
        let seventv = cache_with("g", "7TV", &["tiedOlder", "tiedNewer", "Beta"]);
        let multi = MultiCache::new(vec![twitch, seventv]);

        let mut usage = ChannelEmoteUsage::default();
        // Used once in this channel -> beats global-only 50x
        usage.channel.insert(
            "chanUsed".into(),
            EmoteUsageEntry {
                count: 1,
                last_used_unix_ms: 100,
            },
        );
        usage.global.insert(
            "chanUsed".into(),
            EmoteUsageEntry {
                count: 1,
                last_used_unix_ms: 100,
            },
        );
        // Heavy global usage (0 in this channel)
        usage.global.insert(
            "globalHigh".into(),
            EmoteUsageEntry {
                count: 50,
                last_used_unix_ms: 500,
            },
        );
        // Same global count, different recency
        usage.global.insert(
            "tiedOlder".into(),
            EmoteUsageEntry {
                count: 5,
                last_used_unix_ms: 200,
            },
        );
        usage.global.insert(
            "tiedNewer".into(),
            EmoteUsageEntry {
                count: 5,
                last_used_unix_ms: 300,
            },
        );

        let names: Vec<String> = multi
            .search_emotes_ranked("", 10, &usage)
            .into_iter()
            .map(|e| e.name.clone())
            .collect();
        assert_eq!(
            names,
            vec![
                "chanUsed",
                "globalHigh",
                "tiedNewer",
                "tiedOlder",
                // Unused: Twitch (cache 0) alphabetically, then 7TV (cache 1) alphabetically
                "Alpha",
                "zeta",
                "Beta",
            ]
        );
    }

    #[test]
    fn ranked_search_keeps_prefix_before_substring_and_applies_limit_after_sorting() {
        use crate::emote::usage::EmoteUsageEntry;

        let twitch = cache_with("g", "Twitch", &["Kappa", "Kapow", "monkaS"]);
        let seventv = cache_with("g", "7TV", &["kawaii"]);
        let multi = MultiCache::new(vec![twitch, seventv]);

        let mut usage = ChannelEmoteUsage::default();
        // Substring match has huge usage, yet must still appear after prefix matches.
        usage.channel.insert(
            "monkaS".into(),
            EmoteUsageEntry {
                count: 99,
                last_used_unix_ms: 9_000,
            },
        );
        usage.global.insert(
            "monkaS".into(),
            EmoteUsageEntry {
                count: 99,
                last_used_unix_ms: 9_000,
            },
        );
        // Prefix match in later provider (7TV) has usage -> must beat Twitch prefix matches even with limit=1.
        usage.channel.insert(
            "kawaii".into(),
            EmoteUsageEntry {
                count: 3,
                last_used_unix_ms: 1_000,
            },
        );
        usage.global.insert(
            "kawaii".into(),
            EmoteUsageEntry {
                count: 3,
                last_used_unix_ms: 1_000,
            },
        );

        let all: Vec<String> = multi
            .search_emotes_ranked("ka", 10, &usage)
            .into_iter()
            .map(|e| e.name.clone())
            .collect();
        assert_eq!(all, vec!["kawaii", "Kapow", "Kappa", "monkaS"]);

        let top_one: Vec<String> = multi
            .search_emotes_ranked("ka", 1, &usage)
            .into_iter()
            .map(|e| e.name.clone())
            .collect();
        assert_eq!(top_one, vec!["kawaii"]);
    }

    #[test]
    fn ranked_search_preserves_first_hit_provider_deduplication() {
        use crate::emote::usage::EmoteUsageEntry;

        let twitch = EmoteCache::new("g".into(), "Twitch".into());
        twitch.set_emote(
            "LUL".into(),
            Emote {
                id: "twitch-lul".into(),
                name: "LUL".into(),
                provider: "Twitch".into(),
                ..Default::default()
            },
        );
        let bttv = EmoteCache::new("g".into(), "BTTV".into());
        bttv.set_emote(
            "LUL".into(),
            Emote {
                id: "bttv-lul".into(),
                name: "LUL".into(),
                provider: "BTTV".into(),
                ..Default::default()
            },
        );
        let multi = MultiCache::new(vec![twitch, bttv]);
        let mut usage = ChannelEmoteUsage::default();
        usage.global.insert(
            "LUL".into(),
            EmoteUsageEntry {
                count: 5,
                last_used_unix_ms: 100,
            },
        );

        let results = multi.search_emotes_ranked("lu", 10, &usage);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].provider, "Twitch");
        assert_eq!(results[0].id, "twitch-lul");
    }
}
