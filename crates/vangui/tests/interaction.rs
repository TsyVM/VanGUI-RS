//! Behaviour tests for interactions without a golden scene: drag and drop,
//! multi-select, splitter, image items.

use vangui::core::multi_select::{MultiSelectFlags, SelectionStorage};
use vangui::*;

/// Runs one frame with `events`, a fixed window, and `ui` inside it.
fn frame(ctx: &mut Context, events: &[Event], ui: &mut dyn FnMut(&mut Context)) {
    ctx.feed_events(events);
    ctx.new_frame();
    ctx.set_next_window_pos(Vec2::ZERO, Cond::Always);
    ctx.set_next_window_size(Vec2::new(400.0, 400.0));
    if ctx.begin("W") {
        ui(ctx);
    }
    ctx.end();
    ctx.render();
}

fn new_ctx() -> Context {
    let mut ctx = Context::new();
    ctx.set_fixed_delta_time(1.0 / 60.0);
    ctx.set_display_size(Vec2::new(800.0, 600.0));
    ctx
}

#[test]
fn drag_and_drop_delivers_the_payload() {
    let mut ctx = new_ctx();
    let mut src_rect = Rect::default();
    let mut dst_rect = Rect::default();
    let mut delivered: Option<Vec<u8>> = None;
    let ui = |c: &mut Context, src_rect: &mut Rect, dst_rect: &mut Rect, delivered: &mut Option<Vec<u8>>| {
        let _ = c.button_with("Source", Vec2::new(100.0, 30.0));
        *src_rect = Rect::new(c.get_item_rect_min(), c.get_item_rect_max());
        if c.begin_drag_drop_source() {
            let _ = c.set_drag_drop_payload("NUM", &42u32.to_le_bytes());
            c.text("dragging 42");
            c.end_drag_drop_source();
        }
        let _ = c.button_with("Target", Vec2::new(100.0, 30.0));
        *dst_rect = Rect::new(c.get_item_rect_min(), c.get_item_rect_max());
        if c.begin_drag_drop_target() {
            if let Some(p) = c.accept_drag_drop_payload(Some("NUM")) {
                *delivered = Some(p.to_vec());
            }
            c.end_drag_drop_target();
        }
    };
    frame(&mut ctx, &[], &mut |c| ui(c, &mut src_rect, &mut dst_rect, &mut delivered));
    let s = src_rect.center();
    let d = dst_rect.center();
    frame(&mut ctx, &[Event::make_mouse_move(s.x, s.y), Event::make_mouse_button(MouseButton::Left, true)], &mut |c| {
        ui(c, &mut src_rect, &mut dst_rect, &mut delivered)
    });
    // Drag past the threshold, then over the target.
    frame(&mut ctx, &[Event::make_mouse_move(s.x + 20.0, s.y + 20.0)], &mut |c| ui(c, &mut src_rect, &mut dst_rect, &mut delivered));
    assert!(ctx.is_drag_drop_active());
    assert_eq!(ctx.get_drag_drop_payload_type(), Some("NUM"));
    frame(&mut ctx, &[Event::make_mouse_move(d.x, d.y)], &mut |c| ui(c, &mut src_rect, &mut dst_rect, &mut delivered));
    assert!(delivered.is_none(), "nothing is delivered before the drop");
    frame(&mut ctx, &[Event::make_mouse_button(MouseButton::Left, false)], &mut |c| ui(c, &mut src_rect, &mut dst_rect, &mut delivered));
    assert_eq!(delivered.as_deref(), Some(&42u32.to_le_bytes()[..]));
    assert!(!ctx.is_drag_drop_active());
}

