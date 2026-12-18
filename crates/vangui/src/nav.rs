//! Keyboard and gamepad navigation (port of `src/nav/vg_nav.vg`).
//!
//! Spatial navigation with the arrow keys / d-pad / left stick, linear Tab
//! order, activation with Enter / Space / A, a focus ring drawn on the
//! foreground list. Items register themselves from `item_add()` while
//! navigation is enabled; `new_frame()` moves the focus using the items
//! registered last frame.

use crate::core::context::Context;
use crate::core::input_types::{GamepadButton, Key};
use crate::core::types::{Color, Id, Rect, Vec2};
use crate::core::window_state::WinIdx;
use crate::draw::draw_list::DrawFlags;
use crate::core::flags::{ITEM_FLAG_NO_NAV_DEFAULT_FOCUS, ITEM_FLAG_NO_TAB_STOP};

/// A focusable item registered this frame.
#[derive(Clone, Copy, Debug)]
pub(crate) struct NavItem {
    pub id: Id,
    pub rect: Rect,
    pub focusable: bool,
    pub window: Option<WinIdx>,
    pub tab_stop: bool,
    /// `NAV_LEFT_JUMPS_TO_PARENT` target.
    pub left_parent: Id,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NavDir {
    Left,
    Right,
    Up,
    Down,
}

impl Context {
    pub fn nav_enable(&mut self) { self.nav_enabled = true; }
    pub fn nav_disable(&mut self) { self.nav_enabled = false; }
    pub fn nav_is_enabled(&self) -> bool { self.nav_enabled }

    /// Registration (called by `item_add` for navigable items).
    pub(crate) fn nav_register_item(&mut self, id: Id, rect: Rect) {
        if !self.nav_enabled {
            return;
        }
        let f = self.item_flags;
        self.nav_items.push(NavItem {
            id,
            rect,
            focusable: f & ITEM_FLAG_NO_NAV_DEFAULT_FOCUS == 0,
            window: self.current_window,
            tab_stop: f & ITEM_FLAG_NO_TAB_STOP == 0,
            left_parent: Id::NONE,
        });
    }

    pub fn nav_is_focused(&self, id: Id) -> bool { self.nav_enabled && self.nav_focused_id == id }

    /// Moves the navigation focus to `id` and shows the ring.
    pub fn nav_set_focus(&mut self, id: Id) {
        self.nav_focused_id = id;
        self.nav_focus_visible = true;
        if let Some(item) = self.nav_items.iter().find(|i| i.id == id) {
            self.nav_focused_rect = item.rect;
        }
    }

    fn nav_find_best_candidate(&self, dir: NavDir) -> Id {
        if self.nav_items.is_empty() {
            return Id::NONE;
        }
        let fr = self.nav_focused_rect;
        let center = Vec2::new((fr.min.x + fr.max.x) * 0.5, (fr.min.y + fr.max.y) * 0.5);
        let mut best_id = Id::NONE;
        let mut best_score = 1e18f32;
        let focus_window = self.nav_items.iter().find(|i| i.id == self.nav_focused_id).and_then(|i| i.window);
        for item in &self.nav_items {
            if item.id == self.nav_focused_id || !item.focusable {
                continue;
            }
            let ic = Vec2::new((item.rect.min.x + item.rect.max.x) * 0.5, (item.rect.min.y + item.rect.max.y) * 0.5);
            let dx = ic.x - center.x;
            let dy = ic.y - center.y;
            let valid = match dir {
                NavDir::Left => dx < -1.0,
                NavDir::Right => dx > 1.0,
                NavDir::Up => dy < -1.0,
                NavDir::Down => dy > 1.0,
            };
            if !valid {
                continue;
            }
            // Prefer items along the primary axis, penalise off-axis distance.
            let (primary, secondary) = match dir {
                NavDir::Left | NavDir::Right => (dx.abs(), dy.abs()),
                NavDir::Up | NavDir::Down => (dy.abs(), dx.abs()),
            };
            let mut score = primary + secondary * 3.0; // heavy penalty for off-axis
            // Prefer the focused item's window, but still cross into another
            // window when it is the only candidate in that direction.
            if focus_window.is_some() && item.window != focus_window {
                score += 24.0;
            }
            if score < best_score {
                best_score = score;
                best_id = item.id;
            }
        }
        best_id
    }

