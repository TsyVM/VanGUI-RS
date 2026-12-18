//! Drag and drop (port of `src/core/vg_dragdrop.vg`).
//!
//! ```ignore
//! if ctx.begin_drag_drop_source() {
//!     ctx.set_drag_drop_payload("ITEM", &index.to_le_bytes());
//!     ctx.text(format!("Moving {index}"));           // preview under the cursor
//!     ctx.end_drag_drop_source();
//! }
//! if ctx.begin_drag_drop_target() {
//!     if let Some(bytes) = ctx.accept_drag_drop_payload(Some("ITEM")) { /* ... */ }
//!     ctx.end_drag_drop_target();
//! }
//! ```
//!
//! Payload type names are limited to 31 bytes and payloads to 64 KiB.

use crate::core::context::Context;
use crate::core::flags::DragDropFlags;
use crate::core::id::{hash_int, hash_ptr, hash_str};
use crate::core::input_types::MouseButton;
use crate::core::style_types::StyleColor;
use crate::core::types::Id;
use crate::draw::draw_list::DrawFlags;

const MAX_PAYLOAD_TYPE: usize = 32;
const MAX_PAYLOAD_SIZE: usize = 64 * 1024;

impl Context {
    /// Makes the last item a drag source; true while it is being dragged
    /// (emit the preview, then call [`Context::end_drag_drop_source`]).
    ///
    /// Uses `flags = DragDropFlags::NONE`; [`begin_drag_drop_source_with`](Self::begin_drag_drop_source_with) takes every argument.
    pub fn begin_drag_drop_source(&mut self) -> bool { self.begin_drag_drop_source_with(DragDropFlags::NONE) }
    /// [`begin_drag_drop_source`](Self::begin_drag_drop_source) with every argument.
    ///
    /// Makes the last item a drag source; true while it is being dragged
    /// (emit the preview, then call [`Context::end_drag_drop_source`]).
    pub fn begin_drag_drop_source_with(&mut self, flags: DragDropFlags) -> bool {
        let Some(wi) = self.current_window else { return false };
        let mut src = self.item_state.last_item_id;

        // An external source (OS drag, a custom gesture) starts the drag directly.
        if flags.intersects(DragDropFlags::SOURCE_EXTERN) {
            src = hash_str("#SourceExtern", Id::NONE);
            if !self.drag_drop_active {
                self.drag_drop_active = true;
                self.drag_drop_source_id = src;
                self.drag_drop_payload_type.clear();
                self.drag_drop_payload_data.clear();
            } else if self.drag_drop_source_id != src {
                return false;
            }
            self.drag_drop_source_flags = flags;
            self.drag_drop_frame = self.frame_count;
            self.drag_drop_tooltip_open = !flags.intersects(DragDropFlags::SOURCE_NO_PREVIEW_TOOLTIP)
                && self.drag_drop_no_tooltip_frame + 1 < self.frame_count
                && self.begin_tooltip();
            return true;
        }

        // Items without an ID (text, images) may opt in with SOURCE_ALLOW_NULL_ID.
        if src == Id::NONE {
            if !flags.intersects(DragDropFlags::SOURCE_ALLOW_NULL_ID) {
                return false;
            }
            let r = self.item_state.last_item_rect;
            src = hash_ptr(wi.get() + 1, hash_int((r.min.x * 7.0 + r.min.y) as i32, Id::NONE));
            if self.item_state.last_item_hovered && self.input.is_mouse_clicked(MouseButton::Left) {
                self.set_active_id(src, Some(wi));
            }
            if self.item_state.active_id == src {
                self.keep_alive_id(src);
            }
        }
        if self.item_state.active_id != src && !(self.drag_drop_active && self.drag_drop_source_id == src) {
            return false;
        }
        if !self.input.is_mouse_down(MouseButton::Left) {
            return false;
        }
        if !self.drag_drop_active && !self.is_mouse_dragging(MouseButton::Left) {
            return false;
        }

        self.keep_alive_id(src);
        if !self.drag_drop_active {
            self.drag_drop_active = true;
            self.drag_drop_source_id = src;
            self.drag_drop_payload_type.clear();
            self.drag_drop_payload_data.clear();
        }
        self.drag_drop_frame = self.frame_count;
        self.drag_drop_source_flags = flags;
        // The dragged item stops reporting hover, so its own tooltip code stays quiet.
        if !flags.intersects(DragDropFlags::SOURCE_NO_DISABLE_HOVER) {
            self.item_state.last_item_hovered = false;
        }
        // Preview tooltip (the caller emits its content), unless the target
        // under the mouse asked to hide it last frame.
        let target_hides = self.drag_drop_no_tooltip_frame + 1 >= self.frame_count && self.drag_drop_no_tooltip_frame != 0;
        self.drag_drop_tooltip_open =
            if !flags.intersects(DragDropFlags::SOURCE_NO_PREVIEW_TOOLTIP) && !target_hides { self.begin_tooltip() } else { false };
        true
    }

