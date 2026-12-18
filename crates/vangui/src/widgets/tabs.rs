//! Tab bars (port of `src/widgets/vg_tabs.vg`).
//!
//! `begin_tab_bar()` lays the row out from what was submitted last frame
//! (order, widths, LEADING / TRAILING), so each `begin_tab_item()` can draw its
//! tab in place right away and return true for the selected tab. Tabs that do
//! not fit are shrunk (FITTING_POLICY_SHRINK), scrolled (FITTING_POLICY_SCROLL)
//! or shrunk to `style.tab_min_width_shrink` and then scrolled (the default,
//! mixed). Selection persists per context; if the selected tab stops being
//! submitted, the first tab becomes selected.

use std::collections::HashMap;

use crate::core::context::{Context, DrawTarget};
use crate::core::flags::{ButtonFlags, HoveredFlags, TabBarFlags, TabItemFlags, WindowFlags};
use crate::core::id::hash_str;
use crate::core::input_types::MouseButton;
use crate::core::math::{clampf, maxf, minf};
use crate::core::style_types::{Dir, StyleColor};
use crate::core::types::{length_sq, Id, Rect, Vec2};
use crate::core::window_state::{WinIdx, WindowKind};
use crate::draw::draw_list::DrawFlags;
use crate::text::layout::visible_label;

const TAB_LEADING: u32 = TabItemFlags::LEADING.bits();
const TAB_TRAILING: u32 = TabItemFlags::TRAILING.bits();
/// Flag bit of a `tab_item_button` (never selected, not listed).
const TAB_BUTTON: u32 = 0x8000_0000;
const STALE_STATE_AGE: u64 = 1200;

/// Per tab bar state, keyed by the bar's ID (`VgTabBarState`).
#[derive(Clone, Debug, Default)]
pub(crate) struct TabBarState {
    id: Id,
    flags: TabBarFlags,
    selected: Id,
    tabs: Vec<Id>,
    tabs_prev: Vec<Id>,
    last_frame: u64,
    row: Rect,
    x: f32,
    window: Option<WinIdx>,
    /// Display order (persists across frames).
    order: Vec<Id>,
    widths: HashMap<u64, f32>,
    rects: Vec<(u64, Rect)>,
    reorder_id: Id,
    /// `set_tab_item_closed()`.
    closed_this_frame: Vec<Id>,
    /// LEADING / TRAILING (high bit = a button).
    tab_flags: HashMap<u64, u32>,
    labels: HashMap<u64, String>,
    /// Each tab's (x, width) this frame.
    layout: HashMap<u64, (f32, f32)>,
    /// x range of the scrolling section.
    mid_clip: (f32, f32),
    scroll_x: f32,
    scroll_target: f32,
    scroll_buttons_w: f32,
    list_button_w: f32,
    scrolling: bool,
    seen: bool,
    had_tabs_before: bool,
    scroll_to: Id,
}

