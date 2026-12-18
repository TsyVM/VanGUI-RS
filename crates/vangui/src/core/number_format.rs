//! Numbers as text: a C `printf` emulation, `std::from_chars`-style parsing
//! and the safe-format helpers of sliders, drags and numeric inputs (port of
//! `src/widgets/vg_number_format.h` and the C runtime behaviour the C++ code
//! relies on).
//!
//! VanGUI's public API takes printf formats for values (`"%.3f"`, `"%d"`,
//! `"%08X"`); widgets show what `snprintf` would print. [`sprintf`] produces
//! the same text as the MSVC Universal CRT for the conversions VanGUI uses
//! (`d i u o x X f F e E g G a A c s %`, with flags, width, precision and
//! ignored length modifiers), including correctly rounded floats (ties to
//! even), two-digit exponents and `inf` / `nan` / `-nan(ind)`. The golden
//! vectors in `tests/golden/number_format.txt` come from the C++ runtime.

/// One `printf` argument.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Arg<'a> {
    I(i64),
    U(u64),
    F(f64),
    S(&'a str),
}

impl From<i64> for Arg<'_> { fn from(v: i64) -> Self { Arg::I(v) } }
impl From<i32> for Arg<'_> { fn from(v: i32) -> Self { Arg::I(v as i64) } }
impl From<u64> for Arg<'_> { fn from(v: u64) -> Self { Arg::U(v) } }
impl From<u32> for Arg<'_> { fn from(v: u32) -> Self { Arg::U(v as u64) } }
impl From<f64> for Arg<'_> { fn from(v: f64) -> Self { Arg::F(v) } }
impl From<f32> for Arg<'_> { fn from(v: f32) -> Self { Arg::F(v as f64) } }
impl<'a> From<&'a str> for Arg<'a> { fn from(v: &'a str) -> Self { Arg::S(v) } }

#[derive(Default, Clone, Copy)]
struct Spec {
    left: bool,
    plus: bool,
    space: bool,
    alt: bool,
    zero: bool,
    width: usize,
    precision: Option<usize>,
}

/// Formats like C `snprintf(buf, SIZE_MAX, fmt, args...)`. Missing arguments
/// format as zero / empty; an unknown conversion is copied as text.
pub fn sprintf(fmt: &str, args: &[Arg<'_>]) -> String {
    let b = fmt.as_bytes();
    let mut out = String::with_capacity(fmt.len() + 16);
    let mut next_arg = 0usize;
    let take = |next_arg: &mut usize| -> Option<Arg<'_>> {
        let a = args.get(*next_arg).copied();
        *next_arg += 1;
        a
    };
    let mut i = 0usize;
    while i < b.len() {
        if b[i] != b'%' {
            // Copy the run of literal text (keeps UTF-8 intact).
            let start = i;
            while i < b.len() && b[i] != b'%' {
                i += 1;
            }
            out.push_str(&fmt[start..i]);
            continue;
        }
        let start = i;
        i += 1;
        if i < b.len() && b[i] == b'%' {
            out.push('%');
            i += 1;
            continue;
        }
        let mut s = Spec::default();
        while i < b.len() {
            match b[i] {
                b'-' => s.left = true,
                b'+' => s.plus = true,
                b' ' => s.space = true,
                b'#' => s.alt = true,
                b'0' => s.zero = true,
                _ => break,
            }
            i += 1;
        }
        if i < b.len() && b[i] == b'*' {
            let w = match take(&mut next_arg) {
                Some(Arg::I(v)) => v,
                Some(Arg::U(v)) => v as i64,
                _ => 0,
            };
            if w < 0 {
                s.left = true;
            }
            s.width = w.unsigned_abs().min(1 << 20) as usize;
            i += 1;
        } else {
            while i < b.len() && b[i].is_ascii_digit() {
                s.width = (s.width * 10 + (b[i] - b'0') as usize).min(1 << 20);
                i += 1;
            }
        }
        if i < b.len() && b[i] == b'.' {
            i += 1;
            if i < b.len() && b[i] == b'*' {
                let p = match take(&mut next_arg) {
                    Some(Arg::I(v)) => v,
                    Some(Arg::U(v)) => v as i64,
                    _ => 0,
                };
                s.precision = if p < 0 { None } else { Some((p as usize).min(1 << 20)) };
                i += 1;
            } else {
                let mut p = 0usize;
                while i < b.len() && b[i].is_ascii_digit() {
                    p = (p * 10 + (b[i] - b'0') as usize).min(1 << 20);
                    i += 1;
                }
                s.precision = Some(p);
            }
        }
        // Length modifiers (including MSVC's I32 / I64): the argument is typed already.
        loop {
            if i < b.len() && b"hlLqjzt".contains(&b[i]) {
                i += 1;
            } else if b[i..].starts_with(b"I64") || b[i..].starts_with(b"I32") {
                i += 3;
            } else if i < b.len() && b[i] == b'I' {
                i += 1;
            } else {
                break;
            }
        }
        if i >= b.len() {
            out.push_str(&fmt[start..]);
            break;
        }
        let conv = b[i];
        i += 1;
        let body = match conv {
            b'd' | b'i' => {
                let v = match take(&mut next_arg) {
                    Some(Arg::I(v)) => v,
                    Some(Arg::U(v)) => v as i64,
                    Some(Arg::F(v)) => v as i64,
                    _ => 0,
                };
                fmt_signed(v, &s)
            }
            b'u' | b'o' | b'x' | b'X' => {
                let v = match take(&mut next_arg) {
                    Some(Arg::U(v)) => v,
                    Some(Arg::I(v)) => v as u64,
                    Some(Arg::F(v)) => v as u64,
                    _ => 0,
                };
                fmt_unsigned(v, conv, &s)
            }
            b'f' | b'F' | b'e' | b'E' | b'g' | b'G' | b'a' | b'A' => {
                let v = match take(&mut next_arg) {
                    Some(Arg::F(v)) => v,
                    Some(Arg::I(v)) => v as f64,
                    Some(Arg::U(v)) => v as f64,
                    _ => 0.0,
                };
                fmt_float(v, conv, &s)
            }
            b'c' => {
                let c = match take(&mut next_arg) {
                    Some(Arg::I(v)) => v as u32,
                    Some(Arg::U(v)) => v as u32,
                    _ => 0,
                };
                let ch = char::from_u32(c & 0xFF).unwrap_or('?');
                pad(String::new(), ch.to_string(), &Spec { zero: false, ..s })
            }
            b's' => {
                let st = match take(&mut next_arg) {
                    Some(Arg::S(v)) => v,
                    _ => "(null)",
                };
                let mut t: String = match s.precision {
                    Some(p) => {
                        let mut end = p.min(st.len());
                        while end > 0 && !st.is_char_boundary(end) {
                            end -= 1;
                        }
                        st[..end].to_owned()
                    }
                    None => st.to_owned(),
                };
                if t.len() < s.width {
                    let fill = " ".repeat(s.width - t.len());
                    t = if s.left { t + &fill } else { fill + &t };
                }
                t
            }
            _ => fmt[start..i].to_owned(),
        };
        out.push_str(&body);
    }
    out
}

