//! The C++ unit-test suite (`tests/*.vg` of VanGUI 2.0) ported case by case.
//!
//! Each C++ file is one module here and each `VG_TEST(name)` one `#[test] fn
//! name`, in the same order, with the same checks (`VG_CHECK` → `assert!`,
//! `VG_CHECK_EQ` → `assert_eq!`, `VG_CHECK_NEAR` → [`common::near`]). The
//! tests live inside the crate because many are white-box (they read context
//! internals, as the C++ ones do through `vg_internal.vg.h`). The few that
//! need the software renderer or the image tools are in
//! `crates/vangui/tests/cpp_suite.rs`.
//!
//! Where the C++ API takes a callback capturing locals by reference, the Rust
//! tests share state through `Cell` / `RefCell` so the checks between frames
//! can read it.

mod common;
mod flags;
mod hardening;
mod modules;
mod parity;
mod ports_1x;
mod ports_1x_b;
mod suite_1x;
mod vangui;