    /// Linear order (window creation order, then rows top to bottom, then x).
    fn nav_find_next_tab(&self, reverse: bool) -> Id {
        if self.nav_items.is_empty() {
            return Id::NONE;
        }
        // Tab visits tab stops only (plus the current item, to find where we are).
        let mut order: Vec<usize> =
            (0..self.nav_items.len()).filter(|&i| self.nav_items[i].tab_stop || self.nav_items[i].id == self.nav_focused_id).collect();
        let window_rank = |w: Option<WinIdx>| -> usize { self.window_order.iter().position(|&x| Some(x) == w).unwrap_or(self.window_order.len()) };
        let before = |a: usize, b: usize| -> bool {
            let (ia, ib) = (&self.nav_items[a], &self.nav_items[b]);
            let (wa, wb) = (window_rank(ia.window), window_rank(ib.window));
            if wa != wb {
                return wa < wb;
            }
            if (ia.rect.min.y - ib.rect.min.y).abs() > 4.0 {
                return ia.rect.min.y < ib.rect.min.y;
            }
            ia.rect.min.x < ib.rect.min.x
        };
        // Insertion sort: the 4 px row tolerance is not a strict total order,
        // which Rust's library sorts reject; this one simply places each item.
        for i in 1..order.len() {
            let mut j = i;
            while j > 0 && before(order[j], order[j - 1]) {
                order.swap(j, j - 1);
                j -= 1;
            }
        }
        let mut cur: i64 = order.iter().position(|&i| self.nav_items[i].id == self.nav_focused_id).map_or(-1, |p| p as i64);
        if order.is_empty() {
            return Id::NONE;
        }
        // Step past the current item when it is not a tab stop itself.
        if cur >= 0 && !self.nav_items[order[cur as usize]].tab_stop {
            order.remove(cur as usize);
            if order.is_empty() {
                return Id::NONE;
            }
            if !reverse {
                cur -= 1;
            }
            if cur >= order.len() as i64 {
                cur = order.len() as i64 - 1;
            }
        }
        let n = order.len() as i64;
        let next = if reverse {
            if cur <= 0 { n - 1 } else { cur - 1 }
        } else if cur < 0 || cur >= n - 1 {
            0
        } else {
            cur + 1
        };
        self.nav_items[order[next as usize]].id
    }

