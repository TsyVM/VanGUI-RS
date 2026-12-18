//! INI settings (port of `src/core/vg_settings.vg`).
//!
//! Format:
//! ```text
//! [Window][Name]
//! Pos=60,60
//! Size=400,300
//! Collapsed=0
//! ```
//! Settings for windows that do not exist yet are kept and applied when the
//! window is created. Malformed lines are ignored; numbers are clamped to
//! ±100000; a settings file over 8 MB is read only up to 8 MB.
//!
//! `[Table][...]` and `[Docking][Data]` sections belong to the table and
//! docking modules, which are not ported yet: their lines are kept verbatim
//! and written back, so a settings file round-trips through the Rust port
//! without losing them. Entries of windows not created this session are
//! written sorted by name (the C++ order is the unspecified hash-map order).

use std::path::Path;

use crate::core::context::Context;
use crate::core::flags::WindowFlags;
use crate::core::window_state::{apply_window_settings, WindowKind, WindowSettings};

const MAX_SETTINGS_FILE: usize = 8 << 20;

fn parse_int_prefix(s: &str) -> Option<i64> {
    // std::from_chars: optional '-', then digits; trailing text is ignored.
    let b = s.as_bytes();
    let mut i = 0usize;
    let neg = b.first() == Some(&b'-');
    if neg { i = 1; }
    let start = i;
    let mut v: i64 = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        v = v.saturating_mul(10).saturating_add((b[i] - b'0') as i64);
        i += 1;
    }
    if i == start { return None; }
    if v > i32::MAX as i64 + 1 { return None; } // out of int range: from_chars fails
    let v = if neg { -v } else { v };
    if v < i32::MIN as i64 || v > i32::MAX as i64 { return None; }
    Some(v)
}

fn parse_pair(v: &str) -> Option<(f32, f32)> {
    let comma = v.find(',')?;
    let x = parse_int_prefix(&v[..comma])?;
    let y = parse_int_prefix(&v[comma + 1..])?;
    Some((x.clamp(-100_000, 100_000) as f32, y.clamp(-100_000, 100_000) as f32))
}

impl Context {
    fn skip_window_settings(&self, w: &crate::core::window_state::Window) -> bool {
        w.kind != WindowKind::Regular || w.flags.contains(WindowFlags::NO_SAVED_SETTINGS) || w.name.starts_with("##")
            || w.name == "Debug##Default"
    }

    /// The settings as INI text.
    pub fn save_ini_settings_to_memory(&self) -> String {
        let mut out = String::new();
        if self.config.debug_ini_settings {
            out.push_str("; VanGUI settings. [Window][name]: Pos / Size in pixels, Collapsed 0 or 1.\n\
                          ; [Table][0xID,columns]: Column n Width (fixed, -1 auto) Weight (stretch) Visible Order Sort (order + ^ v -).\n\n");
        }
        for &wi in &self.window_order {
            let w = self.win(wi);
            if self.skip_window_settings(w) { continue; }
            out.push_str(&format!("[Window][{}]\nPos={},{}\nSize={},{}\nCollapsed={}\n\n", w.name,
                                  w.pos.x as i32, w.pos.y as i32, w.size.x as i32, w.size.y as i32, w.collapsed as i32));
        }
        let mut pending: Vec<(&String, &WindowSettings)> = self.pending_window_settings.iter().collect();
        pending.sort_by(|a, b| a.0.cmp(b.0));
        for (name, st) in pending {
            if self.find_window_by_name(name).is_some() { continue; }
            out.push_str(&format!("[Window][{}]\nPos={},{}\nSize={},{}\nCollapsed={}\n\n", name,
                                  st.pos.x as i32, st.pos.y as i32, st.size.x as i32, st.size.y as i32, st.collapsed as i32));
        }
        self.tables_save_settings(&mut out);
        // Dock layout (the same text as dock_layout_to_string()).
        let dock = self.dock_layout_to_string();
        if !dock.is_empty() {
            out.push_str("[Docking][Data]\n");
            out.push_str(&dock);
            if !dock.ends_with('\n') { out.push('\n'); }
            out.push('\n');
        }
        out
    }

    /// Writes the settings file.
    pub fn save_ini_settings_to_disk(&self, path: impl AsRef<Path>) -> std::io::Result<()> {
        crate::core::file::write_file(path.as_ref(), self.save_ini_settings_to_memory().as_bytes())
    }

