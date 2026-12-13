//! Fast non-cryptographic hashing (FxHash-style) for interpreter-internal maps.
//!
//! SipHash (the std default) is DoS-resistant but costs ~3x more per short key;
//! interpreter-internal tables (symbol names, type-variable ids, registry
//! names) are not attacker-keyed in a way where flooding matters.

use std::hash::{BuildHasherDefault, Hasher};

/// A small, fast, non-cryptographic hasher (FxHash-style) used for the
/// per-frame variable-binding map.
///
/// The default `HashMap` uses SipHash, which is DoS-resistant but slow for the
/// short symbol-name keys that dominate variable lookup — and lookup runs on
/// every variable reference in the interpreter's hot path. Binding keys are
/// internal interpreter data (symbol names), not attacker-controlled in a way
/// that makes hash-flooding a concern, so trading SipHash for a multiply-rotate
/// hash is a safe, large win on lookup-heavy code.
#[derive(Default)]
pub(crate) struct FxHasher {
    hash: u64,
}

pub(crate) const FX_SEED: u64 = 0x51_7c_c1_b7_27_22_0a_95;

impl FxHasher {
    #[inline]
    fn add(&mut self, word: u64) {
        self.hash = (self.hash.rotate_left(5) ^ word).wrapping_mul(FX_SEED);
    }
}

impl Hasher for FxHasher {
    #[inline]
    fn write(&mut self, mut bytes: &[u8]) {
        while bytes.len() >= 8 {
            let mut buf = [0u8; 8];
            buf.copy_from_slice(&bytes[..8]);
            self.add(u64::from_le_bytes(buf));
            bytes = &bytes[8..];
        }
        if !bytes.is_empty() {
            let mut buf = [0u8; 8];
            buf[..bytes.len()].copy_from_slice(bytes);
            self.add(u64::from_le_bytes(buf));
        }
    }

    #[inline]
    fn write_u32(&mut self, n: u32) {
        self.add(n as u64);
    }

    #[inline]
    fn write_u64(&mut self, n: u64) {
        self.add(n);
    }

    #[inline]
    fn finish(&self) -> u64 {
        self.hash
    }
}

/// `HashMap` with the fast hasher. Construct with `::default()`.
pub(crate) type FxHashMap<K, V> = std::collections::HashMap<K, V, BuildHasherDefault<FxHasher>>;
/// `HashSet` with the fast hasher. Construct with `::default()`.
pub(crate) type FxHashSet<K> = std::collections::HashSet<K, BuildHasherDefault<FxHasher>>;
