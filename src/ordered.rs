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
/// take constant time (amortized), and iteration takes time linear in the
/// number of entries. Iteration neither sorts nor hashes a key, which matters
/// for keys that are expensive to hash, such as long lists.
#[derive(Clone, Debug)]
pub struct OrderedMap<K, V> {
    /// Where each key's entry is in `slots`.
    index: HashMap<K, usize>,
    /// The entries, oldest key first. A removed entry leaves a hole, so that
    /// no other entry has to move; `remove` compacts the vector when the holes
    /// outnumber the entries.
    slots: Vec<Option<(K, V)>>,
}

impl<K, V> Default for OrderedMap<K, V> {
    fn default() -> Self {
        OrderedMap {
            index: HashMap::new(),
            slots: Vec::new(),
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
            index: HashMap::with_capacity(capacity),
            slots: Vec::with_capacity(capacity),
        }
    }

    /// The number of entries.
    pub fn len(&self) -> usize {
        self.index.len()
    }

    /// Whether the map has no entries.
    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    /// The entries, oldest key first.
    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.slots.iter().flatten().map(|(k, v)| (k, v))
    }

    /// The keys, oldest first.
    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.iter().map(|(k, _)| k)
    }
}

impl<K: Eq + Hash + Clone, V> OrderedMap<K, V> {
    /// The value stored under `key`.
    pub fn get<Q: Eq + Hash + ?Sized>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
    {
        self.get_key_value(key).map(|(_, v)| v)
    }

    /// The stored key equal to `key`, and its value.
    pub fn get_key_value<Q: Eq + Hash + ?Sized>(&self, key: &Q) -> Option<(&K, &V)>
    where
        K: Borrow<Q>,
    {
        let &at = self.index.get(key)?;
        self.slots[at].as_ref().map(|(k, v)| (k, v))
    }

    /// Whether `key` is present.
    pub fn contains_key<Q: Eq + Hash + ?Sized>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
    {
        self.index.contains_key(key)
    }

    /// Store `value` under `key` and return the value it replaces. A present
    /// key keeps its place and its stored key.
    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        if let Some(&at) = self.index.get(&key) {
            let (_, old) = self.slots[at].as_mut().expect("indexed slot is live");
            return Some(std::mem::replace(old, value));
        }
        self.index.insert(key.clone(), self.slots.len());
        self.slots.push(Some((key, value)));
        None
    }

    /// Remove `key` and return its value.
    pub fn remove<Q: Eq + Hash + ?Sized>(&mut self, key: &Q) -> Option<V>
    where
        K: Borrow<Q>,
    {
        let at = self.index.remove(key)?;
        let (_, value) = self.slots[at].take().expect("indexed slot is live");
        if self.slots.len() - self.index.len() > self.index.len() {
            self.compact();
        }
        Some(value)
    }

    /// Close the holes, and point the index at the new places without hashing
    /// a key again.
    fn compact(&mut self) {
        let mut moved_to = vec![0; self.slots.len()];
        let mut live = 0;
        for (at, slot) in self.slots.iter().enumerate() {
            if slot.is_some() {
                moved_to[at] = live;
                live += 1;
            }
        }
        self.slots.retain(Option::is_some);
        for at in self.index.values_mut() {
            *at = moved_to[*at];
        }
        // The loop above visits the whole table, so a table that a large map
        // left behind would make every later compaction slow. Shrinking does
        // hash the keys that remain, once per halving or more.
        let floor = self.index.len().max(8);
        if self.index.capacity() > 4 * floor {
            self.index.shrink_to(2 * floor);
        }
    }
}

/// Two maps are equal when they hold equal entries, in any order.
impl<K: Eq + Hash + Clone, V: PartialEq> PartialEq for OrderedMap<K, V> {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().all(|(k, v)| other.get(k) == Some(v))
    }
}

impl<K, V> IntoIterator for OrderedMap<K, V> {
    type Item = (K, V);
    type IntoIter = std::iter::Flatten<std::vec::IntoIter<Option<(K, V)>>>;

    fn into_iter(self) -> Self::IntoIter {
        self.slots.into_iter().flatten()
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
    fn removal_keeps_order_and_lookup_through_compaction() {
        let mut m: OrderedMap<u32, u32> = (0..1000).map(|n| (n, n * 2)).collect();
        for n in (0..1000).filter(|n| n % 10 != 0) {
            assert_eq!(m.remove(&n), Some(n * 2));
            assert_eq!(m.remove(&n), None);
            // Holes never outnumber entries.
            assert!(m.slots.len() <= 2 * m.len());
        }
        assert_eq!(m.insert(1, 7), None);
        let expected: Vec<u32> = (0..1000).step_by(10).chain([1]).collect();
        assert_eq!(m.keys().copied().collect::<Vec<_>>(), expected);
        for &n in &expected {
            assert_eq!(m.get(&n), Some(&if n == 1 { 7 } else { n * 2 }));
        }
        for n in expected {
            assert!(m.remove(&n).is_some());
        }
        assert!(m.is_empty() && m.slots.is_empty());
        assert!(m.index.capacity() <= 32);
    }
}