/// Pads `sign_prefix + digits` to the width: spaces, or zeros between the
/// prefix and the digits.
fn pad(prefix: String, digits: String, s: &Spec) -> String {
    let len = prefix.len() + digits.len();
    if len >= s.width {
        return prefix + &digits;
    }
    let n = s.width - len;
    if s.left {
        prefix + &digits + &" ".repeat(n)
    } else if s.zero {
        prefix + &"0".repeat(n) + &digits
    } else {
        " ".repeat(n) + &prefix + &digits
    }
}

fn int_digits(mut v: u64, radix: u64, upper: bool) -> String {
    if v == 0 {
        return "0".into();
    }
    let table: &[u8; 16] = if upper { b"0123456789ABCDEF" } else { b"0123456789abcdef" };
    let mut buf = Vec::with_capacity(24);
    while v > 0 {
        buf.push(table[(v % radix) as usize]);
        v /= radix;
    }
    buf.reverse();
    String::from_utf8(buf).expect("ascii")
}

fn apply_int_precision(mut digits: String, s: &Spec) -> String {
    if let Some(p) = s.precision {
        if p == 0 && digits == "0" {
            digits.clear();
        }
        if digits.len() < p {
            digits = "0".repeat(p - digits.len()) + &digits;
        }
    }
    digits
}

fn fmt_signed(v: i64, s: &Spec) -> String {
    let digits = apply_int_precision(int_digits(v.unsigned_abs(), 10, false), s);
    let prefix = if v < 0 { "-" } else if s.plus { "+" } else if s.space { " " } else { "" }.to_owned();
    // The 0 flag is ignored when a precision is given.
    let spec = Spec { zero: s.zero && s.precision.is_none() && !s.left, ..*s };
    pad(prefix, digits, &spec)
}

fn fmt_unsigned(v: u64, conv: u8, s: &Spec) -> String {
    let (radix, upper) = match conv {
        b'o' => (8, false),
        b'x' => (16, false),
        b'X' => (16, true),
        _ => (10, false),
    };
    let mut digits = apply_int_precision(int_digits(v, radix, upper), s);
    let mut prefix = String::new();
    if s.alt {
        match conv {
            b'o' if !digits.starts_with('0') => digits.insert(0, '0'),
            b'x' if v != 0 => prefix.push_str("0x"),
            b'X' if v != 0 => prefix.push_str("0X"),
            _ => {}
        }
    }
    let spec = Spec { zero: s.zero && s.precision.is_none() && !s.left, ..*s };
    pad(prefix, digits, &spec)
}

/// `inf` / `nan` as the MSVC runtime prints them.
fn non_finite(v: f64, upper: bool) -> (bool, String) {
    let neg = v.is_sign_negative();
    let body = if v.is_infinite() {
        "inf"
    } else {
        let bits = v.to_bits() & 0x000F_FFFF_FFFF_FFFF;
        if bits & 0x0008_0000_0000_0000 == 0 {
            "nan(snan)"
        } else if neg && bits == 0x0008_0000_0000_0000 {
            "nan(ind)"
        } else {
            "nan"
        }
    };
    (neg, if upper { body.to_ascii_uppercase() } else { body.to_owned() })
}

