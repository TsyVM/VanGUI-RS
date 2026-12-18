//! Port of `tests/test_module.vg`: consumes VanGUI the way the C++20 module
//! (`import vangui;`, `src/vangui.cppm`) is consumed: the Rust crate is the
//! module. Nested namespaces, the 1.x ports and the comparison operators must
//! come through it.

use vangui::style::presets::{get_theme_name, ThemeId};
use vangui::util::objects::stagger_delay;
use vangui::app::app_objects::parse_shortcut;
use vangui::{Color, Context, Vec2};

#[test]
fn the_crate_is_the_module() {
    let mut ctx = Context::new();
    ctx.set_display_size(Vec2::new(320.0, 240.0));
    ctx.new_frame();
    if ctx.begin("Module") {
        ctx.text("imported");
        let _ = ctx.button("ok");
    }
    ctx.end();
    let (a, b) = (Vec2::new(1.0, 2.0), Vec2::new(3.0, 4.0));
    let c = a * 2.0;
    ctx.render();
    // C++ vg::anim::stagger_delay(2) uses the default step 0.03 / max 0.35.
    let nested = stagger_delay(2, 0.03, 0.35) > 0.0 && ctx.actions_count() == 0;
    let ports = parse_shortcut("Ctrl+S").valid() && get_theme_name(ThemeId::Nord).starts_with('n');
    let ordered = a < b && b >= a && a != b && Color::rgb(1, 2, 3) == Color::rgb(1, 2, 3);
    assert!(ctx.draw_data().total_vtx_count > 0 && c.x == 2.0 && (b.x - a.x) == 2.0 && nested && ports && ordered);
}