#[test]
fn multi_select_click_ctrl_and_shift() {
    let mut ctx = new_ctx();
    let mut sel = SelectionStorage::default();
    let mut rects: Vec<Rect> = Vec::new();
    let ui = |c: &mut Context, sel: &mut SelectionStorage, rects: &mut Vec<Rect>| {
        let io = c.begin_multi_select_with(MultiSelectFlags::NONE, sel.size(), 6).clone();
        sel.apply_requests(&io, 6);
        rects.clear();
        for i in 0..6 {
            c.set_next_item_selection_user_data(i as i64);
            let _ = c.selectable_with(&format!("Item {i}"), sel.contains(i as i64), SelectableFlags::NONE, Vec2::ZERO);
            rects.push(Rect::new(c.get_item_rect_min(), c.get_item_rect_max()));
        }
        let io = c.end_multi_select().clone();
        sel.apply_requests(&io, 6);
    };
    frame(&mut ctx, &[], &mut |c| ui(c, &mut sel, &mut rects));
    let click = |ctx: &mut Context, p: Vec2, mods: ModFlags, sel: &mut SelectionStorage, rects: &mut Vec<Rect>| {
        let mut ev = vec![Event::make_mouse_move(p.x, p.y)];
        if mods != ModFlags::NONE {
            let k = if mods.has(ModFlags::CTRL) { Key::LeftControl } else { Key::LeftShift };
            ev.push(Event::make_key(k, true, mods));
        }
        ev.push(Event::make_mouse_button(MouseButton::Left, true));
        frame(ctx, &ev, &mut |c| ui(c, sel, rects));
        // A selected item commits on release, so the modifier is held until after it.
        frame(ctx, &[Event::make_mouse_button(MouseButton::Left, false)], &mut |c| ui(c, sel, rects));
        if mods != ModFlags::NONE {
            let k = if mods.has(ModFlags::CTRL) { Key::LeftControl } else { Key::LeftShift };
            frame(ctx, &[Event::make_key(k, false, ModFlags::NONE)], &mut |c| ui(c, sel, rects));
        }
    };
    let r1 = rects[1].center();
    click(&mut ctx, r1, ModFlags::NONE, &mut sel, &mut rects);
    assert_eq!(sel.sorted(), vec![1]);
    let r4 = rects[4].center();
    click(&mut ctx, r4, ModFlags::SHIFT, &mut sel, &mut rects);
    assert_eq!(sel.sorted(), vec![1, 2, 3, 4]);
    let r2 = rects[2].center();
    click(&mut ctx, r2, ModFlags::CTRL, &mut sel, &mut rects);
    assert_eq!(sel.sorted(), vec![1, 3, 4]);
    let r5 = rects[5].center();
    click(&mut ctx, r5, ModFlags::NONE, &mut sel, &mut rects);
    assert_eq!(sel.sorted(), vec![5]);
}

#[test]
fn splitter_trades_sizes_within_minimums() {
    let mut ctx = new_ctx();
    let (mut a, mut b) = (100.0f32, 100.0f32);
    let mut bar = Rect::default();
    frame(&mut ctx, &[], &mut |c| {
        let _ = c.splitter_with(true, 8.0, &mut a, &mut b, 40.0, 40.0);
        bar = c.get_item_rect_min().into_rect(c.get_item_rect_max());
    });
    let p = bar.center();
    let ui = |c: &mut Context, a: &mut f32, b: &mut f32| {
        let _ = c.splitter_with(true, 8.0, a, b, 40.0, 40.0);
    };
    // Hover first: the splitter moves by the mouse delta of each held frame.
    frame(&mut ctx, &[Event::make_mouse_move(p.x, p.y)], &mut |c| ui(c, &mut a, &mut b));
    frame(&mut ctx, &[Event::make_mouse_button(MouseButton::Left, true)], &mut |c| ui(c, &mut a, &mut b));
    assert_eq!((a, b), (100.0, 100.0));
    frame(&mut ctx, &[Event::make_mouse_move(p.x + 30.0, p.y)], &mut |c| ui(c, &mut a, &mut b));
    assert_eq!((a, b), (130.0, 70.0));
    frame(&mut ctx, &[Event::make_mouse_move(p.x + 200.0, p.y)], &mut |c| ui(c, &mut a, &mut b));
    assert_eq!(b, 40.0, "b stops at its minimum");
    assert!(a >= 130.0);
}

#[test]
fn image_and_image_button() {
    let mut ctx = new_ctx();
    let tex = TextureId(9);
    let mut pressed = false;
    let mut r = Rect::default();
    frame(&mut ctx, &[], &mut |c| {
        c.image_with(tex, Vec2::new(32.0, 16.0), Vec2::ZERO, Vec2::new(1.0, 1.0), Color::TRANSPARENT);
        assert_eq!(c.get_item_rect_size(), Vec2::new(32.0, 16.0));
        pressed |= c.image_button("img", tex, Vec2::new(20.0, 20.0));
        r = Rect::new(c.get_item_rect_min(), c.get_item_rect_max());
    });
    // The image's commands use its texture.
    let dd = ctx.draw_data();
    assert!(dd.draw_lists.iter().any(|l| l.commands().iter().any(|cmd| cmd.texture_id == tex && cmd.elem_count > 0)));
    drop(dd);
    let p = r.center();
    frame(&mut ctx, &[Event::make_mouse_move(p.x, p.y), Event::make_mouse_button(MouseButton::Left, true)], &mut |c| {
        c.image_with(tex, Vec2::new(32.0, 16.0), Vec2::ZERO, Vec2::new(1.0, 1.0), Color::TRANSPARENT);
        pressed |= c.image_button("img", tex, Vec2::new(20.0, 20.0));
    });
    frame(&mut ctx, &[Event::make_mouse_button(MouseButton::Left, false)], &mut |c| {
        c.image_with(tex, Vec2::new(32.0, 16.0), Vec2::ZERO, Vec2::new(1.0, 1.0), Color::TRANSPARENT);
        pressed |= c.image_button("img", tex, Vec2::new(20.0, 20.0));
    });
    assert!(pressed);
}

trait IntoRect {
    fn into_rect(self, max: Vec2) -> Rect;
}
impl IntoRect for Vec2 {
    fn into_rect(self, max: Vec2) -> Rect { Rect::new(self, max) }
}
