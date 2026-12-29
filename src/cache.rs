//! Small render resource caches, shared across tabs and bounded for long sessions.
use std::collections::HashMap;
use std::hash::Hash;

struct Entry<V> {
    value: V,
    weight: usize,
    used: u64,
}

pub struct Cache<K, V> {
    entries: HashMap<K, Entry<V>>,
    weight: usize,
    budget: usize,
    limit: usize,
    tick: u64,
}

impl<K: Eq + Hash + Clone, V> Cache<K, V> {
    pub fn new(limit: usize, budget: usize) -> Self {
        Self {
            entries: HashMap::new(),
            weight: 0,
            budget,
            limit,
            tick: 0,
        }
    }

    pub fn get<Q: Hash + Eq + ?Sized>(&mut self, key: &Q) -> Option<&V>
    where
        K: std::borrow::Borrow<Q>,
    {
        let entry = self.entries.get_mut(key)?;
        self.tick += 1;
        entry.used = self.tick;
        Some(&entry.value)
    }

    pub fn insert(&mut self, key: K, value: V, weight: usize) {
        if let Some(old) = self.entries.remove(&key) {
            self.weight -= old.weight;
        }
        if weight > self.budget || self.limit == 0 {
            return;
        }
        while self.entries.len() >= self.limit || self.weight > self.budget - weight {
            let Some((old, _)) = self.entries.iter().min_by_key(|(_, v)| v.used) else {
                break;
            };
            let key = old.clone();
            self.weight -= self.entries.remove(&key).unwrap().weight;
        }
        self.tick += 1;
        self.weight += weight;
        self.entries.insert(
            key,
            Entry {
                value,
                weight,
                used: self.tick,
            },
        );
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.weight = 0;
    }
}

/// Decoded BGRA is four bytes per pixel. Avoid a full-size Direct2D bitmap
/// for scans or photos that are far larger than a preview window.
pub fn image_size(width: u32, height: u32, device_limit: u32) -> Option<(u32, u32)> {
    if width == 0 || height == 0 || device_limit == 0 {
        return None;
    }
    let edge = device_limit.min(4096);
    let longest = width.max(height);
    if longest <= edge {
        return Some((width, height));
    }
    let fit = |v| ((v as u64 * edge as u64 + longest as u64 / 2) / longest as u64).max(1) as u32;
    Some((fit(width), fit(height)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn evicts_by_recency_under_both_count_and_memory_pressure() {
        let mut cache = Cache::new(2, 10);
        cache.insert(1, 1, 3);
        cache.insert(2, 2, 3);
        assert_eq!(cache.get(&1), Some(&1));
        cache.insert(3, 3, 3);
        assert!(cache.get(&2).is_none());
        cache.insert(4, 4, 9);
        assert!(cache.get(&1).is_none() && cache.get(&3).is_none());
        cache.insert(4, 5, 1);
        cache.insert(6, 6, 9);
        assert_eq!(cache.get(&4), Some(&5));
        cache.insert(7, 7, 11);
        assert!(cache.get(&7).is_none());
        assert_eq!(cache.weight, 10);
        cache.clear();
        assert_eq!(cache.weight, 0);
        assert!(cache.entries.is_empty());
    }

    #[test]
    fn scales_only_oversized_images_without_zero_or_overflow() {
        assert_eq!(image_size(128, 64, 8192), Some((128, 64)));
        assert_eq!(image_size(8192, 4096, 8192), Some((4096, 2048)));
        assert_eq!(image_size(4000, 8000, 2048), Some((1024, 2048)));
        assert_eq!(image_size(1, u32::MAX, 4096), Some((1, 4096)));
        assert_eq!(image_size(0, 1, 4096), None);
    }
}
