//! Port of `tests/test_public_api.vg`: the public API compile check. The C++
//! file is built (not run) with `-Wall -Wextra -Wpedantic -Wconversion
//! -Werror` to prove the public headers are warning-free for users and that
//! the one-liner layer composes the way the docs claim. Here every warning is
//! an error too (`#![deny(warnings)]`), and the two functions also run one
//! frame each.

#![deny(warnings)]

use vangui::{Context, Vec2, SliderFlags};

struct Settings {
    vsync: bool,
    gamma: f32,
    quality: i32,
    name: String,
}

impl Default for Settings {
    fn default() -> Self { Settings { vsync: true, gamma: 2.2, quality: 1, name: "VanGUI".into() } }
}

fn one_liners(ctx: &mut Context, s: &mut Settings) {
    let mut reset = false;
    ctx.window("Settings", |ctx| {
        ctx.checkbox("VSync", &mut s.vsync);
        ctx.slider("Gamma", &mut s.gamma, 1.0, 3.0);
        ctx.input_value("Name", &mut s.name);
        const QUALITIES: [&str; 3] = ["Low", "Medium", "High"];
        ctx.combo_range("Quality", &mut s.quality, &QUALITIES);
        ctx.button_then("Reset", || reset = true);
        let gamma = s.gamma;
        ctx.tree("Advanced", |ctx| ctx.text_fmt(format_args!("gamma = {gamma:.2}")));
    });
    if reset {
        *s = Settings::default();
    }
    {
        let mut w = ctx.scoped_window("Raw");
        if w.is_open() {
            w.text("RAII scope");
        }
    }
    let _id = ctx.scoped_id(&42i32);
}

fn classic(ctx: &mut Context, s: &mut Settings) {
    if ctx.begin("Classic") {
        if ctx.button("Save") {
            s.name.push('*');
        }
        let _ = ctx.slider_float_with("Gamma", &mut s.gamma, 1.0, 3.0, "%.2f", SliderFlags::NONE);
        ctx.same_line();
        ctx.text(&s.name);
    }
    ctx.end();
}

#[test]
fn one_liners_and_classic_api_compose() {
    let mut ctx = Context::new();
    ctx.set_display_size(Vec2::new(800.0, 600.0));
    let mut s = Settings::default();
    for _ in 0..2 {
        let dd = ctx.frame( |ctx| {
            one_liners(ctx, &mut s);
            classic(ctx, &mut s);
        });
        assert!(dd.total_vtx_count > 0);
    }
    assert_eq!(s.name, "VanGUI");
    assert!(s.vsync && s.quality == 1);
}