/// Mantissa digits and exponent of `v` (finite, >= 0) in `%.{p}e` form.
fn exp_parts(v: f64, p: usize) -> (String, i32) {
    let t = format!("{:.*e}", p, v);
    let (m, e) = t.split_once('e').expect("exponent");
    (m.to_owned(), e.parse::<i32>().expect("exponent digits"))
}

fn exp_string(mantissa: &str, exp: i32, upper: bool) -> String {
    let sign = if exp < 0 { '-' } else { '+' };
    let e = exp.unsigned_abs();
    format!("{mantissa}{}{sign}{e:02}", if upper { 'E' } else { 'e' })
}

fn strip_trailing_zeros(mut t: String) -> String {
    if let Some(dot) = t.find('.') {
        let mut end = t.len();
        while end > dot + 1 && t.as_bytes()[end - 1] == b'0' {
            end -= 1;
        }
        if end == dot + 1 {
            end = dot;
        }
        t.truncate(end);
    }
    t
}

fn hex_float(a: f64, p: Option<usize>, upper: bool, alt: bool) -> String {
    let bits = a.to_bits();
    let exp_bits = ((bits >> 52) & 0x7FF) as i32;
    let mut mant = bits & 0x000F_FFFF_FFFF_FFFF;
    let (mut lead, exp) = if exp_bits == 0 {
        if mant == 0 { (0u64, 0) } else { (0u64, -1022) }
    } else {
        (1u64, exp_bits - 1023)
    };
    let mut digits = 13usize;
    if let Some(p) = p {
        if p < 13 {
            // Round the 52-bit fraction to p hex digits, ties to even.
            let drop = (13 - p) * 4;
            let full = (lead << 52) | mant;
            let rem = full & ((1u64 << drop) - 1);
            let half = 1u64 << (drop - 1);
            let mut kept = full >> drop;
            if rem > half || (rem == half && kept & 1 == 1) {
                kept += 1;
            }
            // A carry into the leading digit is kept there ("0x2.000p+1023"),
            // as MSVC prints it, rather than renormalized.
            lead = kept >> (p * 4);
            mant = (kept & ((1u64 << (p * 4)) - 1)) << drop;
            digits = p;
        }
    }
    let mut frac = format!("{:013x}", mant);
    frac.truncate(digits);
    if let Some(p) = p {
        while frac.len() < p {
            frac.push('0');
        }
    }
    let mut t = format!("0x{lead}");
    if !frac.is_empty() || alt {
        t.push('.');
        t.push_str(&frac);
    }
    t.push_str(&format!("p{}{}", if exp < 0 { '-' } else { '+' }, exp.unsigned_abs()));
    if upper { t.to_ascii_uppercase() } else { t }
}

fn fmt_float(v: f64, conv: u8, s: &Spec) -> String {
    let upper = conv.is_ascii_uppercase();
    if !v.is_finite() {
        let (neg, body) = non_finite(v, upper);
        let mut t = if neg { format!("-{body}") } else { body.clone() };
        // MSVC quirk: '#' with precision 0 forces a decimal point into
        // "inf" / "nan" as well, after the first character of what was
        // formatted ("i.nf", "-.inf"; a '+' / ' ' sign is added afterwards);
        // %a writes "-0x." before a negative one.
        if s.alt && s.precision == Some(0) {
            match conv {
                b'f' | b'F' | b'e' | b'E' => t.insert(1, '.'),
                b'a' | b'A' if neg => t = format!("-{}.{}", if upper { "0X" } else { "0x" }, body),
                b'a' | b'A' => t.insert(1, '.'),
                _ => {}
            }
        }
        if !neg {
            t = format!("{}{t}", if s.plus { "+" } else if s.space { " " } else { "" });
        }
        return pad(String::new(), t, &Spec { zero: false, ..*s });
    }
    let neg = v.is_sign_negative();
    let a = v.abs();
    let body = match conv {
        b'f' | b'F' => {
            let p = s.precision.unwrap_or(6);
            let mut t = format!("{:.*}", p, a);
            if s.alt && p == 0 {
                t.push('.');
            }
            t
        }
        b'e' | b'E' => {
            let p = s.precision.unwrap_or(6);
            let (mut m, e) = exp_parts(a, p);
            if s.alt && p == 0 {
                m.push('.');
            }
            exp_string(&m, e, upper)
        }
        b'g' | b'G' => {
            let p = match s.precision {
                Some(0) => 1,
                Some(p) => p,
                None => 6,
            };
            let (m, x) = exp_parts(a, p - 1);
            if (x as i64) < p as i64 && x >= -4 {
                let t = format!("{:.*}", (p as i64 - 1 - x as i64) as usize, a);
                if s.alt {
                    if t.contains('.') { t } else { t + "." }
                } else {
                    strip_trailing_zeros(t)
                }
            } else {
                let m = if s.alt {
                    if m.contains('.') { m } else { m + "." }
                } else {
                    strip_trailing_zeros(m)
                };
                exp_string(&m, x, upper)
            }
        }
        _ => hex_float(a, s.precision, upper, s.alt),
    };
    let prefix = if neg { "-" } else if s.plus { "+" } else if s.space { " " } else { "" }.to_owned();
    if (conv == b'a' || conv == b'A') && s.zero && !s.left {
        // Zeros go after "0x".
        let (hp, rest) = body.split_at(2);
        return pad(prefix + hp, rest.to_owned(), s);
    }
    pad(prefix, body, &Spec { zero: s.zero && !s.left, ..*s })
}

