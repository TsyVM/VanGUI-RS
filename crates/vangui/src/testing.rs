//! Draw-data dumps and test data for cross-implementation tests
//! ([`cff_test_font`]: a font only the FreeType path can open).
//!
//! The "VGDD" format (little-endian) records everything a renderer reads from
//! a frame: the display rectangle, and for each list its vertices, indices and
//! commands. the C++ reference build writes it from the C++ library and the
//! golden tests compare the Rust frame against it bit for bit:
//!
//! ```text
//! "VGDD" u32 version=1
//! f32 display_pos.xy, display_size.xy, framebuffer_scale.xy
//! u32 list_count
//! per list: u32 vtx_count, idx_count, cmd_count
//!           vtx_count * (f32 pos.xy, f32 uv.xy, u32 col)
//!           idx_count * u32
//!           cmd_count * (f32 clip.min.xy, clip.max.xy, u64 texture,
//!                        u32 elem_count, idx_offset, vtx_offset, u32 kind)
//! kind: 0 draw, 1 user callback, 2 backdrop blur, 3 sampler filter
//! ```

use crate::core::types::{Color, DrawVert, Rect, Vec2};
use crate::draw::draw_list::{DrawCallback, DrawData};

/// Command kinds in a dump.
pub const KIND_DRAW: u32 = 0;
pub const KIND_CALLBACK: u32 = 1;
pub const KIND_BLUR: u32 = 2;
pub const KIND_SAMPLER: u32 = 3;

/// One command of a dumped list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DumpCmd {
    pub clip_rect: Rect,
    pub texture_id: u64,
    pub elem_count: u32,
    pub idx_offset: u32,
    pub vtx_offset: u32,
    pub kind: u32,
}

/// One dumped draw list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DumpList {
    pub vertices: Vec<DrawVert>,
    pub indices: Vec<u32>,
    pub commands: Vec<DumpCmd>,
}

/// A whole frame's draw data, owned.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrawDump {
    pub display_pos: Vec2,
    pub display_size: Vec2,
    pub framebuffer_scale: Vec2,
    pub lists: Vec<DumpList>,
}

struct Cursor<'a> {
    b: &'a [u8],
    pos: usize,
}

impl Cursor<'_> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N], String> {
        let s = self.b.get(self.pos..self.pos + N).ok_or_else(|| format!("truncated at byte {}", self.pos))?;
        self.pos += N;
        Ok(s.try_into().expect("slice of N bytes"))
    }
    fn u32(&mut self) -> Result<u32, String> { Ok(u32::from_le_bytes(self.take::<4>()?)) }
    fn u64(&mut self) -> Result<u64, String> { Ok(u64::from_le_bytes(self.take::<8>()?)) }
    fn f32(&mut self) -> Result<f32, String> { Ok(f32::from_le_bytes(self.take::<4>()?)) }
    fn vec2(&mut self) -> Result<Vec2, String> { Ok(Vec2::new(self.f32()?, self.f32()?)) }
    /// A count whose `item_bytes`-sized items must fit in the rest of the input.
    fn count(&mut self, item_bytes: usize) -> Result<usize, String> {
        let n = self.u32()? as usize;
        if n.saturating_mul(item_bytes) > self.b.len() - self.pos {
            return Err(format!("count {n} at byte {} runs past the end", self.pos - 4));
        }
        Ok(n)
    }
}

fn eq_bits(a: f32, b: f32) -> bool { a.to_bits() == b.to_bits() }
fn eq_vec2(a: Vec2, b: Vec2) -> bool { eq_bits(a.x, b.x) && eq_bits(a.y, b.y) }

impl DrawDump {
    /// Captures a frame's draw data.
    pub fn from_draw_data(dd: &DrawData<'_>) -> DrawDump {
        let lists = dd
            .draw_lists
            .iter()
            .map(|l| DumpList {
                vertices: l.vertices().to_vec(),
                indices: l.indices().to_vec(),
                commands: l
                    .commands()
                    .iter()
                    .map(|c| DumpCmd {
                        clip_rect: c.clip_rect,
                        texture_id: c.texture_id.0,
                        elem_count: c.elem_count,
                        idx_offset: c.idx_offset,
                        vtx_offset: c.vtx_offset,
                        kind: match c.callback {
                            None => KIND_DRAW,
                            Some(DrawCallback::User(_)) => KIND_CALLBACK,
                            Some(DrawCallback::Blur(_)) => KIND_BLUR,
                            Some(DrawCallback::Sampler(_)) => KIND_SAMPLER,
                        },
                    })
                    .collect(),
            })
            .collect();
        DrawDump { display_pos: dd.display_pos, display_size: dd.display_size, framebuffer_scale: dd.framebuffer_scale, lists }
    }

