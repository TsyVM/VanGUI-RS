//! Core value types (port of `include/vangui/core/vg_types.h`).
//!
//! What it holds: the 2D/4D vectors, rectangles, packed colours, draw
//! vertices and the opaque identifiers (`Id`, `TextureId`) every other module
//! uses. All are plain `Copy` values with the same layout and arithmetic as the
//! C++ types, so geometry computed here is bit-identical to the C++ library.
//!
//! What it refuses: nothing at this level — validation (NaN rejection,
//! clamping) happens where values enter the library (events, style, fonts).

use core::ops::{Add, AddAssign, Div, Index, IndexMut, Mul, MulAssign, Neg, Sub, SubAssign};

// ---------------------------------------------------------------------------
// Flag sets
// ---------------------------------------------------------------------------

/// Declares a bit-flag newtype with the operators the C++ `VG_FLAGS_ENUM`
/// macro provides. The C++ headers disagree on what `has_flag()` means per
/// enum, so the three tests are spelled out and each port names the one its
/// C++ original used:
///
/// * [`contains`](#method.contains) — every bit of `other` set (true for an empty `other`),
/// * [`has`](#method.has) — every bit set and `other` not empty (`VG_FLAGS_ENUM::has_flag`),
/// * [`intersects`](#method.intersects) — any bit in common.
#[macro_export]
macro_rules! vg_flags {
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident : $t:ty {
            $( $(#[$fmeta:meta])* const $flag:ident = $value:expr; )*
        }
    ) => {
        $(#[$meta])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
        #[repr(transparent)]
        $vis struct $name(pub $t);

        #[allow(dead_code)]
        impl $name {
            $( $(#[$fmeta])* pub const $flag: Self = Self($value); )*
            /// No bit set.
            pub const fn empty() -> Self { Self(0) }
            /// The raw bits.
            pub const fn bits(self) -> $t { self.0 }
            /// Flags from raw bits (unknown bits are kept).
            pub const fn from_bits(bits: $t) -> Self { Self(bits) }
            /// Every bit of `other` is set (true when `other` is empty).
            pub const fn contains(self, other: Self) -> bool { (self.0 & other.0) == other.0 }
            /// Every bit of `other` is set and `other` is not empty.
            pub const fn has(self, other: Self) -> bool { (self.0 & other.0) == other.0 && other.0 != 0 }
            /// At least one bit in common.
            pub const fn intersects(self, other: Self) -> bool { (self.0 & other.0) != 0 }
            /// No bit set.
            pub const fn is_empty(self) -> bool { self.0 == 0 }
            /// Sets the bits of `other`.
            pub fn insert(&mut self, other: Self) { self.0 |= other.0; }
            /// Clears the bits of `other`.
            pub fn remove(&mut self, other: Self) { self.0 &= !other.0; }
            /// Sets or clears the bits of `other`.
            pub fn set(&mut self, other: Self, on: bool) { if on { self.insert(other) } else { self.remove(other) } }
            /// `self` without the bits of `other`.
            pub const fn without(self, other: Self) -> Self { Self(self.0 & !other.0) }
            /// `self` with the bits of `other`.
            pub const fn with(self, other: Self) -> Self { Self(self.0 | other.0) }
        }
        impl ::core::ops::BitOr for $name { type Output = Self; fn bitor(self, o: Self) -> Self { Self(self.0 | o.0) } }
        impl ::core::ops::BitAnd for $name { type Output = Self; fn bitand(self, o: Self) -> Self { Self(self.0 & o.0) } }
        impl ::core::ops::BitXor for $name { type Output = Self; fn bitxor(self, o: Self) -> Self { Self(self.0 ^ o.0) } }
        impl ::core::ops::Not for $name { type Output = Self; fn not(self) -> Self { Self(!self.0) } }
        impl ::core::ops::BitOrAssign for $name { fn bitor_assign(&mut self, o: Self) { self.0 |= o.0; } }
        impl ::core::ops::BitAndAssign for $name { fn bitand_assign(&mut self, o: Self) { self.0 &= o.0; } }
        impl ::core::fmt::Debug for $name {
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                write!(f, "{}({:#x})", stringify!($name), self.0)
            }
        }
    };
}

// ---------------------------------------------------------------------------
// Identifiers
// ---------------------------------------------------------------------------

/// Widget / window identity: a 64-bit FNV-1a hash of a label and the ID stack
/// (see [`crate::core::id`]). Not the 1.x CRC32 scheme.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, Debug, PartialOrd, Ord)]
#[repr(transparent)]
pub struct Id(pub u64);

impl Id {
    /// "No item".
    pub const NONE: Id = Id(0);
    /// True for any ID but [`Id::NONE`].
    pub const fn is_valid(self) -> bool { self.0 != 0 }
    /// True for [`Id::NONE`].
    pub const fn is_none(self) -> bool { self.0 == 0 }
}

/// Opaque texture handle chosen by the renderer backend.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, Debug, PartialOrd, Ord)]
#[repr(transparent)]
pub struct TextureId(pub u64);

impl TextureId {
    /// No texture.
    pub const NONE: TextureId = TextureId(0);
}

// ---------------------------------------------------------------------------
// Vec2
// ---------------------------------------------------------------------------

/// 2D vector (positions, sizes, UVs). Comparison is lexicographic (x, then y);
/// with a NaN member every ordered comparison is false, as in C++.
#[derive(Clone, Copy, PartialEq, PartialOrd, Default, Debug)]
#[repr(C)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

/// Shorthand constructor: `vec2(1.0, 2.0)`.
#[inline]
pub const fn vec2(x: f32, y: f32) -> Vec2 { Vec2 { x, y } }

impl Vec2 {
    pub const ZERO: Vec2 = Vec2 { x: 0.0, y: 0.0 };
    #[inline]
    pub const fn new(x: f32, y: f32) -> Vec2 { Vec2 { x, y } }
    /// Both components finite.
    #[inline]
    pub fn is_finite(self) -> bool { self.x.is_finite() && self.y.is_finite() }
}

impl Add for Vec2 { type Output = Vec2; #[inline] fn add(self, r: Vec2) -> Vec2 { Vec2::new(self.x + r.x, self.y + r.y) } }
impl Sub for Vec2 { type Output = Vec2; #[inline] fn sub(self, r: Vec2) -> Vec2 { Vec2::new(self.x - r.x, self.y - r.y) } }
impl Mul<f32> for Vec2 { type Output = Vec2; #[inline] fn mul(self, s: f32) -> Vec2 { Vec2::new(self.x * s, self.y * s) } }
impl Mul<Vec2> for f32 { type Output = Vec2; #[inline] fn mul(self, v: Vec2) -> Vec2 { Vec2::new(self * v.x, self * v.y) } }
impl Div<f32> for Vec2 { type Output = Vec2; #[inline] fn div(self, s: f32) -> Vec2 { Vec2::new(self.x / s, self.y / s) } }
impl Neg for Vec2 { type Output = Vec2; #[inline] fn neg(self) -> Vec2 { Vec2::new(-self.x, -self.y) } }
impl AddAssign for Vec2 { #[inline] fn add_assign(&mut self, r: Vec2) { self.x += r.x; self.y += r.y; } }
impl SubAssign for Vec2 { #[inline] fn sub_assign(&mut self, r: Vec2) { self.x -= r.x; self.y -= r.y; } }
impl MulAssign<f32> for Vec2 { #[inline] fn mul_assign(&mut self, s: f32) { self.x *= s; self.y *= s; } }
impl Index<usize> for Vec2 {
    type Output = f32;
    fn index(&self, i: usize) -> &f32 { if i == 0 { &self.x } else { &self.y } }
}
impl IndexMut<usize> for Vec2 {
    fn index_mut(&mut self, i: usize) -> &mut f32 { if i == 0 { &mut self.x } else { &mut self.y } }
}
impl From<(f32, f32)> for Vec2 { fn from(t: (f32, f32)) -> Vec2 { Vec2::new(t.0, t.1) } }
impl From<[f32; 2]> for Vec2 { fn from(a: [f32; 2]) -> Vec2 { Vec2::new(a[0], a[1]) } }

/// Dot product.
#[inline]
pub fn dot(a: Vec2, b: Vec2) -> f32 { a.x * b.x + a.y * b.y }
/// Squared length.
#[inline]
pub fn length_sq(v: Vec2) -> f32 { dot(v, v) }

// ---------------------------------------------------------------------------
// Vec4
// ---------------------------------------------------------------------------

/// 4D vector (colours as floats, clip rectangles). Lexicographic comparison.
#[derive(Clone, Copy, PartialEq, PartialOrd, Default, Debug)]
#[repr(C)]
pub struct Vec4 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

impl Vec4 {
    #[inline]
    pub const fn new(x: f32, y: f32, z: f32, w: f32) -> Vec4 { Vec4 { x, y, z, w } }
}

impl Index<usize> for Vec4 {
    type Output = f32;
    fn index(&self, i: usize) -> &f32 {
        match i { 0 => &self.x, 1 => &self.y, 2 => &self.z, _ => &self.w }
    }
}
impl IndexMut<usize> for Vec4 {
    fn index_mut(&mut self, i: usize) -> &mut f32 {
        match i { 0 => &mut self.x, 1 => &mut self.y, 2 => &mut self.z, _ => &mut self.w }
    }
}

// ---------------------------------------------------------------------------
// Rect
// ---------------------------------------------------------------------------

/// Axis-aligned rectangle given by its min / max corners.
#[derive(Clone, Copy, PartialEq, Default, Debug)]
#[repr(C)]
pub struct Rect {
    pub min: Vec2,
    pub max: Vec2,
}

impl Rect {
    #[inline]
    pub const fn new(min: Vec2, max: Vec2) -> Rect { Rect { min, max } }
    #[inline]
    pub const fn from_coords(x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
        Rect { min: Vec2 { x: x0, y: y0 }, max: Vec2 { x: x1, y: y1 } }
    }
    #[inline] pub fn width(&self) -> f32 { self.max.x - self.min.x }
    #[inline] pub fn height(&self) -> f32 { self.max.y - self.min.y }
    #[inline] pub fn size(&self) -> Vec2 { self.max - self.min }
    #[inline] pub fn center(&self) -> Vec2 { Vec2::new((self.min.x + self.max.x) * 0.5, (self.min.y + self.max.y) * 0.5) }
    /// True when it has no area (min >= max on an axis).
    #[inline] pub fn is_empty(&self) -> bool { self.min.x >= self.max.x || self.min.y >= self.max.y }
    /// Half-open containment: min inclusive, max exclusive.
    #[inline]
    pub fn contains(&self, p: Vec2) -> bool {
        p.x >= self.min.x && p.x < self.max.x && p.y >= self.min.y && p.y < self.max.y
    }
    /// Intersection (may be empty / inverted, like the C++ version).
    #[inline]
    pub fn intersect(&self, o: Rect) -> Rect {
        Rect {
            min: Vec2::new(if self.min.x > o.min.x { self.min.x } else { o.min.x },
                           if self.min.y > o.min.y { self.min.y } else { o.min.y }),
            max: Vec2::new(if self.max.x < o.max.x { self.max.x } else { o.max.x },
                           if self.max.y < o.max.y { self.max.y } else { o.max.y }),
        }
    }
    /// Grows the rectangle by `amount` on every side.
    #[inline]
    pub fn expand(&mut self, amount: f32) {
        self.min.x -= amount; self.min.y -= amount;
        self.max.x += amount; self.max.y += amount;
    }
    /// The point clamped into the rectangle.
    #[inline]
    pub fn clamp_point(&self, p: Vec2) -> Vec2 {
        Vec2::new(if p.x < self.min.x { self.min.x } else if p.x > self.max.x { self.max.x } else { p.x },
                  if p.y < self.min.y { self.min.y } else if p.y > self.max.y { self.max.y } else { p.y })
    }
    /// Smallest rectangle containing both (an empty one is ignored).
    #[inline]
    pub fn unite(&self, o: Rect) -> Rect {
        if self.is_empty() { return o; }
        if o.is_empty() { return *self; }
        Rect {
            min: Vec2::new(if self.min.x < o.min.x { self.min.x } else { o.min.x },
                           if self.min.y < o.min.y { self.min.y } else { o.min.y }),
            max: Vec2::new(if self.max.x > o.max.x { self.max.x } else { o.max.x },
                           if self.max.y > o.max.y { self.max.y } else { o.max.y }),
        }
    }
    /// Moved by `offset`.
    #[inline]
    pub fn translate(&self, offset: Vec2) -> Rect { Rect { min: self.min + offset, max: self.max + offset } }
}

// ---------------------------------------------------------------------------
// Color
// ---------------------------------------------------------------------------

/// Packed RGBA colour, `0xAABBGGRR` (the D3D / Vulkan vertex layout).
/// The default is opaque white, as in C++.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct Color(pub u32);

impl Default for Color {
    fn default() -> Color { Color(0xFFFF_FFFF) }
}

impl core::fmt::Debug for Color {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Color({}, {}, {}, {})", self.r(), self.g(), self.b(), self.a())
    }
}

impl Color {
    pub const WHITE: Color = Color(0xFFFF_FFFF);
    pub const BLACK: Color = Color(0xFF00_0000);
    pub const TRANSPARENT: Color = Color(0);

    /// From 8-bit channels.
    #[inline]
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color {
        Color((r as u32) | ((g as u32) << 8) | ((b as u32) << 16) | ((a as u32) << 24))
    }
    /// Opaque colour from 8-bit channels.
    #[inline]
    pub const fn rgb(r: u8, g: u8, b: u8) -> Color { Color::rgba(r, g, b, 255) }
    #[inline] pub const fn r(self) -> u8 { self.0 as u8 }
    #[inline] pub const fn g(self) -> u8 { (self.0 >> 8) as u8 }
    #[inline] pub const fn b(self) -> u8 { (self.0 >> 16) as u8 }
    #[inline] pub const fn a(self) -> u8 { (self.0 >> 24) as u8 }

    /// From floats in 0..1 (clamped, rounded to nearest).
    pub fn from_float(r: f32, g: f32, b: f32, a: f32) -> Color {
        fn c(v: f32) -> u8 {
            if v <= 0.0 { 0 } else if v >= 1.0 { 255 } else { (v * 255.0 + 0.5) as u8 }
        }
        Color::rgba(c(r), c(g), c(b), c(a))
    }
    /// Linear blend toward `other` by `t` (0..1), rounded per channel.
    pub fn blend(self, other: Color, t: f32) -> Color {
        fn mix(a: u8, b: u8, k: f32) -> u8 {
            let v = a as f32 + (b as f32 - a as f32) * k;
            (v + 0.5) as u8
        }
        Color::rgba(mix(self.r(), other.r(), t), mix(self.g(), other.g(), t),
                    mix(self.b(), other.b(), t), mix(self.a(), other.a(), t))
    }
    /// Same colour, another alpha.
    #[inline]
    pub const fn with_alpha(self, a: u8) -> Color { Color::rgba(self.r(), self.g(), self.b(), a) }
    /// The channels as floats in 0..1.
    pub fn to_float4(self) -> Vec4 {
        Vec4::new(self.r() as f32 / 255.0, self.g() as f32 / 255.0, self.b() as f32 / 255.0, self.a() as f32 / 255.0)
    }
}

// ---------------------------------------------------------------------------
// Draw vertex / index
// ---------------------------------------------------------------------------

/// The unit of geometry sent to the GPU: position, UV, colour (20 bytes).
#[derive(Clone, Copy, PartialEq, Default, Debug)]
#[repr(C)]
pub struct DrawVert {
    pub pos: Vec2,
    pub uv: Vec2,
    pub col: Color,
}

const _: () = assert!(core::mem::size_of::<DrawVert>() == 20, "DrawVert must be 20 bytes");

/// Index type: 32-bit, absolute within a draw list.
pub type DrawIdx = u32;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_packing_matches_cpp_layout() {
        let c = Color::rgba(1, 2, 3, 4);
        assert_eq!(c.0, 0x0403_0201);
        assert_eq!((c.r(), c.g(), c.b(), c.a()), (1, 2, 3, 4));
        assert_eq!(Color::default(), Color::WHITE);
        assert_eq!(Color::from_float(0.5, -1.0, 2.0, 1.0), Color::rgba(128, 0, 255, 255));
        assert_eq!(Color::rgba(0, 100, 200, 255).blend(Color::rgba(255, 0, 100, 0), 0.5), Color::rgba(128, 50, 150, 128));
    }

    #[test]
    fn rect_ops() {
        let r = Rect::from_coords(0.0, 0.0, 10.0, 5.0);
        assert!(r.contains(vec2(0.0, 0.0)));
        assert!(!r.contains(vec2(10.0, 2.0)));
        assert_eq!(r.intersect(Rect::from_coords(5.0, -5.0, 20.0, 3.0)), Rect::from_coords(5.0, 0.0, 10.0, 3.0));
        assert_eq!(r.unite(Rect::default()), r);
        assert_eq!(r.center(), vec2(5.0, 2.5));
    }

    #[test]
    fn vec2_ordering_is_lexicographic() {
        assert!(vec2(1.0, 5.0) < vec2(2.0, 0.0));
        assert!(vec2(1.0, 1.0) < vec2(1.0, 2.0));
        assert_eq!(vec2(f32::NAN, 0.0).partial_cmp(&vec2(1.0, 0.0)), None); // unordered: `<` is false
    }

    vg_flags! {
        struct TestFlags: u32 { const A = 1; const B = 2; const AB = 3; }
    }

    #[test]
    fn flags_semantics() {
        let f = TestFlags::A;
        assert!(f.contains(TestFlags::empty()));
        assert!(!f.has(TestFlags::empty()));
        assert!(!f.contains(TestFlags::AB));
        assert!(f.intersects(TestFlags::AB));
        assert_eq!((f | TestFlags::B), TestFlags::AB);
    }
}
