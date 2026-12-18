//! String and format helpers (port of the string half of `src/util/vg_signals.vg`;
//! the human-readable formats are 1.x misc/vangui_format.h).

use crate::core::number_format::{sprintf, strtof, Arg};

#[inline]
fn is_space(c: u8) -> bool { matches!(c, b' ' | b'\t' | b'\r' | b'\n' | 0x0B | 0x0C) }

/// Trims spaces, tabs, CR, LF, VT and FF.
pub fn string_trim(s: &str) -> String {
    let b = s.as_bytes();
    let (mut a, mut e) = (0, b.len());
    while a < e && is_space(b[a]) { a += 1; }
    while e > a && is_space(b[e - 1]) { e -= 1; }
    s[a..e].to_string()
}

/// `format_bytes(1536.0, false, 1) == "1.5 kB"`; binary uses KiB / MiB. Non-finite gives "?".
pub fn format_bytes(bytes: f64, binary: bool, decimals: i32) -> String {
    if !bytes.is_finite() { return "?".into(); }
    const SI: [&str; 7] = ["B", "kB", "MB", "GB", "TB", "PB", "EB"];
    const IEC: [&str; 7] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"];
    let decimals = decimals.clamp(0, 6);
    let step = if binary { 1024.0 } else { 1000.0 };
    let neg = bytes < 0.0;
    let mut v = if neg { -bytes } else { bytes };
    let mut unit = 0usize;
    while v >= step && unit < 6 {
        v /= step;
        unit += 1;
    }
    let p = 10f64.powi(decimals);
    if unit < 6 && (v * p + 0.5).floor() / p >= step {
        // 999.96 kB -> 1.0 MB
        v /= step;
        unit += 1;
    }
    let sign = if neg { "-" } else { "" };
    if unit == 0 {
        sprintf("%s%.0f B", &[Arg::S(sign), Arg::F(v)])
    } else {
        sprintf("%s%.*f %s", &[Arg::S(sign), Arg::I(decimals as i64), Arg::F(v), Arg::S(if binary { IEC[unit] } else { SI[unit] })])
    }
}

/// `format_duration(3725.0, 2) == "1h 2m"` (at most `parts` units); under a second in ms.
pub fn format_duration(seconds: f64, parts: i32) -> String {
    if !seconds.is_finite() { return "?".into(); }
    let neg = seconds < 0.0;
    let s = (if neg { -seconds } else { seconds }).min(1e15);
    if s < 1.0 { return sprintf("%s%.0fms", &[Arg::S(if neg { "-" } else { "" }), Arg::F(s * 1000.0)]); }
    const UNIT_S: [i64; 4] = [86400, 3600, 60, 1];
    const UNIT_N: [&str; 4] = ["d", "h", "m", "s"];
    let mut total = (s + 0.5).floor() as i64;
    let mut out = String::from(if neg { "-" } else { "" });
    let limit = if parts > 0 { parts } else { 1 };
    let mut shown = 0;
    for u in 0..4 {
        if shown >= limit { break; }
        let q = total / UNIT_S[u];
        if q == 0 && (shown == 0 || u == 3) { continue; }
        if shown > 0 && q == 0 { break; } // "2h 0m" reads better as "2h"
        total -= q * UNIT_S[u];
        if shown > 0 { out.push(' '); }
        out += &format!("{q}{}", UNIT_N[u]);
        shown += 1;
    }
    if shown == 0 { "0s".into() } else { out }
}

/// "just now", "5 min ago", "yesterday", "in 3 days"; positive = past.
pub fn format_relative_time(seconds_ago: f64) -> String {
    if !seconds_ago.is_finite() { return "?".into(); }
    let future = seconds_ago < 0.0;
    let s = if future { -seconds_ago } else { seconds_ago };
    if s < 45.0 { return if future { "in a moment" } else { "just now" }.into(); }
    struct Unit {
        below: f64,
        seconds: f64,
        one: &'static str,
        many: &'static str,
    }
    const UNITS: [Unit; 6] = [
        Unit { below: 2700.0, seconds: 60.0, one: "1 min", many: "min" },
        Unit { below: 79200.0, seconds: 3600.0, one: "1 hour", many: "hours" },
        Unit { below: 604800.0, seconds: 86400.0, one: "1 day", many: "days" },
        Unit { below: 2592000.0, seconds: 604800.0, one: "1 week", many: "weeks" },
        Unit { below: 28927800.0, seconds: 2629800.0, one: "1 month", many: "months" },
        Unit { below: 1e300, seconds: 31557600.0, one: "1 year", many: "years" },
    ];
    let mut u = 0usize;
    while u + 1 < UNITS.len() && s >= UNITS[u].below { u += 1; }
    let count = (s / UNITS[u].seconds + 0.5).floor();
    let n: i64 = if count < 1.0 { 1 } else if count > 2e9 { 2_000_000_000 } else { count as i64 };
    if u == 2 && n == 1 { return if future { "tomorrow" } else { "yesterday" }.into(); }
    let amount = if n <= 1 { UNITS[u].one.to_string() } else { format!("{n} {}", UNITS[u].many) };
    if future { format!("in {amount}") } else { format!("{amount} ago") }
}