    /// Serializes to the VGDD format.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut o = Vec::new();
        let f = |o: &mut Vec<u8>, v: f32| o.extend_from_slice(&v.to_le_bytes());
        let u = |o: &mut Vec<u8>, v: u32| o.extend_from_slice(&v.to_le_bytes());
        o.extend_from_slice(b"VGDD");
        u(&mut o, 1);
        for v in [self.display_pos, self.display_size, self.framebuffer_scale] {
            f(&mut o, v.x);
            f(&mut o, v.y);
        }
        u(&mut o, self.lists.len() as u32);
        for l in &self.lists {
            u(&mut o, l.vertices.len() as u32);
            u(&mut o, l.indices.len() as u32);
            u(&mut o, l.commands.len() as u32);
            for v in &l.vertices {
                f(&mut o, v.pos.x);
                f(&mut o, v.pos.y);
                f(&mut o, v.uv.x);
                f(&mut o, v.uv.y);
                u(&mut o, v.col.0);
            }
            for &i in &l.indices {
                u(&mut o, i);
            }
            for c in &l.commands {
                for v in [c.clip_rect.min.x, c.clip_rect.min.y, c.clip_rect.max.x, c.clip_rect.max.y] {
                    f(&mut o, v);
                }
                o.extend_from_slice(&c.texture_id.to_le_bytes());
                u(&mut o, c.elem_count);
                u(&mut o, c.idx_offset);
                u(&mut o, c.vtx_offset);
                u(&mut o, c.kind);
            }
        }
        o
    }

    /// Parses a VGDD dump.
    pub fn parse(bytes: &[u8]) -> Result<DrawDump, String> {
        let mut c = Cursor { b: bytes, pos: 0 };
        if c.take::<4>()? != *b"VGDD" {
            return Err("not a VGDD dump".into());
        }
        let version = c.u32()?;
        if version != 1 {
            return Err(format!("unsupported VGDD version {version}"));
        }
        let mut d = DrawDump { display_pos: c.vec2()?, display_size: c.vec2()?, framebuffer_scale: c.vec2()?, lists: Vec::new() };
        let n_lists = c.count(12)?;
        for _ in 0..n_lists {
            let nv = c.u32()? as usize;
            let ni = c.u32()? as usize;
            let nc = c.u32()? as usize;
            let need = nv.saturating_mul(20).saturating_add(ni.saturating_mul(4)).saturating_add(nc.saturating_mul(40));
            if need > bytes.len() - c.pos {
                return Err(format!("list sizes at byte {} run past the end", c.pos - 12));
            }
            let mut l = DumpList { vertices: Vec::with_capacity(nv), indices: Vec::with_capacity(ni), commands: Vec::with_capacity(nc) };
            for _ in 0..nv {
                l.vertices.push(DrawVert { pos: c.vec2()?, uv: c.vec2()?, col: Color(c.u32()?) });
            }
            for _ in 0..ni {
                l.indices.push(c.u32()?);
            }
            for _ in 0..nc {
                let (min, max) = (c.vec2()?, c.vec2()?);
                l.commands.push(DumpCmd {
                    clip_rect: Rect::new(min, max),
                    texture_id: c.u64()?,
                    elem_count: c.u32()?,
                    idx_offset: c.u32()?,
                    vtx_offset: c.u32()?,
                    kind: c.u32()?,
                });
            }
            d.lists.push(l);
        }
        if c.pos != bytes.len() {
            return Err(format!("{} trailing bytes", bytes.len() - c.pos));
        }
        Ok(d)
    }

    /// The first difference between two dumps (floats compared bit for bit),
    /// described for a test failure; `None` when identical.
    pub fn first_difference(&self, other: &DrawDump) -> Option<String> {
        if !eq_vec2(self.display_pos, other.display_pos)
            || !eq_vec2(self.display_size, other.display_size)
            || !eq_vec2(self.framebuffer_scale, other.framebuffer_scale)
        {
            return Some(format!(
                "display: pos {:?} size {:?} scale {:?} vs pos {:?} size {:?} scale {:?}",
                self.display_pos, self.display_size, self.framebuffer_scale, other.display_pos, other.display_size, other.framebuffer_scale
            ));
        }
        if self.lists.len() != other.lists.len() {
            return Some(format!("list count {} vs {}", self.lists.len(), other.lists.len()));
        }
        for (li, (a, b)) in self.lists.iter().zip(&other.lists).enumerate() {
            for (i, (va, vb)) in a.vertices.iter().zip(&b.vertices).enumerate() {
                if !eq_vec2(va.pos, vb.pos) || !eq_vec2(va.uv, vb.uv) || va.col != vb.col {
                    return Some(format!("list {li} vertex {i}: {va:?} vs {vb:?}"));
                }
            }
            if a.vertices.len() != b.vertices.len() {
                return Some(format!("list {li}: {} vertices vs {}", a.vertices.len(), b.vertices.len()));
            }
            if let Some(i) = a.indices.iter().zip(&b.indices).position(|(x, y)| x != y) {
                return Some(format!("list {li} index {i}: {} vs {}", a.indices[i], b.indices[i]));
            }
            if a.indices.len() != b.indices.len() {
                return Some(format!("list {li}: {} indices vs {}", a.indices.len(), b.indices.len()));
            }
            for (i, (ca, cb)) in a.commands.iter().zip(&b.commands).enumerate() {
                let same = eq_vec2(ca.clip_rect.min, cb.clip_rect.min)
                    && eq_vec2(ca.clip_rect.max, cb.clip_rect.max)
                    && ca.texture_id == cb.texture_id
                    && ca.elem_count == cb.elem_count
                    && ca.idx_offset == cb.idx_offset
                    && ca.vtx_offset == cb.vtx_offset
                    && ca.kind == cb.kind;
                if !same {
                    return Some(format!("list {li} command {i}: {ca:?} vs {cb:?}"));
                }
            }
            if a.commands.len() != b.commands.len() {
                return Some(format!("list {li}: {} commands vs {}", a.commands.len(), b.commands.len()));
            }
        }
        None
    }

    /// Total vertices over all lists.
    pub fn total_vertices(&self) -> usize { self.lists.iter().map(|l| l.vertices.len()).sum() }
    /// Total indices over all lists.
    pub fn total_indices(&self) -> usize { self.lists.iter().map(|l| l.indices.len()).sum() }
}

