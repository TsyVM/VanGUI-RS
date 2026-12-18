//! Port of `tests/test_embedded_font.vg`: end-to-end check of
//! `vangui_binary_to_compressed`. The C++ build generates
//! `embedded_proggy_u8.inl` / `embedded_proggy_b85.inl` from
//! misc/fonts/ProggyTiny.ttf; here the generated Rust files are kept in
//! `tests/embedded/` (compiled in with `include!`), and the test checks they
//! are still exactly what the tool writes, then loads both into a font atlas.
//!
//! Regenerate (from the workspace root):
//! `cargo run -p vangui --bin vangui_binary_to_compressed -- -o crates/vangui/tests/embedded/proggy_u8.rs misc/fonts/ProggyTiny.ttf ProggyU8`
//! and the same with `-base85 ... proggy_b85.rs ... ProggyB85`.

use std::path::Path;
use std::process::Command;

use vangui::text::compress::{base85_decode, font_decompress};
use vangui::text::font::FontAtlas;

include!("embedded/proggy_u8.rs");
include!("embedded/proggy_b85.rs");

fn root() -> &'static Path { Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")) }

#[test]
fn generated_fonts_load_into_an_atlas() {
    let mut atlas = FontAtlas::new();
    let a = atlas.add_font_from_memory_compressed(&ProggyU8_compressed_data, 13.0, None);
    let b = atlas.add_font_from_memory_compressed_base85(ProggyB85_compressed_data_base85, 13.0, None);
    assert!(a.is_ok() && b.is_ok(), "{a:?} {b:?}");
    assert!(atlas.build().is_ok());
    assert!(atlas.font_count() >= 2);

    // Rust: both encodings give back the font file byte for byte.
    let ttf = std::fs::read(root().join("misc/fonts/ProggyTiny.ttf")).unwrap();
    assert_eq!(ProggyU8_compressed_size, ProggyU8_compressed_data.len());
    assert_eq!(font_decompress(&ProggyU8_compressed_data).unwrap(), ttf);
    assert_eq!(font_decompress(&base85_decode(ProggyB85_compressed_data_base85).unwrap()).unwrap(), ttf);
}

#[test]
fn generated_files_match_the_tool() {
    let tool = env!("CARGO_BIN_EXE_vangui_binary_to_compressed");
    for (args, file) in [(&["misc/fonts/ProggyTiny.ttf", "ProggyU8"][..], "proggy_u8.rs"),
                         (&["-base85", "misc/fonts/ProggyTiny.ttf", "ProggyB85"][..], "proggy_b85.rs")]
    {
        let out = Command::new(tool).args(args).current_dir(root()).output().expect("run the tool");
        assert!(out.status.success());
        let kept = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/embedded").join(file)).unwrap();
        // Git may check text files out with CRLF line ends.
        let kept: Vec<u8> = kept.into_iter().filter(|&c| c != b'\r').collect();
        assert!(out.stdout == kept, "tests/embedded/{file} is stale: regenerate it (see this file's header)");
    }
    // Errors: no arguments prints the syntax and succeeds; a bad flag, a bad
    // symbol or a missing file fail.
    assert!(Command::new(tool).output().unwrap().status.success());
    assert!(!Command::new(tool).args(["-zz", "a", "b"]).output().unwrap().status.success());
    assert!(!Command::new(tool).args(["x.ttf", "9bad"]).output().unwrap().status.success());
    assert!(!Command::new(tool).args(["does/not/exist.ttf", "Sym"]).output().unwrap().status.success());
}
