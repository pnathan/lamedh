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
/// removed and added again goes to the end. Lookup, insertion and removal
/// take constant time; an iteration first sorts the entries by age.
#[derive(Clone, Debug)]
pub struct OrderedMap<K, V> {
    /// Each value with the number of its key's insertion.
    entries: HashMap<K, (u64, V)>,
    /// The number of the next insertion.
    next: u64,
}

impl<K, V> Default for OrderedMap<K, V> {
    fn default() -> Self {
        OrderedMap {
            entries: HashMap::new(),
            next: 0,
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
            next: 0,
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

    /// The entries, oldest key first.
    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        let mut all: Vec<(u64, &K, &V)> =
            self.entries.iter().map(|(k, (n, v))| (*n, k, v)).collect();
        all.sort_unstable_by_key(|(n, _, _)| *n);
        all.into_iter().map(|(_, k, v)| (k, v))
    }

    /// The keys, oldest first.
    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.iter().map(|(k, _)| k)
    }
}

impl<K: Eq + Hash, V> OrderedMap<K, V> {
    /// The value stored under `key`.
    pub fn get<Q: Eq + Hash + ?Sized>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
    {
        self.entries.get(key).map(|(_, v)| v)
    }

    /// The stored key equal to `key`, and its value.
    pub fn get_key_value<Q: Eq + Hash + ?Sized>(&self, key: &Q) -> Option<(&K, &V)>
    where
        K: Borrow<Q>,
    {
        self.entries.get_key_value(key).map(|(k, (_, v))| (k, v))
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
        if let Some((_, old)) = self.entries.get_mut(&key) {
            return Some(std::mem::replace(old, value));
        }
        self.entries.insert(key, (self.next, value));
        self.next += 1;
        None
    }

    /// Remove `key` and return its value.
    pub fn remove<Q: Eq + Hash + ?Sized>(&mut self, key: &Q) -> Option<V>
    where
        K: Borrow<Q>,
    {
        self.entries.remove(key).map(|(_, v)| v)
    }
}

/// Two maps are equal when they hold equal entries, in any order.
impl<K: Eq + Hash, V: PartialEq> PartialEq for OrderedMap<K, V> {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len()
            && self
                .entries
                .iter()
                .all(|(k, (_, v))| other.get(k) == Some(v))
    }
}

impl<K, V> IntoIterator for OrderedMap<K, V> {
    type Item = (K, V);
    type IntoIter = std::vec::IntoIter<(K, V)>;

    fn into_iter(self) -> Self::IntoIter {
        let mut all: Vec<(K, (u64, V))> = self.entries.into_iter().collect();
        all.sort_unstable_by_key(|(_, (n, _))| *n);
        let all: Vec<(K, V)> = all.into_iter().map(|(k, (_, v))| (k, v)).collect();
        all.into_iter()
    }
}

impl<K: Eq + Hash, V> FromIterator<(K, V)> for OrderedMap<K, V> {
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
}