// ---------------------------------------------------------------------------
// Number types of the scalar widgets (`VgDataType`)
// ---------------------------------------------------------------------------

/// The scalar types of `slider_scalar` / `drag_scalar` / `input_scalar`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum DataType {
    S8,
    U8,
    S16,
    U16,
    S32,
    U32,
    S64,
    U64,
    Float,
    Double,
}

impl DataType {
    /// Size in bytes.
    pub const fn size(self) -> usize {
        match self {
            DataType::S8 | DataType::U8 => 1,
            DataType::S16 | DataType::U16 => 2,
            DataType::S32 | DataType::U32 | DataType::Float => 4,
            DataType::S64 | DataType::U64 | DataType::Double => 8,
        }
    }
    /// Default printf format.
    pub const fn default_format(self) -> &'static str {
        match self {
            DataType::S8 | DataType::S16 | DataType::S32 => "%d",
            DataType::U8 | DataType::U16 | DataType::U32 => "%u",
            DataType::S64 => "%lld",
            DataType::U64 => "%llu",
            DataType::Float => "%.3f",
            DataType::Double => "%.6f",
        }
    }
}

/// A numeric type usable by the scalar widgets.
pub trait Scalar: Copy + PartialOrd + PartialEq + Default + core::fmt::Debug + 'static {
    const IS_FLOAT: bool;
    const IS_UNSIGNED: bool;
    const DATA_TYPE: DataType;
    const MIN: Self;
    const MAX: Self;
    fn to_f64(self) -> f64;
    /// Saturating conversion: NaN -> 0, out of range -> the nearest limit.
    fn saturate_from(v: f64) -> Self;
    fn to_arg(self) -> Arg<'static>;
    /// `a + b` without overflow (integers saturate, floats are plain).
    fn saturating_add(self, b: Self) -> Self;
    fn saturating_sub(self, b: Self) -> Self;
    /// `std::from_chars` on the start of `s`.
    fn from_chars(s: &str) -> Option<Self>;
}

macro_rules! scalar_int {
    ($t:ty, $dt:ident, $unsigned:expr) => {
        impl Scalar for $t {
            const IS_FLOAT: bool = false;
            const IS_UNSIGNED: bool = $unsigned;
            const DATA_TYPE: DataType = DataType::$dt;
            const MIN: Self = <$t>::MIN;
            const MAX: Self = <$t>::MAX;
            fn to_f64(self) -> f64 { self as f64 }
            fn saturate_from(v: f64) -> Self {
                if v.is_nan() {
                    return 0;
                }
                let lo = <$t>::MIN as f64;
                let hi = <$t>::MAX as f64; // rounds up to 2^N for 64-bit
                if v <= lo {
                    return <$t>::MIN;
                }
                if v >= hi {
                    return <$t>::MAX;
                }
                v as $t
            }
            fn to_arg(self) -> Arg<'static> { if $unsigned { Arg::U(self as u64) } else { Arg::I(self as i64) } }
            fn saturating_add(self, b: Self) -> Self { <$t>::saturating_add(self, b) }
            fn saturating_sub(self, b: Self) -> Self { <$t>::saturating_sub(self, b) }
            fn from_chars(s: &str) -> Option<Self> {
                // The minus sign is only recognised for signed types.
                if $unsigned && s.starts_with('-') {
                    return None;
                }
                from_chars_int(s).and_then(|v| <$t>::try_from(v).ok())
            }
        }
    };
}
scalar_int!(i8, S8, false);
scalar_int!(u8, U8, true);
scalar_int!(i16, S16, false);
scalar_int!(u16, U16, true);
scalar_int!(i32, S32, false);
scalar_int!(u32, U32, true);
scalar_int!(i64, S64, false);
scalar_int!(u64, U64, true);

impl Scalar for f32 {
    const IS_FLOAT: bool = true;
    const IS_UNSIGNED: bool = false;
    const DATA_TYPE: DataType = DataType::Float;
    const MIN: Self = f32::MIN;
    const MAX: Self = f32::MAX;
    fn to_f64(self) -> f64 { self as f64 }
    fn saturate_from(v: f64) -> Self {
        if !v.is_finite() {
            return if v.is_nan() { 0.0 } else if v > 0.0 { f32::MAX } else { f32::MIN };
        }
        v.clamp(f32::MIN as f64, f32::MAX as f64) as f32
    }
    fn to_arg(self) -> Arg<'static> { Arg::F(self as f64) }
    fn saturating_add(self, b: Self) -> Self { self + b }
    fn saturating_sub(self, b: Self) -> Self { self - b }
    fn from_chars(s: &str) -> Option<Self> {
        let (t, nonzero) = float_prefix(s)?;
        if let Some(special) = special_float(t) {
            return Some(special as f32);
        }
        let v: f32 = t.parse().ok()?;
        float_range_ok(v as f64, v == 0.0, nonzero).then_some(v)
    }
}