    /// Runs at the start of each frame using the items registered last frame.
    pub(crate) fn nav_new_frame(&mut self) {
        // Gamepad: d-pad or left stick, dominant axis wins, edge then auto-repeat.
        let gp = &self.gamepad;
        let aim = gp.stick(false);
        let (mut ax, mut ay) = (aim.x, aim.y);
        if gp.is_down(GamepadButton::DPadLeft) {
            ax = -1.0;
        }
        if gp.is_down(GamepadButton::DPadRight) {
            ax = 1.0;
        }
        if gp.is_down(GamepadButton::DPadUp) {
            ay = -1.0;
        }
        if gp.is_down(GamepadButton::DPadDown) {
            ay = 1.0;
        }
        let mut dir = 0;
        if ax.abs() > ay.abs() {
            if ax < 0.0 {
                dir = 1;
            } else if ax > 0.0 {
                dir = 2;
            }
        } else if ay != 0.0 {
            dir = if ay < 0.0 { 3 } else { 4 };
        }
        if dir != self.gamepad_dir_prev {
            self.gamepad_dir_time = -1.0;
        }
        self.gamepad_dir_prev = dir;
        self.gamepad_dir_time = if dir != 0 { self.gamepad_dir_time + self.delta_time } else { -1.0 };
        let gp_fire = dir != 0
            && (self.gamepad_dir_time <= self.delta_time
                || (self.gamepad_dir_time > 0.35 && self.gamepad_dir_time % 0.12 < self.delta_time));
        if !self.nav_enabled || self.focus_id != Id::NONE {
            self.nav_items.clear();
            return;
        }

        // If no item is focused, focus the first one... unless the user
        // dropped the focus with Escape: then only a navigation key brings it back.
        let nav_key = self.input.is_key_pressed(Key::Tab)
            || self.input.is_key_pressed(Key::UpArrow)
            || self.input.is_key_pressed(Key::DownArrow)
            || self.input.is_key_pressed(Key::LeftArrow)
            || self.input.is_key_pressed(Key::RightArrow)
            || gp_fire;
        if nav_key {
            self.nav_focus_dropped = false;
        }
        if self.nav_focused_id == Id::NONE && !self.nav_focus_dropped {
            if let Some(item) = self.nav_items.iter().find(|i| i.focusable) {
                self.nav_focused_id = item.id;
                self.nav_focused_rect = item.rect;
            }
        }

        let mut moved = false;
        // Keys claimed with set_item_key_owner() are left to their owner.
        let nav_repeat = |c: &Context, k: Key| !c.is_key_owned(k) && c.is_key_pressed_repeat(k);
        let nav_press = |c: &Context, k: Key| !c.is_key_owned(k) && c.input.is_key_pressed(k);
        let try_move = |c: &mut Context, d: NavDir, moved: &mut bool| {
            let next = c.nav_find_best_candidate(d);
            if next != Id::NONE {
                c.nav_set_focus(next);
                *moved = true;
            }
        };

        // Arrow keys: spatial. Left on a closed tree node with
        // NAV_LEFT_JUMPS_TO_PARENT goes to its parent node instead.
        let left_parent = self.nav_items.iter().find(|i| i.id == self.nav_focused_id).map_or(Id::NONE, |i| i.left_parent);
        if nav_repeat(self, Key::LeftArrow) && left_parent != Id::NONE {
            self.nav_set_focus(left_parent);
            moved = true;
        } else if nav_repeat(self, Key::LeftArrow) {
            try_move(self, NavDir::Left, &mut moved);
        }
        if nav_repeat(self, Key::RightArrow) {
            try_move(self, NavDir::Right, &mut moved);
        }
        // NAV_WRAP_X (multi-select grids): Left / Right off the end of a line go
        // on to the previous / next item in reading order.
        if !moved && self.frame_count <= self.nav_wrap_x_until && (nav_repeat(self, Key::LeftArrow) || nav_repeat(self, Key::RightArrow)) {
            let next = self.nav_find_next_tab(nav_repeat(self, Key::LeftArrow));
            if next != Id::NONE {
                self.nav_set_focus(next);
                moved = true;
            }
        }
        if nav_repeat(self, Key::UpArrow) {
            try_move(self, NavDir::Up, &mut moved);
        }
        if nav_repeat(self, Key::DownArrow) {
            try_move(self, NavDir::Down, &mut moved);
        }

        // Tab: linear.
        if nav_press(self, Key::Tab) {
            let next = self.nav_find_next_tab(self.input.key_shift());
            if next != Id::NONE {
                self.nav_set_focus(next);
                moved = true;
            }
        }
        // Enter / Space: activate the focused item.
        if (nav_press(self, Key::Enter) || nav_press(self, Key::Space)) && self.nav_focused_id != Id::NONE {
            self.nav_activate_id = self.nav_focused_id;
        }
        // Gamepad movement.
        if gp_fire {
            match dir {
                1 => try_move(self, NavDir::Left, &mut moved),
                2 => try_move(self, NavDir::Right, &mut moved),
                3 => try_move(self, NavDir::Up, &mut moved),
                4 => try_move(self, NavDir::Down, &mut moved),
                _ => {}
            }
        }
        // Shoulders walk the linear tab order, like Shift+Tab / Tab.
        let (lb, rb) = (self.gamepad.is_pressed(GamepadButton::LeftShoulder), self.gamepad.is_pressed(GamepadButton::RightShoulder));
        if lb || rb {
            let next = self.nav_find_next_tab(lb);
            if next != Id::NONE {
                self.nav_set_focus(next);
                moved = true;
            }
        }
        // A activates, B backs out of the focus ring (swapped with nav_swap_gamepad_buttons).
        let swap = self.config.nav_swap_gamepad_buttons;
        let activate = if swap { GamepadButton::B } else { GamepadButton::A };
        let cancel = if swap { GamepadButton::A } else { GamepadButton::B };
        if self.gamepad.is_pressed(activate) && self.nav_focused_id != Id::NONE {
            self.nav_activate_id = self.nav_focused_id;
        }
        if self.gamepad.is_pressed(cancel) {
            self.nav_focused_id = Id::NONE;
            self.nav_focus_visible = false;
        }
        // Escape drops the focused item (and, if asked, the focused window).
        if nav_press(self, Key::Escape) && self.focus_id == Id::NONE && self.open_popup_stack.is_empty() {
            if self.config.nav_escape_clear_focus_item {
                self.nav_focused_id = Id::NONE;
                self.nav_focus_visible = false;
                self.nav_focus_dropped = true;
            }
            if self.config.nav_escape_clear_focus_window {
                self.focused_window = None;
            }
        }
        // The focus ring shows after keyboard / gamepad use and hides on mouse
        // use (nav_cursor_visible_auto), or always (nav_cursor_visible_always).
        if self.config.nav_cursor_visible_auto {
            if moved {
                self.nav_focus_visible = true;
            }
            if self.input.mouse_clicked.get(0) {
                self.nav_focus_visible = false;
            }
        }
        if self.config.nav_cursor_visible_always {
            self.nav_focus_visible = true;
        }
        // nav_move_set_mouse_pos: the mouse follows the focus (the backend moves the OS cursor).
        if moved && self.config.nav_move_set_mouse_pos {
            self.input.mouse_pos = self.nav_focused_rect.center();
            self.want_set_mouse_pos = true;
        }
        // Focus ring pulse.
        self.nav_focus_ring_anim += self.delta_time * 3.0;
        if self.nav_focus_ring_anim > std::f32::consts::TAU {
            self.nav_focus_ring_anim -= std::f32::consts::TAU;
        }
        self.nav_moved_this_frame = moved;
        // This frame's widgets register again.
        self.nav_items.clear();
    }