    /// Sets what the drag carries; true when a target accepted it this frame.
    /// Refused (false) for a type name of 32+ bytes or a payload over 64 KiB.
    ///
    /// Uses `_flags = DragDropFlags::NONE`; [`set_drag_drop_payload_with`](Self::set_drag_drop_payload_with) takes every argument.
    pub fn set_drag_drop_payload(&mut self, ty: &str, data: &[u8]) -> bool { self.set_drag_drop_payload_with(ty, data, DragDropFlags::NONE) }
    /// [`set_drag_drop_payload`](Self::set_drag_drop_payload) with every argument.
    ///
    /// Sets what the drag carries; true when a target accepted it this frame.
    /// Refused (false) for a type name of 32+ bytes or a payload over 64 KiB.
    pub fn set_drag_drop_payload_with(&mut self, ty: &str, data: &[u8], _flags: DragDropFlags) -> bool {
        if !self.drag_drop_active {
            return false;
        }
        debug_assert!(ty.len() < MAX_PAYLOAD_TYPE, "payload type name too long (max 31 bytes)");
        debug_assert!(data.len() <= MAX_PAYLOAD_SIZE, "payload too large (max 64 KiB)");
        if ty.len() >= MAX_PAYLOAD_TYPE || data.len() > MAX_PAYLOAD_SIZE {
            return false;
        }
        self.drag_drop_payload_type.clear();
        self.drag_drop_payload_type.push_str(ty);
        self.drag_drop_payload_data.clear();
        self.drag_drop_payload_data.extend_from_slice(data);
        self.drag_drop_accepted
    }

    pub fn end_drag_drop_source(&mut self) {
        if self.drag_drop_tooltip_open {
            self.end_tooltip();
        }
        self.drag_drop_tooltip_open = false;
    }

    /// Makes the last item a drop target; true while a drag hovers it.
    pub fn begin_drag_drop_target(&mut self) -> bool {
        let Some(wi) = self.current_window else { return false };
        if !self.drag_drop_active {
            return false;
        }
        let is = &self.item_state;
        if is.last_item_id != Id::NONE && is.last_item_id == self.drag_drop_source_id {
            return false; // not onto itself
        }
        if self.hovered_window != Some(wi) {
            return false;
        }
        let r = is.last_item_rect.intersect(self.win(wi).clip_rect);
        if !r.contains(self.input.mouse_pos) {
            return false;
        }
        self.drag_drop_target_rect = self.item_state.last_item_rect;
        true
    }