impl Scalar for f64 {
    const IS_FLOAT: bool = true;
    const IS_UNSIGNED: bool = false;
    const DATA_TYPE: DataType = DataType::Double;
    const MIN: Self = f64::MIN;
    const MAX: Self = f64::MAX;
    fn to_f64(self) -> f64 { self }
    fn saturate_from(v: f64) -> Self {
        if !v.is_finite() {
            return if v.is_nan() { 0.0 } else if v > 0.0 { f64::MAX } else { f64::MIN };
        }
        v
    }
    fn to_arg(self) -> Arg<'static> { Arg::F(self) }
    fn saturating_add(self, b: Self) -> Self { self + b }
    fn saturating_sub(self, b: Self) -> Self { self - b }
    fn from_chars(s: &str) -> Option<Self> {
        let (t, nonzero) = float_prefix(s)?;
        if let Some(special) = special_float(t) {
            return Some(special);
        }
        let v: f64 = t.parse().ok()?;
        float_range_ok(v, v == 0.0, nonzero).then_some(v)
    }
}

/// `std::from_chars` for integers (base 10): optional `-`, digits; stops at
/// the first other character; `None` without digits or on overflow.
pub fn from_chars_int(s: &str) -> Option<i128> {
    let b = s.as_bytes();
    let mut i = 0;
    let neg = b.first() == Some(&b'-');
    if neg {
        i = 1;
    }
    let start = i;
    let mut v: i128 = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        v = v.checked_mul(10)?.checked_add((b[i] - b'0') as i128)?;
        if v > u64::MAX as i128 + 1 {
            return None;
        }
        i += 1;
    }
    if i == start {
        return None;
    }
    Some(if neg { -v } else { v })
}

/// The longest prefix of `s` that `std::from_chars` (general format) reads,
/// and whether its digits are nonzero.
fn float_prefix(s: &str) -> Option<(&str, bool)> {
    let b = s.as_bytes();
    let mut i = 0;
    if b.first() == Some(&b'-') {
        i = 1;
    }
    let rest = &s[i..];
    let lower: String = rest.chars().take(8).collect::<String>().to_ascii_lowercase();
    if lower.starts_with("inf") {
        let n = if lower.starts_with("infinity") { 8 } else { 3 };
        return Some((&s[..i + n], true));
    }
    if lower.starts_with("nan") {
        let mut n = 3;
        // nan(chars)
        if rest.as_bytes().get(3) == Some(&b'(') {
            if let Some(close) = rest[4..].find(')') {
                if rest[4..4 + close].bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') {
                    n = 4 + close + 1;
                }
            }
        }
        return Some((&s[..i + n], true));
    }
    let mut digits = 0;
    let mut nonzero = false;
    while i < b.len() && b[i].is_ascii_digit() {
        nonzero |= b[i] != b'0';
        digits += 1;
        i += 1;
    }
    if i < b.len() && b[i] == b'.' {
        let save = i;
        i += 1;
        let mut frac = 0;
        while i < b.len() && b[i].is_ascii_digit() {
            nonzero |= b[i] != b'0';
            frac += 1;
            i += 1;
        }
        if digits == 0 && frac == 0 {
            i = save;
        }
        digits += frac;
    }
    if digits == 0 {
        return None;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut j = i + 1;
        if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
            j += 1;
        }
        let k = j;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if j > k {
            i = j;
        }
    }
    // Rust's parser does not take a lone trailing '.'; "1." is 1.
    let t = &s[..i];
    Some((t, nonzero))
}

/// `std::from_chars` (general format) for `f64`: the value and the number of
/// bytes read; `None` without a number or when out of range.
pub fn from_chars_f64_prefix(s: &str) -> Option<(f64, usize)> {
    let (t, nonzero) = float_prefix(s)?;
    let n = t.len();
    if let Some(special) = special_float(t) {
        return Some((special, n));
    }
    let v: f64 = t.parse().ok()?;
    float_range_ok(v, v == 0.0, nonzero).then_some((v, n))
}

/// `std::from_chars` (general format) for `f32`: parsed in single precision
/// (no double rounding); `None` without a number or when out of range.
pub fn from_chars_f32_prefix(s: &str) -> Option<(f32, usize)> {
    let (t, nonzero) = float_prefix(s)?;
    let n = t.len();
    if let Some(special) = special_float(t) {
        return Some((special as f32, n));
    }
    let v: f32 = t.parse().ok()?;
    float_range_ok(v as f64, v == 0.0, nonzero).then_some((v, n))
}

