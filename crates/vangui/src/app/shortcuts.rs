//! Shortcut registry (port of `src/app/vg_shortcuts.vg` and
//! `include/vangui/app/vg_shortcuts.h`): actions register an id and a chord;
//! [`Context::shortcut_triggered`] polls the chord; [`Context::shortcut_display`]
//! builds "Ctrl+Shift+P" for menus and the palette; [`Context::shortcut_conflict`]
//! finds another action bound to the same chord.

use crate::core::context::Context;
use crate::core::input::get_key_name;
use crate::core::input_types::{Key, ModFlags};

/// A registered shortcut (`VgShortcutInfo`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutInfo {
    pub id: String,
    pub label: String,
    pub mods: ModFlags,
    pub key: Key,
    pub enabled: bool,
}

const KNOWN_MODS: ModFlags = ModFlags(ModFlags::SHIFT.0 | ModFlags::CTRL.0 | ModFlags::ALT.0);

impl Context {
    fn shortcuts(&mut self) -> &mut Vec<ShortcutInfo> { self.enh().modules.get::<Vec<ShortcutInfo>>("shortcuts") }

    fn current_mods(&self) -> ModFlags {
        let mut mods = ModFlags::NONE;
        if self.input.key_ctrl() { mods |= ModFlags::CTRL; }
        if self.input.key_shift() { mods |= ModFlags::SHIFT; }
        if self.input.key_alt() { mods |= ModFlags::ALT; }
        mods
    }

    /// Registers (or updates) an action's chord. False for an empty id or no key.
    pub fn shortcut_register(&mut self, id: &str, label: &str, mods: ModFlags, key: Key) -> bool {
        if id.is_empty() || key == Key::None { return false; }
        let list = self.shortcuts();
        if let Some(e) = list.iter_mut().find(|e| e.id == id) {
            e.label = label.to_owned();
            e.mods = mods;
            e.key = key;
            return true;
        }
        list.push(ShortcutInfo { id: id.to_owned(), label: label.to_owned(), mods, key, enabled: true });
        true
    }

    pub fn shortcut_unregister(&mut self, id: &str) -> bool {
        let list = self.shortcuts();
        match list.iter().position(|e| e.id == id) {
            Some(i) => {
                list.remove(i);
                true
            }
            None => false,
        }
    }

    pub fn shortcut_rebind(&mut self, id: &str, mods: ModFlags, key: Key) -> bool {
        if key == Key::None { return false; }
        let Some(e) = self.shortcuts().iter_mut().find(|e| e.id == id) else { return false };
        e.mods = mods;
        e.key = key;
        true
    }

    /// The action's chord was pressed this frame (Ctrl / Shift / Alt must match exactly).
    pub fn shortcut_triggered(&mut self, id: &str) -> bool {
        let cur = self.current_mods();
        let Some(e) = self.shortcuts().iter().find(|e| e.id == id).cloned() else { return false };
        if !e.enabled { return false; }
        if (e.mods & KNOWN_MODS) != (cur & KNOWN_MODS) { return false; }
        self.is_key_pressed(e.key)
    }

    /// "Ctrl+Shift+P" for the action, or an empty string.
    pub fn shortcut_display(&mut self, id: &str) -> String {
        let Some(e) = self.shortcuts().iter().find(|e| e.id == id) else { return String::new() };
        let mut out = String::new();
        if e.mods.has(ModFlags::CTRL) { out.push_str("Ctrl+"); }
        if e.mods.has(ModFlags::SHIFT) { out.push_str("Shift+"); }
        if e.mods.has(ModFlags::ALT) { out.push_str("Alt+"); }
        out.push_str(get_key_name(e.key));
        out
    }

    pub fn shortcut_count(&mut self) -> i32 { self.shortcuts().len() as i32 }

    /// Id of another enabled shortcut using the same chord, or an empty string.
    pub fn shortcut_conflict(&mut self, id: &str) -> String {
        let list = self.shortcuts();
        let Some(e) = list.iter().find(|c| c.id == id) else { return String::new() };
        for other in list.iter() {
            if other.id == e.id || !other.enabled { continue; }
            if other.key == e.key && (other.mods & KNOWN_MODS) == (e.mods & KNOWN_MODS) { return other.id.clone(); }
        }
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::input_types::Event;

    #[test]
    fn register_display_conflict_and_trigger() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        assert!(!ctx.shortcut_register("", "x", ModFlags::NONE, Key::A));
        assert!(!ctx.shortcut_register("a", "x", ModFlags::NONE, Key::None));
        assert!(ctx.shortcut_register("save", "Save", ModFlags::CTRL, Key::S));
        assert!(ctx.shortcut_register("save2", "Save all", ModFlags::CTRL, Key::S));
        assert_eq!(ctx.shortcut_display("save"), "Ctrl+S");
        assert_eq!(ctx.shortcut_conflict("save"), "save2");
        assert!(ctx.shortcut_rebind("save2", ModFlags::CTRL | ModFlags::SHIFT, Key::S));
        assert_eq!(ctx.shortcut_conflict("save"), "");
        assert_eq!(ctx.shortcut_display("save2"), "Ctrl+Shift+S");
        assert_eq!(ctx.shortcut_count(), 2);
        ctx.feed_event(Event::make_key(Key::LeftControl, true, ModFlags::CTRL));
        ctx.feed_event(Event::make_key(Key::S, true, ModFlags::CTRL));
        ctx.new_frame();
        assert!(ctx.shortcut_triggered("save"));
        assert!(!ctx.shortcut_triggered("save2"), "Shift is not held");
        ctx.render();
        assert!(ctx.shortcut_unregister("save"));
        assert!(!ctx.shortcut_unregister("save"));
    }
}
