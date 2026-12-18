//! ID hashing (port of `src/core/vg_id.vg`).
//!
//! What it does: turns labels, integers and pointers into 64-bit FNV-1a
//! identities seeded by the ID stack, so the same label under different
//! parents never collides. "Label###id" hashes only the "###id" part, so a
//! visible label can change without changing the item's identity.
//!
//! The ID-stack methods (`push_id`, `pop_id`, `get_id`) live on
//! [`crate::Context`] in `core/context.rs`; the hashing here is pure.

use super::types::Id;

const FNV_OFFSET_BASIS: u64 = 14_695_981_039_346_656_037;
const FNV_PRIME: u64 = 1_099_511_628_211;

#[inline]
fn fnv1a_64(data: &[u8], seed: u64) -> u64 {
    let mut hash = seed ^ FNV_OFFSET_BASIS;
    for &b in data {
        hash ^= b as u64;
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

/// Hash of a label (bytes), seeded by `seed`. A `"###"` in the label means only
/// the part from `"###"` on is hashed.
pub fn hash_bytes(s: &[u8], seed: Id) -> Id {
    let s = match s.windows(3).position(|w| w == b"###") {
        Some(p) => &s[p..],
        None => s,
    };
    Id(fnv1a_64(s, seed.0))
}

/// Hash of a label, seeded by `seed` (`hash_string`).
#[inline]
pub fn hash_str(s: &str, seed: Id) -> Id { hash_bytes(s.as_bytes(), seed) }

/// Hash of an integer (its four little-endian bytes, as `std::bit_cast` on x86).
#[inline]
pub fn hash_int(n: i32, seed: Id) -> Id { Id(fnv1a_64(&n.to_le_bytes(), seed.0)) }

/// Hash of an address (`hash_ptr`); pass the pointer value as `usize`.
#[inline]
pub fn hash_ptr(ptr: usize, seed: Id) -> Id { Id(fnv1a_64(&ptr.to_le_bytes(), seed.0)) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fnv_vectors() {
        // FNV-1a 64 of "" and "a" with a zero seed (seed ^ basis = basis).
        assert_eq!(hash_str("", Id::NONE).0, 0xcbf2_9ce4_8422_2325);
        assert_eq!(hash_str("a", Id::NONE).0, 0xaf63_dc4c_8601_ec8c);
    }

    #[test]
    fn triple_hash_keeps_identity() {
        assert_eq!(hash_str("Score: 10###score", Id(7)), hash_str("Score: 99###score", Id(7)));
        assert_ne!(hash_str("a##b", Id::NONE), hash_str("a##c", Id::NONE));
        assert_ne!(hash_str("x", Id(1)), hash_str("x", Id(2)));
    }

    #[test]
    fn int_hash_uses_le_bytes() {
        assert_eq!(hash_int(1, Id::NONE), Id(fnv1a_64(&[1, 0, 0, 0], 0)));
    }
}