/// `inf` / `infinity` / `nan` / `nan(chars)` prefixes, signed.
fn special_float(t: &str) -> Option<f64> {
    let (neg, body) = match t.strip_prefix('-') {
        Some(b) => (true, b),
        None => (false, t),
    };
    let lower = body.to_ascii_lowercase();
    let v = if lower.starts_with("inf") {
        f64::INFINITY
    } else if lower.starts_with("nan") {
        f64::NAN
    } else {
        return None;
    };
    Some(if neg { -v } else { v })
}

/// Out of range (overflow to infinity, or a nonzero value rounding to zero)
/// is an error, as in `std::from_chars`.
fn float_range_ok(v: f64, is_zero: bool, nonzero_digits: bool) -> bool { !(v.is_infinite() || (is_zero && nonzero_digits)) }

/// C `strtof`: skips leading whitespace, reads an optional sign and the
/// longest decimal number (or inf / nan); returns the value and the bytes
/// consumed, `None` when no conversion is possible. Hexadecimal floats are not
/// read (VanGUI's text formats never write them).
pub fn strtof(s: &str) -> Option<(f32, usize)> {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\n' | b'\r' | 0x0B | 0x0C) {
        i += 1;
    }
    let start = i;
    let neg = matches!(b.get(i), Some(b'-'));
    if matches!(b.get(i), Some(b'+') | Some(b'-')) {
        i += 1;
    }
    let (t, _) = float_prefix(&s[i..])?;
    if t.starts_with('-') {
        return None; // a second sign
    }
    let v: f32 = match special_float(t) {
        Some(x) => x as f32,
        None => t.parse().ok()?,
    };
    let _ = start;
    Some((if neg { -v } else { v }, i + t.len()))
}

/// C `atof`: [`strtof`] (as a double) or 0.
pub fn atof(s: &str) -> f64 {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\n' | b'\r' | 0x0B | 0x0C) {
        i += 1;
    }
    let neg = matches!(b.get(i), Some(b'-'));
    if matches!(b.get(i), Some(b'+') | Some(b'-')) {
        i += 1;
    }
    let Some((t, _)) = float_prefix(&s[i..]) else { return 0.0 };
    if t.starts_with('-') {
        return 0.0;
    }
    let v: f64 = special_float(t).unwrap_or_else(|| t.parse().unwrap_or(0.0));
    if neg { -v } else { v }
}

/// C `atoi`: leading whitespace, optional sign, digits; 0 when there are none
/// (out-of-range values saturate).
pub fn atoi(s: &str) -> i32 {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\n' | b'\r' | 0x0B | 0x0C) {
        i += 1;
    }
    let neg = matches!(b.get(i), Some(b'-'));
    if matches!(b.get(i), Some(b'+') | Some(b'-')) {
        i += 1;
    }
    let mut v: i64 = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        v = (v * 10 + (b[i] - b'0') as i64).min(1 << 40);
        i += 1;
    }
    let v = if neg { -v } else { v };
    v.clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

// ---------------------------------------------------------------------------
// Safe formats (vg_number_format.h)
// ---------------------------------------------------------------------------

/// Validates a caller-supplied printf format: exactly one conversion that
/// fits the value kind (literal `%%` allowed). Integer conversions accept any
/// length modifier and are rewritten to `ll` + `d`/`u`, so 8..64-bit values
/// all print correctly. Falls back to a safe default otherwise, so a `%s` or
/// `%n` can never be used.
pub fn sanitize_format(fmt: &str, is_float: bool, is_unsigned: bool) -> String {
    let def = if is_float { "%.3f" } else if is_unsigned { "%llu" } else { "%lld" };
    let b = fmt.as_bytes();
    if b.is_empty() || b.len() >= 64 - 4 {
        return def.into();
    }
    let mut out: Vec<u8> = Vec::with_capacity(64);
    let mut convs = 0;
    let mut i = 0usize;
    while i < b.len() {
        let c = b[i];
        if c != b'%' {
            out.push(c);
            i += 1;
            continue;
        }
        if i + 1 < b.len() && b[i + 1] == b'%' {
            out.extend_from_slice(b"%%");
            i += 2;
            continue;
        }
        let mut j = i + 1;
        while j < b.len() && b"-+ #0".contains(&b[j]) {
            j += 1;
        }
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if j < b.len() && b[j] == b'.' {
            j += 1;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
        }
        let spec_end = j; // flags/width/precision copied verbatim
        while j < b.len() && b"hlLqjzt".contains(&b[j]) {
            j += 1; // length modifiers dropped
        }
        if j >= b.len() {
            return def.into();
        }
        let conv = b[j];
        let ok = if is_float { b"fFeEgGaA".contains(&conv) } else { b"diuxXo".contains(&conv) };
        convs += 1;
        if !ok || convs > 1 {
            return def.into();
        }
        out.extend_from_slice(&b[i..spec_end]);
        if is_float {
            out.push(conv);
        } else {
            out.extend_from_slice(b"ll");
            out.push(if matches!(conv, b'd' | b'i' | b'u') { if is_unsigned { b'u' } else { b'd' } } else { conv });
        }
        i = j + 1;
    }
    if convs != 1 {
        return def.into();
    }
    String::from_utf8(out).unwrap_or_else(|_| def.into())
}