    /// Kept for API compatibility: navigation runs automatically in `new_frame()`.
    pub fn nav_update(&mut self) {}

    /// Draws the pulsing focus ring on the foreground list (`render()` calls it).
    pub(crate) fn nav_render_focus_ring(&mut self) {
        if !self.nav_enabled || !self.nav_focus_visible || self.nav_focused_id == Id::NONE {
            return;
        }
        let r = self.nav_focused_rect;
        let pulse = 0.6 + 0.4 * self.nav_focus_ring_anim.sin();
        let alpha = (pulse * 200.0) as u8;
        let ring = Color::rgba(80, 160, 255, alpha);
        let pad = 2.0;
        let dl = &mut self.fg_draw_list;
        dl.add_rect_with(Vec2::new(r.min.x - pad, r.min.y - pad), Vec2::new(r.max.x + pad, r.max.y + pad), ring, 4.0, 2.0, DrawFlags::NONE);
        // Inner glow.
        let glow = Color::rgba(80, 160, 255, alpha / 3);
        dl.add_rect_with(Vec2::new(r.min.x - pad - 1.0, r.min.y - pad - 1.0), Vec2::new(r.max.x + pad + 1.0, r.max.y + pad + 1.0), glow, 5.0,
                    1.0, DrawFlags::NONE);
    }

    pub fn nav_get_focused_id(&self) -> Id { self.nav_focused_id }
    pub fn nav_wants_capture_keyboard(&self) -> bool { self.nav_enabled && self.nav_focus_visible }
}

#[cfg(test)]
mod tests {
    use crate::core::context::Context;
    use crate::core::flags::Cond;
    use crate::core::input_types::{Event, Key, ModFlags};
    use crate::core::types::{Id, Vec2};

    fn frame(ctx: &mut Context, events: &[Event], ids: &mut Vec<Id>, clicked: &mut Vec<bool>) {
        ctx.feed_events(events);
        ctx.new_frame();
        ctx.set_next_window_pos(Vec2::new(0.0, 0.0), Cond::Always);
        ctx.set_next_window_size(Vec2::new(300.0, 300.0));
        ids.clear();
        clicked.clear();
        if ctx.begin("N") {
            for name in ["A", "B", "C"] {
                clicked.push(ctx.button(name));
                ids.push(ctx.get_item_id());
            }
        }
        ctx.end();
        ctx.render();
    }

    #[test]
    fn tab_moves_and_enter_activates() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.nav_enable();
        let (mut ids, mut clicked) = (Vec::new(), Vec::new());
        frame(&mut ctx, &[], &mut ids, &mut clicked);
        // First frame with items: the first focusable item gets the focus.
        frame(&mut ctx, &[], &mut ids, &mut clicked);
        assert_eq!(ctx.nav_get_focused_id(), ids[0]);
        frame(&mut ctx, &[Event::make_key(Key::Tab, true, ModFlags::NONE)], &mut ids, &mut clicked);
        assert_eq!(ctx.nav_get_focused_id(), ids[1]);
        frame(&mut ctx, &[Event::make_key(Key::Tab, false, ModFlags::NONE), Event::make_key(Key::DownArrow, true, ModFlags::NONE)],
              &mut ids, &mut clicked);
        assert_eq!(ctx.nav_get_focused_id(), ids[2]);
        frame(&mut ctx, &[Event::make_key(Key::DownArrow, false, ModFlags::NONE), Event::make_key(Key::Enter, true, ModFlags::NONE)],
              &mut ids, &mut clicked);
        assert_eq!(clicked, vec![false, false, true]);
        // Escape drops the focus until a navigation key is used.
        frame(&mut ctx, &[Event::make_key(Key::Enter, false, ModFlags::NONE), Event::make_key(Key::Escape, true, ModFlags::NONE)],
              &mut ids, &mut clicked);
        assert_eq!(ctx.nav_get_focused_id(), Id::NONE);
        frame(&mut ctx, &[Event::make_key(Key::Escape, false, ModFlags::NONE)], &mut ids, &mut clicked);
        assert_eq!(ctx.nav_get_focused_id(), Id::NONE);
    }
}