/// Splits on `sep`; empty segments are kept ("a,,b" -> 3 parts).
pub fn string_split(s: &str, sep: char) -> Vec<String> { s.split(sep).map(|p| p.to_string()).collect() }

pub fn string_join(parts: &[String], sep: &str) -> String { parts.join(sep) }
pub fn string_starts_with(s: &str, prefix: &str) -> bool { s.starts_with(prefix) }
pub fn string_ends_with(s: &str, suffix: &str) -> bool { s.ends_with(suffix) }
/// ASCII lower-case.
pub fn string_to_lower(s: &str) -> String { s.to_ascii_lowercase() }
/// ASCII upper-case.
pub fn string_to_upper(s: &str) -> String { s.to_ascii_uppercase() }

fn copy_number(s: &str) -> Option<String> {
    let t = string_trim(s);
    if t.is_empty() || t.len() >= 64 { None } else { Some(t) }
}

/// Strict parse (strtoll, base 10): trailing garbage returns the fallback;
/// out-of-range values saturate to the i32 limits.
pub fn string_to_int(s: &str, fallback: i32) -> i32 {
    let Some(buf) = copy_number(s) else { return fallback };
    let b = buf.as_bytes();
    let mut i = 0;
    while i < b.len() && is_space(b[i]) { i += 1; }
    let neg = match b.get(i) {
        Some(b'-') => {
            i += 1;
            true
        }
        Some(b'+') => {
            i += 1;
            false
        }
        _ => false,
    };
    let start = i;
    let mut v: i128 = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        if v < i64::MAX as i128 + 2 { v = v * 10 + (b[i] - b'0') as i128; }
        i += 1;
    }
    if i == start { return fallback; }
    while i < b.len() && (b[i] == b' ' || b[i] == b'\t') { i += 1; }
    if i != b.len() { return fallback; }
    let v = if neg { -v } else { v };
    // strtoll saturates at the long long limits; then clamp to i32.
    let v = v.clamp(i64::MIN as i128, i64::MAX as i128);
    v.clamp(i32::MIN as i128, i32::MAX as i128) as i32
}

/// Strict parse (strtof): trailing garbage or a non-finite result returns the fallback.
pub fn string_to_float(s: &str, fallback: f32) -> f32 {
    let Some(buf) = copy_number(s) else { return fallback };
    let Some((v, used)) = strtof(&buf) else { return fallback };
    if used == 0 { return fallback; }
    let rest = &buf.as_bytes()[used..];
    if rest.iter().any(|&c| c != b' ' && c != b'\t') { return fallback; }
    if v.is_finite() { v } else { fallback }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        assert_eq!(format_bytes(1536.0, false, 1), "1.5 kB");
        assert_eq!(format_bytes(999_960.0, false, 1), "1.0 MB");
        assert_eq!(format_bytes(512.0, true, 1), "512 B");
        assert_eq!(format_bytes(-2048.0, true, 0), "-2 KiB");
        assert_eq!(format_bytes(f64::NAN, false, 1), "?");
        assert_eq!(format_duration(3725.0, 2), "1h 2m");
        assert_eq!(format_duration(7200.0, 2), "2h");
        assert_eq!(format_duration(0.25, 2), "250ms");
        assert_eq!(format_duration(59.6, 3), "1m");
        assert_eq!(format_relative_time(10.0), "just now");
        assert_eq!(format_relative_time(300.0), "5 min ago");
        assert_eq!(format_relative_time(86400.0), "yesterday");
        assert_eq!(format_relative_time(-3.0 * 86400.0), "in 3 days");
    }

    #[test]
    fn strings() {
        assert_eq!(string_trim("  a b \t\n"), "a b");
        assert_eq!(string_split("a,,b", ','), vec!["a", "", "b"]);
        assert_eq!(string_to_int(" 42 ", 0), 42);
        assert_eq!(string_to_int("42x", -1), -1);
        assert_eq!(string_to_int("99999999999", 0), i32::MAX);
        assert_eq!(string_to_float("1.5\t", 0.0), 1.5);
        assert_eq!(string_to_float("inf", 7.0), 7.0);
        assert_eq!(string_to_float("abc", 3.0), 3.0);
    }
}