    /// Reads settings text (unknown sections and malformed lines are ignored).
    pub fn load_ini_settings_from_memory(&mut self, data: &str) -> bool {
        let mut current = String::new();
        let mut table_section = String::new();
        let mut in_dock = false;
        let mut dock_text = String::new();
        for raw in data.split('\n') {
            let line = raw.trim_end_matches(['\r', ' ']);
            if line.is_empty() || line.starts_with(';') { continue; }
            if line.starts_with("[Window][") && line.ends_with(']') && line.len() >= 10 {
                current = line[9..line.len() - 1].to_string();
                table_section.clear();
                in_dock = false;
                continue;
            }
            if line.starts_with("[Table][") && line.ends_with(']') && line.len() >= 9 {
                table_section = line[8..line.len() - 1].to_string();
                current.clear();
                in_dock = false;
                continue;
            }
            if line == "[Docking][Data]" {
                in_dock = true;
                current.clear();
                table_section.clear();
                continue;
            }
            if line.starts_with('[') {
                current.clear();
                table_section.clear();
                in_dock = false;
                continue;
            }
            if in_dock {
                if dock_text.len() < (1 << 20) {
                    dock_text.push_str(line);
                    dock_text.push('\n');
                }
                continue;
            }
            if !table_section.is_empty() {
                let section = table_section.clone();
                self.tables_load_settings_line(&section, line);
                continue;
            }
            if current.is_empty() { continue; }
            let Some(eq) = line.find('=') else { continue };
            let (key, val) = (&line[..eq], &line[eq + 1..]);
            let st = self.pending_window_settings.entry(current.clone()).or_default();
            match key {
                "Pos" => match parse_pair(val) {
                    Some((x, y)) => {
                        st.pos.x = x;
                        st.pos.y = y;
                        st.has_pos = true;
                    }
                    None => st.has_pos = false,
                },
                "Size" => match parse_pair(val) {
                    Some((x, y)) => {
                        st.size.x = x;
                        st.size.y = y;
                        st.has_size = true;
                    }
                    None => st.has_size = false,
                },
                "Collapsed" => st.collapsed = val == "1",
                _ => {}
            }
        }
        let names: Vec<(String, WindowSettings)> = self.pending_window_settings.iter().map(|(k, v)| (k.clone(), *v)).collect();
        for (name, st) in names {
            if let Some(w) = self.find_window_by_name(&name) { apply_window_settings(self.win_mut(w), &st); }
        }
        if !dock_text.is_empty() { self.dock_layout_from_string(&dock_text); } // malformed text keeps the current layout
        true
    }

    /// Reads a settings file (at most 8 MB of it).
    pub fn load_ini_settings_from_disk(&mut self, path: impl AsRef<Path>) -> bool {
        let Ok(bytes) = std::fs::read(path.as_ref()) else { return false };
        let bytes = &bytes[..bytes.len().min(MAX_SETTINGS_FILE)];
        let text = String::from_utf8_lossy(bytes);
        self.load_ini_settings_from_memory(&text)
    }

    /// Something saved in the settings changed: save after `ini_saving_rate`.
    pub fn mark_ini_settings_dirty(&mut self) {
        if self.ini_dirty_timer <= 0.0 { self.ini_dirty_timer = crate::core::math::maxf(self.config.ini_saving_rate, 0.001); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::types::Vec2;

    #[test]
    fn int_parsing_like_from_chars() {
        assert_eq!(parse_pair("60,70"), Some((60.0, 70.0)));
        assert_eq!(parse_pair("-5,999999999"), Some((-5.0, 100_000.0)));
        assert_eq!(parse_pair("12px,3"), Some((12.0, 3.0)));
        assert_eq!(parse_pair("x,3"), None);
        assert_eq!(parse_pair("3"), None);
        assert_eq!(parse_pair("99999999999,1"), None);
    }

    #[test]
    fn round_trip_through_context() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.load_ini_settings_from_memory("[Window][Tools]\nPos=100,120\nSize=300,200\nCollapsed=0\n\n[Table][0x1,2]\nColumn 0 Width=50\n\n[Mystery]\nX=1\n");
        ctx.new_frame();
        let _ = ctx.begin("Tools");
        assert_eq!(ctx.get_window_pos(), Vec2::new(100.0, 120.0));
        assert_eq!(ctx.get_window_size(), Vec2::new(300.0, 200.0));
        ctx.end();
        ctx.render();
        let text = ctx.save_ini_settings_to_memory();
        assert!(text.contains("[Window][Tools]\nPos=100,120\nSize=300,200\nCollapsed=0\n"));
        // A table not used this session keeps its loaded settings, written the C++ way.
        assert!(text.contains("[Table][0x0000000000000001,2]\nColumn 0 Width=50 Weight=-1.0000 Visible=1 Order=-1 Sort=-1-\n\
                               Column 1 Width=-1 Weight=-1.0000 Visible=1 Order=-1 Sort=-1-\n"), "{text}");
        assert!(!text.contains("Mystery"));
        assert!(!text.contains("Debug##Default"));
    }
}
