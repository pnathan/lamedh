//! A hash map that remembers the order in which its keys were first added.
//!
//! Lisp hash tables and property lists use it, so that `keys` and `plist`
//! return the same list on every run and on every host. Under a fuel budget
//! the order is part of a program's cost (`docs/fuel.md`, "Order").

use std::borrow::Borrow;
use std::collections::HashMap;
use std::hash::Hash;

/// A map from `K` to `V` that iterates in the order the keys were added.
///
/// Replacing the value of a present key keeps the key's place. A key that is
/// removed and added again goes to the end. Lookup and insertion take constant
/// time; removal is O(n) in the number of entries (it preserves the relative
/// order of the remaining keys); iteration is O(n) with no re-sorting.
#[derive(Clone, Debug)]
pub struct OrderedMap<K, V> {
    /// Value lookup by key.
    entries: HashMap<K, V>,
    /// Keys in insertion order. Drives iteration; no sort needed.
    order: Vec<K>,
}

impl<K, V> Default for OrderedMap<K, V> {
    fn default() -> Self {
        OrderedMap {
            entries: HashMap::new(),
            order: Vec::new(),
        }
    }
}

impl<K, V> OrderedMap<K, V> {
    /// An empty map.
    pub fn new() -> Self {
        Self::default()
    }

    /// An empty map with room for `capacity` entries.
    pub fn with_capacity(capacity: usize) -> Self {
        OrderedMap {
            entries: HashMap::with_capacity(capacity),
            order: Vec::with_capacity(capacity),
        }
    }

    /// The number of entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the map has no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The entries, oldest key first. O(n) — walks the insertion-order Vec.
    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)>
    where
        K: Eq + Hash,
    {
        self.order
            .iter()
            .filter_map(|k| self.entries.get_key_value(k))
    }

    /// The keys, oldest first.
    pub fn keys(&self) -> impl Iterator<Item = &K>
    where
        K: Eq + Hash,
    {
        self.order
            .iter()
            .filter(|k| self.entries.contains_key(*k))
    }
}

impl<K: Eq + Hash + Clone, V> OrderedMap<K, V> {
    /// The value stored under `key`.
    pub fn get<Q: Eq + Hash + ?Sized>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
    {
        self.entries.get(key)
    }

    /// The stored key equal to `key`, and its value.
    pub fn get_key_value<Q: Eq + Hash + ?Sized>(&self, key: &Q) -> Option<(&K, &V)>
    where
        K: Borrow<Q>,
    {
        self.entries.get_key_value(key)
    }

    /// Whether `key` is present.
    pub fn contains_key<Q: Eq + Hash + ?Sized>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
    {
        self.entries.contains_key(key)
    }

    /// Store `value` under `key` and return the value it replaces. A present
    /// key keeps its place and its stored key.
    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        if self.entries.contains_key(&key) {
            return self.entries.insert(key, value);
        }
        self.order.push(key.clone());
        self.entries.insert(key, value)
    }

    /// Remove `key` and return its value. O(n) — preserves the relative order
    /// of the remaining keys.
    pub fn remove<Q: Eq + Hash + ?Sized>(&mut self, key: &Q) -> Option<V>
    where
        K: Borrow<Q>,
    {
        let removed = self.entries.remove(key)?;
        self.order.retain(|k| k.borrow() != key);
        Some(removed)
    }
}

/// Two maps are equal when they hold equal entries, in any order.
impl<K: Eq + Hash + Clone, V: PartialEq> PartialEq for OrderedMap<K, V> {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len()
            && self.entries.iter().all(|(k, v)| other.get(k) == Some(v))
    }
}

impl<K: Eq + Hash + Clone, V> IntoIterator for OrderedMap<K, V> {
    type Item = (K, V);
    type IntoIter = std::vec::IntoIter<(K, V)>;

    fn into_iter(self) -> Self::IntoIter {
        let OrderedMap { mut entries, order } = self;
        let all: Vec<(K, V)> = order
            .into_iter()
            .filter_map(|k| entries.remove_entry(&k))
            .collect();
        all.into_iter()
    }
}

impl<K: Eq + Hash + Clone, V> FromIterator<(K, V)> for OrderedMap<K, V> {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(entries: I) -> Self {
        let mut map = Self::new();
        for (k, v) in entries {
            map.insert(k, v);
        }
        map
    }
}

#[cfg(test)]
mod tests {
    use super::OrderedMap;

    #[test]
    fn a_replaced_key_keeps_its_place_and_a_removed_one_goes_to_the_end() {
        let mut m: OrderedMap<u32, char> = (0..100).map(|n| (n, 'a')).collect();
        assert_eq!(m.insert(3, 'b'), Some('a'));
        assert_eq!(m.remove(&5), Some('a'));
        assert_eq!(m.insert(5, 'c'), None);
        let expected: Vec<u32> = (0..100).filter(|n| *n != 5).chain([5]).collect();
        assert_eq!(m.keys().copied().collect::<Vec<_>>(), expected);
        assert_eq!(m.get(&3), Some(&'b'));
        assert_eq!(m.len(), 100);
        let owned: Vec<u32> = m.clone().into_iter().map(|(k, _)| k).collect();
        assert_eq!(owned, expected);
    }

    #[test]
    fn iteration_is_insertion_order_without_sorting() {
        let mut m: OrderedMap<u32, u32> = OrderedMap::new();
        for i in 0..1000 {
            m.insert(i, i * 2);
        }
        let keys: Vec<u32> = m.keys().copied().collect();
        assert_eq!(keys, (0..1000).collect::<Vec<_>>());
        let pairs: Vec<(u32, u32)> = m.iter().map(|(k, v)| (*k, *v)).collect();
        assert_eq!(pairs.len(), 1000);
        assert_eq!(pairs[0], (0, 0));
        assert_eq!(pairs[999], (999, 1998));
    }
}
