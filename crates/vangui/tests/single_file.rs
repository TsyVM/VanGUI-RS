//! Port of `tests/test_single_file.vg`. The C++ test compiles the whole
//! library through the single-header amalgamation (`misc/single_file`) to keep
//! the unity build free of cross-file name clashes. A Rust crate is always one
//! compilation unit, so the amalgamation has no Rust counterpart; what is left to check is the program the C++ test runs, through
//! nothing but the crate root.

#[test]
fn whole_library_through_the_crate_root() {
    let mut ctx = vangui::Context::new();
    ctx.set_display_size(vangui::Vec2::new(320.0, 240.0));
    ctx.new_frame();
    if ctx.begin("Single file") {
        ctx.text("unity build");
    }
    ctx.end();
    ctx.render();
    assert!(ctx.draw_data().total_vtx_count > 0);
}