/// A value printed with a caller format, validated first (C++
/// `detail::format_number`; the result is cut to 63 bytes like the C++ buffer).
pub fn format_number<T: Scalar>(fmt: &str, v: T) -> String {
    let f = sanitize_format(fmt, T::IS_FLOAT, T::IS_UNSIGNED);
    let mut s = sprintf(&f, &[v.to_arg()]);
    if s.len() > 63 {
        let mut end = 63;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        s.truncate(end);
    }
    s
}

/// Rounds a float to what its format displays (`"%.2f"` -> 2 decimals), so a
/// slider never holds digits the user cannot see. Only `%f`-style
/// conversions round; `%e` / `%g` and integers pass through.
pub fn round_to_format<T: Scalar>(v: T, format: &str) -> T {
    if !T::IS_FLOAT {
        return v;
    }
    let b = format.as_bytes();
    let mut i = 0usize;
    while i < b.len() {
        if b[i] != b'%' {
            i += 1;
            continue;
        }
        if i + 1 < b.len() && b[i + 1] == b'%' {
            i += 2;
            continue;
        }
        break;
    }
    if i >= b.len() {
        return v;
    }
    let mut prec: i32 = 6; // printf default
    let mut j = i + 1;
    while j < b.len() && b"-+ #0123456789'".contains(&b[j]) {
        j += 1;
    }
    if j < b.len() && b[j] == b'.' {
        prec = 0;
        j += 1;
        while j < b.len() && b[j].is_ascii_digit() {
            prec = prec * 10 + (b[j] - b'0') as i32;
            j += 1;
            if prec > 15 {
                return v;
            }
        }
    }
    while j < b.len() && b"hlLqjzt".contains(&b[j]) {
        j += 1;
    }
    if j >= b.len() || (b[j] != b'f' && b[j] != b'F') {
        return v;
    }
    let scale = 10f64.powf(prec as f64);
    let r = c_round(v.to_f64() * scale) / scale;
    if r.is_finite() && r.abs() < 1e15 { T::saturate_from(r) } else { v }
}

/// C `round`: halfway cases away from zero.
#[inline]
pub fn c_round(v: f64) -> f64 { v.round() }

