use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use crate::badgemanager::Badge;
use crate::emote::Emote;
use crate::types::BadgeRef;

/// Hash-bucketed weak-value interner.
///
/// Deduplicates identical immutable values behind `Arc<T>` without retaining
/// strong references or duplicating keys. Dead `Weak<T>` entries are pruned
/// lazily on bucket access and globally via `prune()`.
pub(crate) struct WeakInterner<T> {
    buckets: Mutex<HashMap<u64, Vec<Weak<T>>>>,
}

#[cfg(feature = "memory-diagnostics")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct InternerStats {
    pub live_entries: usize,
    pub buckets: usize,
    pub live_bytes: usize,
}

impl<T: Eq + Hash> WeakInterner<T> {
    pub(crate) fn new() -> Self {
        Self {
            buckets: Mutex::new(HashMap::new()),
        }
    }

    pub(crate) fn intern(&self, value: T) -> Arc<T> {
        let hash = hash_value(&value);
        let mut buckets = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        let bucket = buckets.entry(hash).or_default();
        let mut found = None;
        bucket.retain(|weak| match weak.upgrade() {
            Some(existing) => {
                if found.is_none() && *existing == value {
                    found = Some(existing);
                }
                true
            }
            None => false,
        });
        if let Some(existing) = found {
            return existing;
        }
        let arc = Arc::new(value);
        bucket.push(Arc::downgrade(&arc));
        arc
    }

    pub(crate) fn intern_arc(&self, value: Arc<T>) -> Arc<T> {
        let hash = hash_value(value.as_ref());
        let mut buckets = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        let bucket = buckets.entry(hash).or_default();
        let mut found = None;
        bucket.retain(|weak| match weak.upgrade() {
            Some(existing) => {
                if found.is_none() && *existing == *value {
                    found = Some(existing);
                }
                true
            }
            None => false,
        });
        if let Some(existing) = found {
            return existing;
        }
        bucket.push(Arc::downgrade(&value));
        value
    }

    pub(crate) fn prune(&self) {
        let mut buckets = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        buckets.retain(|_, bucket| {
            bucket.retain(|weak| weak.strong_count() > 0);
            !bucket.is_empty()
        });
    }

    #[cfg(feature = "memory-diagnostics")]
    pub(crate) fn stats(&self, byte_estimator: impl Fn(&T) -> usize) -> InternerStats {
        let buckets = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        let mut stats = InternerStats {
            buckets: buckets.len(),
            ..Default::default()
        };
        for bucket in buckets.values() {
            for weak in bucket {
                if let Some(arc) = weak.upgrade() {
                    stats.live_entries += 1;
                    stats.live_bytes += byte_estimator(arc.as_ref());
                }
            }
        }
        stats
    }
}

fn hash_value<T: Hash>(value: &T) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

fn badge_interner() -> &'static WeakInterner<Badge> {
    static INTERNER: OnceLock<WeakInterner<Badge>> = OnceLock::new();
    INTERNER.get_or_init(WeakInterner::new)
}

fn badge_ref_interner() -> &'static WeakInterner<BadgeRef> {
    static INTERNER: OnceLock<WeakInterner<BadgeRef>> = OnceLock::new();
    INTERNER.get_or_init(WeakInterner::new)
}

fn emote_interner() -> &'static WeakInterner<Emote> {
    static INTERNER: OnceLock<WeakInterner<Emote>> = OnceLock::new();
    INTERNER.get_or_init(WeakInterner::new)
}

pub(crate) fn intern_badge(badge: Badge) -> Arc<Badge> {
    badge_interner().intern(badge)
}

pub(crate) fn intern_badge_arc(badge: Arc<Badge>) -> Arc<Badge> {
    badge_interner().intern_arc(badge)
}

pub(crate) fn intern_badge_ref(badge_ref: BadgeRef) -> Arc<BadgeRef> {
    badge_ref_interner().intern(badge_ref)
}

pub(crate) fn intern_emote(emote: Emote) -> Arc<Emote> {
    emote_interner().intern(emote)
}

pub(crate) fn prune_all() {
    badge_interner().prune();
    badge_ref_interner().prune();
    emote_interner().prune();
}

#[cfg(feature = "memory-diagnostics")]
pub(crate) fn badge_stats() -> InternerStats {
    badge_interner().stats(estimated_badge_unique_bytes)
}

#[cfg(feature = "memory-diagnostics")]
pub(crate) fn badge_ref_stats() -> InternerStats {
    badge_ref_interner().stats(estimated_badge_ref_unique_bytes)
}

#[cfg(feature = "memory-diagnostics")]
pub(crate) fn emote_stats() -> InternerStats {
    emote_interner().stats(estimated_emote_unique_bytes)
}

#[cfg(feature = "memory-diagnostics")]
fn estimated_badge_unique_bytes(badge: &Badge) -> usize {
    std::mem::size_of::<Badge>()
        + badge.set_id.capacity()
        + badge.id.capacity()
        + badge.image_url_1x.capacity()
        + badge.image_url_2x.capacity()
        + badge.image_url_4x.capacity()
        + badge.title.capacity()
        + badge.description.capacity()
}

#[cfg(feature = "memory-diagnostics")]
fn estimated_badge_ref_unique_bytes(badge_ref: &BadgeRef) -> usize {
    std::mem::size_of::<BadgeRef>()
        + badge_ref.set_id.capacity()
        + badge_ref.id.capacity()
        + badge_ref.info.capacity()
}

#[cfg(feature = "memory-diagnostics")]
fn estimated_emote_unique_bytes(emote: &Emote) -> usize {
    fn string_vec(values: &Vec<String>) -> usize {
        values.capacity() * std::mem::size_of::<String>()
            + values.iter().map(String::capacity).sum::<usize>()
    }

    std::mem::size_of::<Emote>()
        + emote.id.capacity()
        + emote.name.capacity()
        + emote.tier.capacity()
        + emote.emote_type.capacity()
        + emote.emote_set_id.capacity()
        + emote.url.capacity()
        + emote.provider.capacity()
        + emote.scope.capacity()
        + string_vec(&emote.format)
        + string_vec(&emote.scale)
        + string_vec(&emote.theme_mode)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weak_interner_deduplicates_equal_values_and_keeps_distinct_values_separate() {
        let interner: WeakInterner<String> = WeakInterner::new();
        let a1 = interner.intern("KEKW".to_string());
        let a2 = interner.intern("KEKW".to_string());
        let b = interner.intern("LULW".to_string());

        assert!(Arc::ptr_eq(&a1, &a2));
        assert!(!Arc::ptr_eq(&a1, &b));
    }

    #[test]
    fn weak_interner_intern_arc_reuses_existing_allocation() {
        let interner: WeakInterner<String> = WeakInterner::new();
        let first = interner.intern("PogU".to_string());
        let second = interner.intern_arc(Arc::new("PogU".to_string()));
        assert!(Arc::ptr_eq(&first, &second));
    }

    #[test]
    fn weak_interner_prunes_dropped_entries() {
        let interner: WeakInterner<String> = WeakInterner::new();
        {
            let _temp = interner.intern("ephemeral".to_string());
            assert_eq!(interner.buckets.lock().unwrap().len(), 1);
        }
        interner.prune();
        assert!(interner.buckets.lock().unwrap().is_empty());
    }
}