impl TabBarState {
    fn ideal_width(&self, id: Id) -> f32 { self.widths.get(&id.0).copied().unwrap_or(60.0) }
    fn flags_of(&self, id: Id) -> u32 { self.tab_flags.get(&id.0).copied().unwrap_or(0) }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TabFit {
    Shrink,
    Scroll,
    Mixed,
}

fn tab_fitting_policy(f: TabBarFlags) -> TabFit {
    if f.intersects(TabBarFlags::FITTING_POLICY_SCROLL) {
        return TabFit::Scroll;
    }
    if f.intersects(TabBarFlags::FITTING_POLICY_SHRINK) || f.intersects(TabBarFlags::FITTING_POLICY_RESIZE_DOWN) {
        return TabFit::Shrink;
    }
    TabFit::Mixed
}

/// Largest cap c such that sum(clamp(ideal, min_w, c)) <= avail.
fn tab_shrink_cap(ideal: &[f32], avail: f32, min_w: f32) -> f32 {
    let mut lo = min_w;
    let mut hi = ideal.iter().fold(0.0f32, |a, &w| maxf(a, w));
    if hi <= lo {
        return hi;
    }
    for _ in 0..24 {
        let mid = (lo + hi) * 0.5;
        let sum: f32 = ideal.iter().fold(0.0, |s, &w| s + maxf(minf(w, mid), minf(w, min_w)));
        if sum > avail {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    lo
}

/// Where a tab goes: its slot from the layout, or after the others when new.
fn tab_slot_rect(bar: &mut TabBarState, id: Id, ideal: f32) -> Rect {
    if let Some(&(x, w)) = bar.layout.get(&id.0) {
        return Rect::from_coords(x, bar.row.min.y, x + w, bar.row.max.y);
    }
    let r = Rect::from_coords(bar.x, bar.row.min.y, bar.x + ideal, bar.row.max.y);
    bar.x += ideal + 1.0;
    r
}

fn tab_register(bar: &mut TabBarState, id: Id, ideal: f32, flags: u32, label: &str) {
    bar.tabs.push(id);
    if !bar.order.contains(&id) {
        bar.order.push(id);
    }
    bar.widths.insert(id.0, ideal);
    bar.tab_flags.insert(id.0, flags);
    let stored = bar.labels.entry(id.0).or_default();
    if stored != label {
        stored.clear();
        stored.push_str(label);
    }
}

/// Clip for a tab: scrolled tabs stay inside the middle section.
fn tab_clip(bar: &TabBarState, flags: u32) -> Rect {
    if flags & (TAB_LEADING | TAB_TRAILING) != 0 {
        return bar.row;
    }
    Rect::from_coords(bar.mid_clip.0, bar.row.min.y, bar.mid_clip.1, bar.row.max.y)
}

impl Context {
    /// Positions for every tab known from last frame.
    fn tab_layout_bar(&self, bar: &mut TabBarState, spacing: f32) {
        let st = &self.style;
        bar.layout.clear();
        let (mut lead_w, mut trail_w) = (0.0f32, 0.0f32);
        let mut mid: Vec<Id> = Vec::new();
        let mut mid_ideal: Vec<f32> = Vec::new();
        for &id in &bar.order {
            let f = bar.flags_of(id);
            let w = maxf(bar.ideal_width(id), st.tab_min_width_base);
            if f & TAB_LEADING != 0 {
                lead_w += w + spacing;
            } else if f & TAB_TRAILING != 0 {
                trail_w += w + spacing;
            } else {
                mid.push(id);
                mid_ideal.push(w);
            }
        }
        let x0 = bar.row.min.x + bar.list_button_w;
        let x1 = bar.row.max.x;
        let mut avail = maxf(0.0, (x1 - x0) - lead_w - trail_w);
        let mut total = mid_ideal.iter().fold(0.0f32, |s, &w| s + w + spacing);

        let fit = tab_fitting_policy(bar.flags);
        let mut widths = mid_ideal.clone();
        bar.scrolling = false;
        if total > avail && !mid.is_empty() {
            if fit != TabFit::Scroll {
                let min_w = if fit == TabFit::Mixed { maxf(st.tab_min_width_shrink, st.tab_min_width_base) } else { st.tab_min_width_base };
                let room = avail - spacing * mid.len() as f32;
                let cap = tab_shrink_cap(&mid_ideal, room, min_w);
                total = 0.0;
                for (i, w) in widths.iter_mut().enumerate() {
                    *w = maxf(minf(mid_ideal[i], cap), minf(mid_ideal[i], min_w));
                    total += *w + spacing;
                }
            }
            if total > avail + 0.5 {
                bar.scrolling = true;
            }
        }
        // Scroll buttons take room on the right while scrolling.
        bar.scroll_buttons_w = if bar.scrolling && !bar.flags.intersects(TabBarFlags::NO_TAB_LIST_SCROLLING_BUTTONS) {
            (st.font_size + st.frame_padding.x) * 2.0
        } else {
            0.0
        };
        avail = maxf(0.0, avail - bar.scroll_buttons_w);
        let max_scroll = maxf(0.0, total - avail);
        bar.scroll_target = clampf(bar.scroll_target, 0.0, max_scroll);
        // Move a little each frame towards the target (instant when far off).
        let d = bar.scroll_target - bar.scroll_x;
        bar.scroll_x = if d.abs() < 1.0 || d.abs() > avail { bar.scroll_target } else { bar.scroll_x + d * minf(1.0, self.delta_time * 15.0) };
        bar.scroll_x = clampf(bar.scroll_x, 0.0, max_scroll);

        let mut x = x0;
        for k in 0..bar.order.len() {
            let id = bar.order[k];
            if bar.flags_of(id) & TAB_LEADING != 0 {
                let w = maxf(bar.ideal_width(id), st.tab_min_width_base);
                bar.layout.insert(id.0, (x, w));
                x += w + spacing;
            }
        }
        bar.mid_clip = (x, x + avail);
        let mut mx = x - bar.scroll_x;
        for (i, id) in mid.iter().enumerate() {
            bar.layout.insert(id.0, (mx, widths[i]));
            mx += widths[i] + spacing;
        }
        let mut tx = x1 - trail_w;
        for k in 0..bar.order.len() {
            let id = bar.order[k];
            if bar.flags_of(id) & TAB_TRAILING != 0 {
                let w = maxf(bar.ideal_width(id), st.tab_min_width_base);
                bar.layout.insert(id.0, (tx, w));
                tx += w + spacing;
            }
        }
    }

    fn tab_bar_take(&mut self) -> Option<(Id, TabBarState)> {
        let id = *self.tab_bar_stack.last()?;
        let bar = self.tab_bars.remove(&id.0).unwrap_or_default();
        Some((id, bar))
    }

    /// Starts a tab bar; always true inside a window (pair with `end_tab_bar`).
    ///
    /// Uses `flags = TabBarFlags::NONE`; [`begin_tab_bar_with`](Self::begin_tab_bar_with) takes every argument.
    pub fn begin_tab_bar(&mut self, str_id: &str) -> bool { self.begin_tab_bar_with(str_id, TabBarFlags::NONE) }
    /// [`begin_tab_bar`](Self::begin_tab_bar) with every argument.
    ///
    /// Starts a tab bar; always true inside a window (pair with `end_tab_bar`).
    pub fn begin_tab_bar_with(&mut self, str_id: &str, flags: TabBarFlags) -> bool {
        let Some(wi) = self.current_window_for_items() else { return false };
        let id = hash_str(str_id, self.id_seed());
        let frame = self.frame_count;
        if self.tab_bars.len() > 128 && frame % 256 == 0 && self.tab_bar_stack.is_empty() {
            self.tab_bars.retain(|_, b| frame <= b.last_frame + STALE_STATE_AGE); // see begin_table()
        }
        let mut bar = self.tab_bars.remove(&id.0).unwrap_or_default();
        bar.had_tabs_before = bar.seen;
        bar.seen = true;
        bar.id = id;
        bar.flags = flags;
        // Drop a selection whose tab disappeared last frame.
        if bar.selected != Id::NONE && bar.last_frame + 1 == frame && !bar.tabs_prev.contains(&bar.selected) {
            bar.selected = Id::NONE;
        }
        bar.closed_this_frame.clear();
        bar.tabs_prev = core::mem::take(&mut bar.tabs);
        bar.last_frame = frame;
        let fs = self.style.font_size;
        let fp = self.style.frame_padding;
        let h = fs + fp.y * 2.0;
        let cursor = self.win(wi).cursor;
        bar.row = Rect::from_coords(cursor.x, cursor.y, self.line_max_x(wi), cursor.y + h);
        bar.rects.clear();
        bar.window = Some(wi);
        bar.list_button_w = if flags.intersects(TabBarFlags::TAB_LIST_POPUP_BUTTON) { h } else { 0.0 };
        self.tab_layout_bar(&mut bar, 1.0);
        bar.x = bar.row.min.x + bar.list_button_w;
        for &(x, w) in bar.layout.values() {
            bar.x = maxf(bar.x, x + w + 1.0);
        }
        self.item_size(Vec2::new(bar.row.width(), h), -1.0);
        let t = DrawTarget::Window(wi);
        let tbb = self.style.tab_bar_border_size;
        if tbb > 0.0 {
            let c = self.style_color(StyleColor::TabActive, 1.0);
            self.dl(t).add_line_with(Vec2::new(bar.row.min.x, bar.row.max.y - tbb * 0.5), Vec2::new(bar.row.max.x, bar.row.max.y - tbb * 0.5), c, tbb);
        }

        // Tab list popup button (left): lists every tab, selecting scrolls to it.
        if bar.list_button_w > 0.0 {
            let bb = Rect::new(bar.row.min, Vec2::new(bar.row.min.x + bar.list_button_w, bar.row.max.y));
            let bid = hash_str("#tablist", id);
            self.item_add(bid, bb);
            let popup = hash_str("#tablist_popup", id);
            let (pressed, hov, _) = self.button_behavior(bb, bid, ButtonFlags::NONE);
            if pressed {
                self.set_next_popup_pos(Vec2::new(bb.min.x, bb.max.y));
                self.open_popup_ex(popup, false);
            }
            let tr = self.style.tab_rounding;
            if hov {
                let c = self.style_color(StyleColor::TabHovered, 1.0);
                self.dl(t).add_rect_filled_with(bb.min, bb.max, c, tr, DrawFlags::ROUND_CORNERS_TOP);
            }
            let tc = self.style_color(StyleColor::Text, 1.0);
            self.render_arrow(t, Vec2::new(bb.min.x + (bb.width() - fs) * 0.5, bb.min.y + fp.y), tc, Dir::Down, 0.8);
            if self.begin_popup_window(popup, WindowFlags::NONE, WindowKind::Popup, None, None) {
                let order = bar.order.clone();
                for tab in order {
                    let Some(label) = bar.labels.get(&tab.0).cloned() else { continue };
                    if bar.flags_of(tab) & TAB_BUTTON != 0 {
                        continue; // buttons are not listed
                    }
                    self.push_id_int((tab.0 & 0x7FFF_FFFF) as i32);
                    if self.selectable_with(visible_label(&label), bar.selected == tab, crate::core::flags::SelectableFlags::NONE, Vec2::ZERO) {
                        bar.selected = tab;
                        bar.scroll_to = tab;
                    }
                    self.pop_id();
                }
                self.end_popup();
            }
        }
        self.tab_bars.insert(id.0, bar);
        self.tab_bar_stack.push(id);
        true
    }

    /// Ends the tab bar: reorder drops, scrolling buttons, selection fallback.
    pub fn end_tab_bar(&mut self) {
        debug_assert!(!self.tab_bar_stack.is_empty(), "end_tab_bar() without begin_tab_bar()");
        let Some((id, mut bar)) = self.tab_bar_take() else { return };
        if bar.selected == Id::NONE {
            if let Some(&t) = bar.tabs.iter().find(|&&t| bar.flags_of(t) & TAB_BUTTON == 0) {
                bar.selected = t;
            }
        }
        // Drop tabs that stopped being submitted (but keep the one being dragged).
        let (tabs, reorder) = (bar.tabs.clone(), bar.reorder_id);
        bar.order.retain(|o| tabs.contains(o) || *o == reorder);
        // ...and their cached data, so tab ids that change cannot grow the maps.
        if bar.widths.len() > bar.order.len() + 16 {
            let order: Vec<u64> = bar.order.iter().map(|i| i.0).collect();
            bar.widths.retain(|k, _| order.contains(k));
            bar.tab_flags.retain(|k, _| order.contains(k));
            bar.labels.retain(|k, _| order.contains(k));
        }

        // Scrolling: arrow buttons on the right and the mouse wheel over the row.
        if let (true, Some(w)) = (bar.scrolling, bar.window) {
            let t = DrawTarget::Window(w);
            if bar.scroll_buttons_w > 0.0 {
                let bw = bar.scroll_buttons_w * 0.5;
                let bx = bar.mid_clip.1;
                for i in 0..2 {
                    let bb = Rect::from_coords(bx + bw * i as f32, bar.row.min.y, bx + bw * (i + 1) as f32, bar.row.max.y);
                    let bid = hash_str(if i == 0 { "#scroll_left" } else { "#scroll_right" }, bar.id);
                    self.item_add(bid, bb);
                    let (pressed, hov, _) = self.button_behavior(bb, bid, ButtonFlags::REPEAT);
                    if pressed {
                        // Step to the previous / next tab, selecting it like 1.x.
                        let mids: Vec<Id> =
                            bar.order.iter().copied().filter(|&t| bar.flags_of(t) & (TAB_LEADING | TAB_TRAILING | TAB_BUTTON) == 0).collect();
                        if !mids.is_empty() {
                            let k = mids.iter().position(|&m| m == bar.selected).map_or(0, |p| p as i64);
                            let k = (k + if i == 0 { -1 } else { 1 }).clamp(0, mids.len() as i64 - 1);
                            bar.selected = mids[k as usize];
                            bar.scroll_to = bar.selected;
                        }
                    }
                    let tr = self.style.tab_rounding;
                    if hov {
                        let c = self.style_color(StyleColor::TabHovered, 1.0);
                        self.dl(t).add_rect_filled_with(bb.min, bb.max, c, tr, DrawFlags::ROUND_CORNERS_TOP);
                    }
                    let (fs, fpy) = (self.style.font_size, self.style.frame_padding.y);
                    let tc = self.style_color(StyleColor::Text, 1.0);
                    self.render_arrow(t, Vec2::new(bb.min.x + (bb.width() - fs * 0.8) * 0.5, bb.min.y + fpy), tc,
                                      if i == 0 { Dir::Left } else { Dir::Right }, 0.8);
                }
            }
            if bar.row.contains(self.input.mouse_pos) && self.hovered_window == Some(w) && self.input.scroll_delta.y != 0.0 {
                bar.scroll_target -= self.input.scroll_delta.y * self.style.font_size * 3.0;
            }
        }
        // Keep the newly selected tab in view.
        if bar.scroll_to != Id::NONE {
            if let Some(&(lx, lw)) = bar.layout.get(&bar.scroll_to.0) {
                let x0 = lx + bar.scroll_x;
                let x1 = x0 + lw;
                let left = bar.mid_clip.0 + bar.scroll_x;
                let width = bar.mid_clip.1 - bar.mid_clip.0;
                if x0 - left < bar.scroll_target {
                    bar.scroll_target = x0 - left;
                } else if x1 - left > bar.scroll_target + width {
                    bar.scroll_target = x1 - left - width;
                }
            }
            bar.scroll_to = Id::NONE;
        }

        if let (true, Some(w)) = (bar.reorder_id != Id::NONE, bar.window) {
            let mut rects = bar.rects.clone();
            rects.sort_by(|a, b| a.1.min.x.partial_cmp(&b.1.min.x).unwrap_or(core::cmp::Ordering::Equal));
            let mut insert_x = bar.row.max.x;
            let mut target = bar.order.len() as i32;
            let mx = self.input.mouse_pos.x;
            for (i, r) in rects.iter().enumerate() {
                if mx < r.1.center().x {
                    insert_x = r.1.min.x;
                    target = i as i32;
                    break;
                }
            }
            let c = self.style_color(StyleColor::SliderGrabActive, 1.0);
            self.win_mut(w).draw_list.add_line_with(Vec2::new(insert_x, bar.row.min.y), Vec2::new(insert_x, bar.row.max.y), c, 2.0);
            if !self.input.is_mouse_down(MouseButton::Left) {
                if let Some(from) = bar.order.iter().position(|&o| o == bar.reorder_id) {
                    let moved = bar.order.remove(from);
                    if (from as i32) < target {
                        target -= 1;
                    }
                    let target = target.clamp(0, bar.order.len() as i32) as usize;
                    bar.order.insert(target, moved);
                }
                bar.reorder_id = Id::NONE;
            }
        }
        self.tab_bars.insert(id.0, bar);
        self.tab_bar_stack.pop();
    }

    /// A tab; true while it is the selected one (emit its contents, then call
    /// [`Context::end_tab_item`]). With `p_open` it has a close button.
    ///
    /// Uses `p_open = None`, `flags = TabItemFlags::NONE`; [`begin_tab_item_with`](Self::begin_tab_item_with) takes every argument.
    pub fn begin_tab_item(&mut self, label: &str) -> bool { self.begin_tab_item_with(label, None, TabItemFlags::NONE) }
    /// [`begin_tab_item`](Self::begin_tab_item) with every argument.
    ///
    /// A tab; true while it is the selected one (emit its contents, then call
    /// [`Context::end_tab_item`]). With `p_open` it has a close button.
    pub fn begin_tab_item_with(&mut self, label: &str, p_open: Option<&mut bool>, flags: TabItemFlags) -> bool {
        if p_open.as_deref() == Some(&false) {
            return false;
        }
        let Some((bar_id, mut bar)) = self.tab_bar_take() else { return false };
        let r = self.tab_item_impl(&mut bar, label, p_open, flags);
        self.tab_bars.insert(bar_id.0, bar);
        r
    }

    fn tab_item_impl(&mut self, bar: &mut TabBarState, label: &str, mut p_open: Option<&mut bool>, flags: TabItemFlags) -> bool {
        let Some(w) = bar.window else { return false };
        if Some(w) != self.current_window {
            return false;
        }
        let id = hash_str(label, bar.id);
        if bar.closed_this_frame.contains(&id) {
            return false; // closed by set_tab_item_closed() this frame
        }
        let is_new = !bar.order.contains(&id);
        let vis = visible_label(label);
        let tw = self.calc_text_size_with(vis, false, 0.0).x;
        let st = &self.style;
        let (fs, fp, isx) = (st.font_size, st.frame_padding, st.item_inner_spacing.x);
        let close_w = if p_open.is_some() { fs + isx } else { 0.0 };
        let ideal = maxf(tw + fp.x * 2.0 + close_w, st.tab_min_width_base);
        let fl = flags.bits() & (TAB_LEADING | TAB_TRAILING);
        tab_register(bar, id, ideal, fl, label);
        if bar.selected == Id::NONE {
            bar.selected = id;
        }
        if flags.intersects(TabItemFlags::SET_SELECTED) {
            bar.selected = id;
            bar.scroll_to = id;
        }
        if is_new && bar.had_tabs_before && bar.flags.intersects(TabBarFlags::AUTO_SELECT_NEW_TABS) {
            bar.selected = id;
            bar.scroll_to = id;
        }

        let bb = tab_slot_rect(bar, id, ideal);
        bar.rects.push((id.0, bb));
        let clip = tab_clip(bar, fl);
        let hit = bb.intersect(clip);

        if hit.width() > 0.0 {
            self.item_add(id, hit);
        } else {
            self.item_state.last_item_id = id;
            self.item_state.last_item_rect = bb;
        }
        let (mut hovered, mut held) = (false, false);
        if hit.width() > 0.0 {
            let (pressed, h, hd) = self.button_behavior(hit, id, ButtonFlags::PRESSED_ON_CLICK);
            hovered = h;
            held = hd;
            if pressed {
                bar.selected = id;
                bar.scroll_to = id;
            }
        }
        // Dragging something over a tab for a moment selects it.
        if hit.width() > 0.0 {
            let over = hit.contains(self.input.mouse_pos) && self.hovered_window == Some(w);
            if self.drag_drop_hold_to_open(id, over) {
                bar.selected = id;
            }
        }
        if bar.flags.intersects(TabBarFlags::REORDERABLE)
            && !flags.intersects(TabItemFlags::NO_REORDER)
            && fl == 0
            && bar.reorder_id == Id::NONE
            && hit.contains(self.input.mouse_pos)
            && self.input.is_mouse_down(MouseButton::Left)
            && length_sq(self.input.mouse_pos - self.input.mouse_clicked_pos[0]) > 36.0
        {
            bar.reorder_id = id;
        }
        if hovered
            && self.input.is_mouse_clicked(MouseButton::Middle)
            && p_open.is_some()
            && !flags.intersects(TabItemFlags::NO_CLOSE_WITH_MIDDLE_MOUSE_BUTTON)
            && !bar.flags.intersects(TabBarFlags::NO_CLOSE_WITH_MIDDLE_MOUSE_BUTTON)
        {
            if let Some(p) = p_open.as_deref_mut() {
                *p = false;
            }
        }
        let selected = bar.selected == id;
        let root = self.win(w).root.unwrap_or(w);
        let focused = self.focused_window == Some(root);

        let t = DrawTarget::Window(w);
        self.dl(t).push_clip_rect(clip);
        let c = if selected {
            if focused { StyleColor::TabActive } else { StyleColor::TabUnfocusedActive }
        } else if hovered {
            StyleColor::TabHovered
        } else if focused {
            StyleColor::Tab
        } else {
            StyleColor::TabUnfocused
        };
        let st = &self.style;
        let (tr, tbs, tos) = (st.tab_rounding, st.tab_border_size, st.tab_bar_overline_size);
        let (min_w_sel, min_w_unsel) = (st.tab_close_button_min_width_selected, st.tab_close_button_min_width_unselected);
        let col = self.style_color(c, 1.0);
        self.dl(t).add_rect_filled_with(bb.min, bb.max, col, tr, DrawFlags::ROUND_CORNERS_TOP);
        if tbs > 0.0 {
            let bc = self.style_color(StyleColor::Border, 1.0);
            self.dl(t).add_rect_with(bb.min, bb.max, bc, tr, tbs, DrawFlags::ROUND_CORNERS_TOP);
        }
        if selected && bar.flags.intersects(TabBarFlags::DRAW_SELECTED_OVERLINE) && tos > 0.0 {
            let oc = self.style_color(if focused { StyleColor::TabSelectedOverline } else { StyleColor::TabDimmedSelectedOverline }, 1.0);
            self.dl(t).add_line_with(Vec2::new(bb.min.x + tr * 0.5, bb.min.y + tos * 0.5), Vec2::new(bb.max.x - tr * 0.5, bb.min.y + tos * 0.5), oc, tos);
        }

        // Close button: style.tab_close_button_min_width_* decides when it
        // shows (-1 always, 0 on hover, > 0 on hover when the tab is at least that wide).
        let min_w = if selected { min_w_sel } else { min_w_unsel };
        let unsaved = flags.intersects(TabItemFlags::UNSAVED_DOCUMENT);
        let show_close = p_open.is_some() && (min_w < 0.0 || (hovered && bb.width() >= min_w)) && (!unsaved || hovered);
        let sz = fs;
        let xb = Rect::from_coords(bb.max.x - fp.x * 0.5 - sz, bb.min.y + (bb.height() - sz) * 0.5, bb.max.x - fp.x * 0.5, bb.min.y + (bb.height() + sz) * 0.5);
        let text_max = if p_open.is_some() || unsaved { xb.min.x - isx * 0.5 } else { bb.max.x - fp.x };
        let text_clip = Rect::from_coords(bb.min.x + fp.x, bb.min.y, maxf(bb.min.x + fp.x, text_max), bb.max.y);
        let truncated = tw > text_clip.width() + 0.5;
        self.render_text_clipped(t, Vec2::new(text_clip.min.x, bb.min.y + fp.y), text_clip.max, vis, Vec2::ZERO, Some(text_clip));
        if unsaved && !show_close {
            let uc = self.style_color(StyleColor::UnsavedMarker, 1.0);
            self.dl(t).add_circle_filled(xb.center(), maxf(2.5, sz * 0.18), uc);
        }
        if show_close && hit.width() > 0.0 {
            let xid = hash_str("#CLOSE", id);
            self.set_next_item_allow_overlap();
            let xr = xb.intersect(clip);
            self.item_add(xid, xr);
            let (pressed, xh, _) = self.button_behavior(xr, xid, ButtonFlags::NONE);
            if pressed {
                if let Some(p) = p_open.as_deref_mut() {
                    *p = false;
                }
            }
            if xh {
                let hc = self.style_color(StyleColor::ButtonHovered, 1.0);
                self.dl(t).add_circle_filled(xb.center(), sz * 0.45, hc);
            }
            let m = xb.center();
            let k = sz * 0.2;
            let tc = self.style_color(StyleColor::Text, 1.0);
            let dl = self.dl(t);
            dl.add_line_with(Vec2::new(m.x - k, m.y - k), Vec2::new(m.x + k, m.y + k), tc, 1.25);
            dl.add_line_with(Vec2::new(m.x + k, m.y - k), Vec2::new(m.x - k, m.y + k), tc, 1.25);
        }
        self.dl(t).pop_clip_rect();
        self.item_state.last_item_rect = bb;
        self.item_state.last_item_id = id;
        // The full label in a tooltip when it had to be cut.
        if truncated
            && hovered
            && !held
            && !flags.intersects(TabItemFlags::NO_TOOLTIP)
            && !bar.flags.intersects(TabBarFlags::NO_TOOLTIP)
            && self.is_item_hovered_with(HoveredFlags::FOR_TOOLTIP)
        {
            self.set_tooltip(vis);
        }

        let closed = p_open.as_deref() == Some(&false);
        if !selected || (closed && !flags.intersects(TabItemFlags::NO_ASSUMED_CLOSURE)) {
            return false;
        }
        let push = !flags.intersects(TabItemFlags::NO_PUSH_ID);
        if push {
            self.id_stack.push(id);
        }
        self.tab_item_pushed_id.push(push);
        true
    }

    /// Ends the contents of the selected tab.
    pub fn end_tab_item(&mut self) {
        debug_assert!(!self.tab_item_pushed_id.is_empty(), "end_tab_item() without a successful begin_tab_item()");
        if let Some(pushed) = self.tab_item_pushed_id.pop() {
            if pushed {
                self.id_stack.pop();
            }
        }
    }

    /// A tab that behaves like a button (never selected); true when clicked.
    ///
    /// Uses `flags = TabItemFlags::NONE`; [`tab_item_button_with`](Self::tab_item_button_with) takes every argument.
    pub fn tab_item_button(&mut self, label: &str) -> bool { self.tab_item_button_with(label, TabItemFlags::NONE) }
    /// [`tab_item_button`](Self::tab_item_button) with every argument.
    ///
    /// A tab that behaves like a button (never selected); true when clicked.
    pub fn tab_item_button_with(&mut self, label: &str, flags: TabItemFlags) -> bool {
        let Some((bar_id, mut bar)) = self.tab_bar_take() else { return false };
        let r = (|| {
            let w = bar.window?;
            let id = hash_str(label, hash_str("#button", bar.id));
            let vis = visible_label(label);
            let fp = self.style.frame_padding;
            let tw = self.calc_text_size_with(vis, false, 0.0).x + fp.x * 2.0;
            let fl = flags.bits() & (TAB_LEADING | TAB_TRAILING);
            tab_register(&mut bar, id, tw, fl | TAB_BUTTON, label);
            let bb = tab_slot_rect(&mut bar, id, tw);
            let clip = tab_clip(&bar, fl);
            let hit = bb.intersect(clip);
            if hit.width() <= 0.0 {
                return Some(false);
            }
            self.item_add(id, hit);
            let (pressed, h, _) = self.button_behavior(hit, id, ButtonFlags::NONE);
            let t = DrawTarget::Window(w);
            self.dl(t).push_clip_rect(clip);
            if h {
                let c = self.style_color(StyleColor::TabHovered, 1.0);
                let tr = self.style.tab_rounding;
                self.dl(t).add_rect_filled_with(bb.min, bb.max, c, tr, DrawFlags::ROUND_CORNERS_TOP);
            }
            let tc = self.style_color(StyleColor::Text, 1.0);
            self.dl_text(t, Vec2::new(bb.min.x + fp.x, bb.min.y + fp.y), tc, vis.as_bytes(), 0.0);
            self.dl(t).pop_clip_rect();
            Some(pressed)
        })()
        .unwrap_or(false);
        self.tab_bars.insert(bar_id.0, bar);
        r
    }

    /// Notifies the bar that a tab was closed by code (selects a neighbour).
    pub fn set_tab_item_closed(&mut self, label: &str) {
        let Some((bar_id, mut bar)) = self.tab_bar_take() else { return };
        let id = hash_str(label, bar.id);
        bar.closed_this_frame.push(id);
        let pos = bar.order.iter().position(|&o| o == id);
        if bar.selected == id {
            // Select the neighbour in display order (right, else left).
            bar.selected = match pos {
                Some(p) if p + 1 < bar.order.len() => bar.order[p + 1],
                Some(p) if p > 0 => bar.order[p - 1],
                _ => Id::NONE,
            };
        }
        if let Some(p) = pos {
            bar.order.remove(p);
        }
        bar.widths.remove(&id.0);
        self.tab_bars.insert(bar_id.0, bar);
    }
}
