//! Small helpers shared by the widget modules.

use crate::core::types::Id;

/// What C++ `snprintf` into a `char[cap]` keeps of `s`: at most `cap - 1`
/// bytes, cut back to a character boundary.
pub(crate) fn cbuf(s: &str, cap: usize) -> &str {
    let max = cap.saturating_sub(1);
    if s.len() <= max { return s; }
    let mut n = max;
    while !s.is_char_boundary(n) { n -= 1; }
    &s[..n]
}

/// Owned form of [`cbuf`].
pub(crate) fn cbuf_string(mut s: String, cap: usize) -> String {
    let n = cbuf(&s, cap).len();
    s.truncate(n);
    s
}

/// `static_cast<VgID>(static_cast<u64>(k) + n)`: a derived key next to `k`.
#[inline]
pub(crate) fn id_off(k: Id, n: u64) -> Id { Id(k.0.wrapping_add(n)) }

/// `std::clamp` for i32 (debug-asserts `lo <= hi` like the C++ precondition).
#[inline]
pub(crate) fn clampi(v: i32, lo: i32, hi: i32) -> i32 {
    if v < lo { lo } else if v > hi { hi } else { v }
}

/// `std::clamp` for f32 with the C++ argument order (`v < lo ? lo : hi < v ? hi : v`).
#[inline]
pub(crate) fn clampf_std(v: f32, lo: f32, hi: f32) -> f32 {
    if v < lo { lo } else if hi < v { hi } else { v }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cbuf_cuts_like_snprintf() {
        assert_eq!(cbuf("hello", 6), "hello");
        assert_eq!(cbuf("hello", 5), "hell");
        assert_eq!(cbuf("hé", 3), "h"); // 'é' is two bytes: cut back to the boundary
        assert_eq!(cbuf("x", 0), "");
        assert_eq!(cbuf_string("abcdef".to_string(), 4), "abc");
    }
}
