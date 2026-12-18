//! Runs `examples/headless_demo.rs` end to end (the C++ build registers
//! `vangui_headless_demo` with CTest): every scripted interaction must pass its
//! check and all eight screenshots must be written.

#[path = "../examples/headless_demo.rs"]
mod demo;

#[test]
fn headless_demo_script_passes() {
    let out = std::env::temp_dir().join(format!("vangui_headless_demo_{}", std::process::id()));
    let ok = demo::run(&out);
    let shots = std::fs::read_dir(&out).map(|d| d.filter_map(|e| e.ok()).filter(|e| e.path().extension().is_some_and(|x| x == "png")).count());
    let _ = std::fs::remove_dir_all(&out);
    assert!(ok, "a headless demo check failed (see the output above)");
    assert_eq!(shots.unwrap_or(0), 8);
}