/// White-box window lookup for tests outside this crate that the C++ suite
/// wrote against `vg_internal.vg.h` (`find_window_by_name(name)->pos`): the
/// position of the window called `name`, if it exists.
pub fn window_pos(ctx: &crate::core::context::Context, name: &str) -> Option<Vec2> {
    ctx.find_window_by_name(name).map(|w| ctx.win(w).pos)
}

/// A minimal bare CFF font (Adobe Technical Note #5176) for tests of the
/// FreeType path: the built-in TrueType parser rejects it, FreeType opens it.
/// Two glyphs, 1000 units per em, FontBBox (0, -200, 600, 800): `.notdef`
/// (empty, advance 500) and `A` (glyph name "A", standard string 34): a
/// 400 x 700 box at x = 100, advance 600. At a 20 px request that box covers
/// exactly 8 x 14 pixels, so every pixel FreeType renders for it is 255.
pub fn cff_test_font() -> Vec<u8> {
    fn dict_int(o: &mut Vec<u8>, v: i32) {
        o.push(29); // 5-byte integer: fixed sizes keep the offsets computable
        o.extend_from_slice(&v.to_be_bytes());
    }
    fn cs_int(o: &mut Vec<u8>, v: i16) {
        o.push(28);
        o.extend_from_slice(&v.to_be_bytes());
    }
    fn index(items: &[&[u8]]) -> Vec<u8> {
        if items.is_empty() {
            return vec![0, 0];
        }
        let mut o = (items.len() as u16).to_be_bytes().to_vec();
        o.push(1); // offSize
        let mut off = 1usize;
        o.push(off as u8);
        for it in items {
            off += it.len();
            o.push(off as u8);
        }
        for it in items {
            o.extend_from_slice(it);
        }
        o
    }
    let header = [1u8, 0, 4, 1];
    let name = index(&[b"VanGUIRsTestCFF"]);
    let strings = index(&[]);
    let global_subrs = index(&[]);
    let notdef = [14u8]; // endchar: advance = defaultWidthX
    let mut a = Vec::new();
    for v in [600, 100, 0] { cs_int(&mut a, v); } // width, then 100 0 rmoveto
    a.push(21);
    for v in [400, 700, -400] { cs_int(&mut a, v); } // h400 v700 h-400 hlineto
    a.push(6);
    a.push(14); // endchar closes the path
    let charstrings = index(&[&notdef, &a]);
    let charset = [0u8, 0, 34]; // format 0: glyph 1 is SID 34 ("A")
    let mut private = Vec::new();
    dict_int(&mut private, 500);
    private.push(20); // defaultWidthX
    dict_int(&mut private, 0);
    private.push(21); // nominalWidthX
    const TOP_LEN: usize = 4 * 5 + 1 + 6 + 6 + 11; // FontBBox, charset, CharStrings, Private
    let base = header.len() + name.len() + (2 + 1 + 2 + TOP_LEN) + strings.len() + global_subrs.len();
    let charstrings_at = base + charset.len();
    let private_at = charstrings_at + charstrings.len();
    let mut top = Vec::new();
    for v in [0, -200, 600, 800] { dict_int(&mut top, v); }
    top.push(5); // FontBBox
    dict_int(&mut top, base as i32);
    top.push(15); // charset
    dict_int(&mut top, charstrings_at as i32);
    top.push(17); // CharStrings
    dict_int(&mut top, private.len() as i32);
    dict_int(&mut top, private_at as i32);
    top.push(18); // Private (size, offset)
    debug_assert_eq!(top.len(), TOP_LEN);
    [&header[..], &name, &index(&[&top]), &strings, &global_subrs, &charset, &charstrings, &private].concat()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::draw_list::{DrawFlags, DrawList};

    #[test]
    fn round_trip_and_diff() {
        let mut dl = DrawList::new();
        dl.reset_for_new_frame();
        dl.add_rect_filled_with(Vec2::new(1.0, 2.0), Vec2::new(30.0, 40.0), Color::rgb(1, 2, 3), 4.0, DrawFlags::NONE);
        dl.add_backdrop_blur_with(Vec2::new(0.0, 0.0), Vec2::new(10.0, 10.0), 6.0, 2.0, Color::TRANSPARENT, 1.0);
        let mut dd = DrawData { framebuffer_scale: Vec2::new(1.0, 1.0), display_size: Vec2::new(64.0, 64.0), ..Default::default() };
        dd.add_draw_list(&dl);
        let dump = DrawDump::from_draw_data(&dd);
        assert!(dump.lists[0].commands.iter().any(|c| c.kind == KIND_BLUR));
        let bytes = dump.to_bytes();
        let back = DrawDump::parse(&bytes).expect("parses");
        assert_eq!(back, dump);
        assert_eq!(back.first_difference(&dump), None);
        let mut changed = back.clone();
        changed.lists[0].vertices[3].pos.x += 0.001;
        assert!(changed.first_difference(&dump).unwrap().contains("vertex 3"));
        // Damaged input is an error, never a panic.
        for n in 0..bytes.len() {
            assert!(DrawDump::parse(&bytes[..n]).is_err());
        }
        let mut bad = bytes.clone();
        bad[4] = 2;
        assert!(DrawDump::parse(&bad).is_err());
    }

    #[test]
    fn cff_test_font_is_well_formed() {
        let f = cff_test_font();
        assert_eq!(&f[..4], &[1, 0, 4, 1]);
        // The Top DICT's offsets point at the charset and the CharStrings INDEX.
        let charset_at = f.windows(3).position(|w| w == [0, 0, 34]).unwrap();
        assert_eq!(&f[charset_at + 3..charset_at + 6], &[0, 2, 1], "CharStrings INDEX: 2 glyphs, offSize 1");
        // The built-in parser rejects it (FreeType is the only way in).
        assert!(crate::text::truetype::tt_init_font(&f).is_err());
    }
}
