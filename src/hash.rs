use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, Hasher};
use std::sync::OnceLock;

const SEED: u64 = 0xf135_7aea_2e62_a9c5;

fn process_seed() -> u64 {
    static PROCESS_SEED: OnceLock<u64> = OnceLock::new();
    *PROCESS_SEED.get_or_init(|| {
        let pinned = std::env::var("ACSS_HASH_SEED").ok().and_then(|text| text.trim().parse::<u64>().ok());
        pinned.unwrap_or_else(|| std::collections::hash_map::RandomState::new().hash_one(SEED)) | 1
    })
}

#[derive(Clone, Copy)]
pub(crate) struct FastHasher(u64);

impl Default for FastHasher {
    fn default() -> Self {
        FastHasher(process_seed())
    }
}

#[derive(Clone, Copy)]
pub(crate) struct FastBuild(u64);

impl Default for FastBuild {
    fn default() -> Self {
        FastBuild(process_seed())
    }
}

impl BuildHasher for FastBuild {
    type Hasher = FastHasher;

    fn build_hasher(&self) -> FastHasher {
        FastHasher(self.0)
    }
}

impl FastHasher {
    fn add(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(SEED);
    }
}

impl Hasher for FastHasher {
    fn write(&mut self, bytes: &[u8]) {
        for chunk in bytes.chunks(8) {
            let mut word = [0u8; 8];
            for (to, from) in word.iter_mut().zip(chunk) {
                *to = *from;
            }
            self.add(u64::from_le_bytes(word));
        }
    }

    fn write_u8(&mut self, n: u8) {
        self.add(u64::from(n));
    }

    fn write_u32(&mut self, n: u32) {
        self.add(u64::from(n));
    }

    fn write_u64(&mut self, n: u64) {
        self.add(n);
    }

    fn write_usize(&mut self, n: usize) {
        self.add(n as u64);
    }

    fn finish(&self) -> u64 {
        self.0.rotate_left(26)
    }
}

pub(crate) type FastMap<K, V> = HashMap<K, V, FastBuild>;
pub(crate) type FastSet<K> = HashSet<K, FastBuild>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_seed_is_per_process_and_maps_still_work() {
        assert_ne!(process_seed(), 0);
        assert_eq!(FastHasher::default().0, process_seed());
        assert_eq!(FastBuild::default().0, process_seed());
        let mut map: FastMap<u32, u32> = FastMap::default();
        for k in 0..10_000u32 {
            map.insert(k, k * 2);
        }
        assert!((0..10_000u32).all(|k| map.get(&k) == Some(&(k * 2))));
        let hash = |seed: u64, word: u64| {
            let mut h = FastHasher(seed);
            h.write_u64(word);
            h.finish()
        };
        let seen: HashSet<u64> = (0..100_000u64).map(|w| hash(process_seed(), w)).collect();
        assert_eq!(seen.len(), 100_000);
        let pair = |seed: u64, a: u64, b: u64| {
            let mut h = FastHasher(seed);
            h.write_u64(a);
            h.write_u64(b);
            h.finish()
        };
        assert_ne!(pair(1, 7, 9), pair(3, 7, 9));
        assert_ne!(pair(process_seed(), 7, 9), pair(process_seed() ^ 2, 7, 9));
    }
}
