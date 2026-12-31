//! Maps keyed by a raw FormID.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

/// A hash of one 32-bit FormID: a multiplication, mixed. The standard hasher is built for
/// keys an attacker picks; for the two million of a large load order it took most of the
/// time a start spent on its indexes [design]. The order of iteration is no more fixed than
/// with the standard one: sort before it shows.
#[derive(Debug, Default, Clone, Copy)]
pub struct IdHasher(u64);

impl Hasher for IdHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = self.0.wrapping_mul(0x517C_C1B7_2722_0A95).wrapping_add(u64::from(b));
        }
    }

    #[inline]
    fn write_u32(&mut self, id: u32) {
        let x = u64::from(id).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        self.0 = x ^ (x >> 32);
    }
}

/// [`HashMap`] keyed by a FormID, with [`IdHasher`].
pub type IdMap<V> = HashMap<u32, V, BuildHasherDefault<IdHasher>>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighbouring_ids_and_other_plugins_fall_apart() {
        let mut low = [0u32; 128];
        let mut top = [0u32; 128];
        for id in (0..64u32).flat_map(|p| (0..256u32).map(move |i| (p << 24) | (0x800 + i))) {
            let mut h = IdHasher::default();
            h.write_u32(id);
            low[(h.finish() & 127) as usize] += 1;
            top[(h.finish() >> 57) as usize] += 1;
        }
        // 16,384 ids over 128 places: 128 each, never many times that.
        assert!(low.iter().chain(&top).all(|&n| (32..=384).contains(&n)), "{low:?} {top:?}");
    }
}