    /// The payload when it matches `ty` (None = any type) and was dropped this
    /// frame (or is still being dragged, with `ACCEPT_BEFORE_DELIVERY`). Draws
    /// the target highlight unless asked not to.
    ///
    /// Uses `flags = DragDropFlags::NONE`; [`accept_drag_drop_payload_with`](Self::accept_drag_drop_payload_with) takes every argument.
    pub fn accept_drag_drop_payload(&mut self, ty: Option<&str>) -> Option<&[u8]> { self.accept_drag_drop_payload_with(ty, DragDropFlags::NONE) }
    /// [`accept_drag_drop_payload`](Self::accept_drag_drop_payload) with every argument.
    ///
    /// The payload when it matches `ty` (None = any type) and was dropped this
    /// frame (or is still being dragged, with `ACCEPT_BEFORE_DELIVERY`). Draws
    /// the target highlight unless asked not to.
    pub fn accept_drag_drop_payload_with(&mut self, ty: Option<&str>, flags: DragDropFlags) -> Option<&[u8]> {
        if !self.drag_drop_active {
            return None;
        }
        if let Some(t) = ty {
            if self.drag_drop_payload_type != t {
                return None;
            }
        }
        self.drag_drop_accepted = true;
        if flags.intersects(DragDropFlags::ACCEPT_NO_PREVIEW_TOOLTIP) {
            self.drag_drop_no_tooltip_frame = self.frame_count;
        }
        if let Some(wi) = self.current_window {
            let r0 = self.drag_drop_target_rect;
            let fr = self.style.frame_rounding;
            if flags.intersects(DragDropFlags::ACCEPT_DRAW_AS_HOVERED) {
                let c = self.style_color(StyleColor::ButtonHovered, 0.5);
                self.win_mut(wi).draw_list.add_rect_filled_with(r0.min, r0.max, c, fr, DrawFlags::NONE);
            }
            if !flags.intersects(DragDropFlags::ACCEPT_NO_DRAW_DEFAULT_RECT) {
                let mut r = r0;
                r.expand(self.style.drag_drop_target_padding);
                let rounding = if self.style.drag_drop_target_rounding < 0.0 { fr } else { self.style.drag_drop_target_rounding };
                let bg = self.style_color(StyleColor::DragDropTargetBg, 1.0);
                let bc = self.style_color(StyleColor::DragDropTarget, 1.0);
                let bs = self.style.drag_drop_target_border_size;
                let dl = &mut self.win_mut(wi).draw_list;
                dl.push_clip_rect_full_screen();
                dl.add_rect_filled_with(r.min, r.max, bg, rounding, DrawFlags::NONE);
                if bs > 0.0 {
                    dl.add_rect_with(r.min, r.max, bc, rounding, bs, DrawFlags::NONE);
                }
                dl.pop_clip_rect();
            }
        }
        let delivered = self.input.is_mouse_released(MouseButton::Left);
        if !delivered && !flags.intersects(DragDropFlags::ACCEPT_BEFORE_DELIVERY) {
            return None;
        }
        if delivered {
            // Stays valid this frame.
            self.drag_drop_delivered_payload = core::mem::take(&mut self.drag_drop_payload_data);
            self.drag_drop_payload_data = self.drag_drop_delivered_payload.clone();
            self.drag_drop_active = false;
            self.drag_drop_source_id = Id::NONE;
            return Some(&self.drag_drop_delivered_payload);
        }
        Some(&self.drag_drop_payload_data)
    }

    pub fn end_drag_drop_target(&mut self) {}

    /// While a drag is active: true once (after 0.7 s) when `id` has been
    /// hovered long enough — tree nodes and tabs open / select themselves.
    pub(crate) fn drag_drop_hold_to_open(&mut self, id: Id, hovered: bool) -> bool {
        if !self.drag_drop_active || id == Id::NONE || self.drag_drop_source_flags.intersects(DragDropFlags::SOURCE_NO_HOLD_TO_OPEN_OTHERS) {
            return false;
        }
        if !hovered {
            if self.drag_drop_hold_id == id {
                self.drag_drop_hold_id = Id::NONE;
            }
            return false;
        }
        if self.drag_drop_hold_id != id {
            self.drag_drop_hold_id = id;
            self.drag_drop_hold_time = 0.0;
            return false;
        }
        let before = self.drag_drop_hold_time;
        self.drag_drop_hold_time += self.delta_time;
        before < 0.70 && self.drag_drop_hold_time >= 0.70 // fires once
    }

    pub fn is_drag_drop_active(&self) -> bool { self.drag_drop_active }

    /// The type name of the payload being dragged.
    pub fn get_drag_drop_payload_type(&self) -> Option<&str> {
        self.drag_drop_active.then_some(self.drag_drop_payload_type.as_str())
    }
    /// The bytes of the payload being dragged.
    pub fn get_drag_drop_payload_data(&self) -> Option<&[u8]> { self.drag_drop_active.then_some(self.drag_drop_payload_data.as_slice()) }
}