/// `%g` of a float and `%lld` of an integer: the text a temp input starts with.
pub fn temp_input_text<T: Scalar>(v: T) -> String {
    if T::IS_FLOAT { sprintf("%g", &[Arg::F(v.to_f64())]) } else { sprintf("%lld", &[Arg::I(v.to_f64() as i64)]) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(fmt: &str, v: f64) -> String { sprintf(fmt, &[Arg::F(v)]) }

    #[test]
    fn integers() {
        assert_eq!(sprintf("%d", &[Arg::I(-42)]), "-42");
        assert_eq!(sprintf("%5d|%-5d|%05d", &[Arg::I(42), Arg::I(42), Arg::I(-42)]), "   42|42   |-0042");
        assert_eq!(sprintf("%+d % d", &[Arg::I(7), Arg::I(7)]), "+7  7");
        assert_eq!(sprintf("%.3d %.0d", &[Arg::I(7), Arg::I(0)]), "007 ");
        assert_eq!(sprintf("%x %X %#x %o %#o", &[Arg::U(255), Arg::U(255), Arg::U(255), Arg::U(8), Arg::U(8)]), "ff FF 0xff 10 010");
        assert_eq!(sprintf("%08X", &[Arg::U(0xBEEF)]), "0000BEEF");
        assert_eq!(sprintf("%llu %lld", &[Arg::U(u64::MAX), Arg::I(i64::MIN)]), "18446744073709551615 -9223372036854775808");
        assert_eq!(sprintf("100%%", &[]), "100%");
        assert_eq!(sprintf("%s|%.2s|%5s", &[Arg::S("abc"), Arg::S("abc"), Arg::S("ab")]), "abc|ab|   ab");
    }

    #[test]
    #[allow(clippy::approx_constant)] // printf test values (3.14159), not PI
    fn floats() {
        assert_eq!(f("%.3f", 0.5), "0.500");
        assert_eq!(f("%f", 1.0 / 3.0), "0.333333");
        assert_eq!(f("%.0f", 0.5), "0");
        assert_eq!(f("%.0f", 1.5), "2");
        assert_eq!(f("%.0f", 2.5), "2");
        assert_eq!(f("%.1f", 0.25), "0.2");
        assert_eq!(f("%e", 12345.678), "1.234568e+04");
        assert_eq!(f("%.2E", 0.000123), "1.23E-04");
        assert_eq!(f("%g", 100000.0), "100000");
        assert_eq!(f("%g", 1000000.0), "1e+06");
        assert_eq!(f("%g", 0.0001), "0.0001");
        assert_eq!(f("%g", 0.00001), "1e-05");
        assert_eq!(f("%g", 3.0), "3");
        assert_eq!(f("%#g", 3.0), "3.00000");
        assert_eq!(f("%g", 0.0), "0");
        assert_eq!(sprintf("%8.2f|%-8.2f|%08.2f", &[Arg::F(3.14159), Arg::F(3.14159), Arg::F(-3.14159)]), "    3.14|3.14    |-0003.14");
        assert_eq!(f("%+.1f", 2.0), "+2.0");
        assert_eq!(f("%.0f deg", 90.0), "90 deg");
        assert_eq!(f("%f", f64::INFINITY), "inf");
        assert_eq!(f("%F", f64::NEG_INFINITY), "-INF");
        assert_eq!(f("%f", f64::NAN), "nan");
        assert_eq!(f("%a", 1.0), "0x1.0000000000000p+0");
        assert_eq!(f("%.1a", 1.5), "0x1.8p+0");
        assert_eq!(f("%a", 0.0), "0x0.0000000000000p+0");
    }

    #[test]
    fn sanitizer() {
        assert_eq!(sanitize_format("%.2f", true, false), "%.2f");
        assert_eq!(sanitize_format("%s", true, false), "%.3f");
        assert_eq!(sanitize_format("%d%d", false, false), "%lld");
        assert_eq!(sanitize_format("%n", false, false), "%lld");
        assert_eq!(sanitize_format("x=%hhd!", false, false), "x=%lld!");
        assert_eq!(sanitize_format("%u", false, true), "%llu");
        assert_eq!(sanitize_format("%d", false, true), "%llu");
        assert_eq!(sanitize_format("%08X", false, true), "%08llX");
        assert_eq!(sanitize_format("50%%: %.1f", true, false), "50%%: %.1f");
        assert_eq!(sanitize_format("", false, false), "%lld");
        assert_eq!(format_number("%.1f%%", 12.25f32), "12.2%");
        assert_eq!(format_number("%d", -5i8), "-5");
        assert_eq!(format_number("%s", 7u16), "7");
    }

    #[test]
    fn parsing() {
        assert_eq!(i32::from_chars("42"), Some(42));
        assert_eq!(i32::from_chars("-7xyz"), Some(-7));
        assert_eq!(i32::from_chars("+7"), None);
        assert_eq!(i32::from_chars(""), None);
        assert_eq!(i8::from_chars("200"), None);
        assert_eq!(u8::from_chars("-1"), None);
        assert_eq!(u64::from_chars("18446744073709551615"), Some(u64::MAX));
        assert_eq!(u64::from_chars("18446744073709551616"), None);
        assert_eq!(f32::from_chars("1.5"), Some(1.5));
        assert_eq!(f32::from_chars("1.5e2x"), Some(150.0));
        assert_eq!(f32::from_chars("1e"), Some(1.0));
        assert_eq!(f32::from_chars(".5"), Some(0.5));
        assert_eq!(f32::from_chars("5."), Some(5.0));
        assert_eq!(f32::from_chars("."), None);
        assert_eq!(f32::from_chars("1e40"), None);
        assert_eq!(f64::from_chars("1e-400"), None);
        assert_eq!(f64::from_chars("-0"), Some(-0.0));
        assert!(f64::from_chars("inf").unwrap().is_infinite());
        assert!(f32::from_chars("-nan(ind)").unwrap().is_nan());
        assert_eq!(u8::from_chars("-0"), None);
        assert_eq!(i8::from_chars("-0"), Some(0));
    }

    #[test]
    fn rounding_and_saturation() {
        assert_eq!(round_to_format(0.123456f32, "%.2f"), 0.12f32);
        assert_eq!(round_to_format(0.125f64, "%.2f"), 0.13);
        assert_eq!(round_to_format(0.123456f32, "%g"), 0.123456f32);
        assert_eq!(round_to_format(7i32, "%.2f"), 7);
        assert_eq!(i8::saturate_from(1000.0), 127);
        assert_eq!(u64::saturate_from(1e30), u64::MAX);
        assert_eq!(i32::saturate_from(f64::NAN), 0);
        assert_eq!(f32::saturate_from(1e300), f32::MAX);
        assert_eq!(Scalar::saturating_add(250u8, 10u8), 255);
        assert_eq!(Scalar::saturating_sub(3u8, 10u8), 0);
        assert_eq!(temp_input_text(0.5f32), "0.5");
        assert_eq!(temp_input_text(-12i32), "-12");
    }

    #[test]
    fn c_parsers() {
        assert_eq!(strtof("  1.5px"), Some((1.5, 5)));
        assert_eq!(strtof("+2"), Some((2.0, 2)));
        assert_eq!(strtof("-.5e1 "), Some((-5.0, 5)));
        assert_eq!(strtof("x"), None);
        assert_eq!(strtof("--1"), None);
        assert!(strtof("inf").unwrap().0.is_infinite());
        assert_eq!(atof(" 3.25abc"), 3.25);
        assert_eq!(atof("abc"), 0.0);
        assert_eq!(atoi(" -42x"), -42);
        assert_eq!(atoi("99999999999"), i32::MAX);
        assert_eq!(atoi("z"), 0);
    }
}
