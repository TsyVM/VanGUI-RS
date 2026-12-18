//! binary_to_compressed: embed a font (or any file) in source code (port of
//! `misc/fonts/binary_to_compressed.vg`, built on the library's own
//! [`vangui::text::compress::font_compress`] / `base85_encode`).
//!
//! ```text
//! vangui_binary_to_compressed [-u8|-u32|-base85] [-nocompress] [-nostatic] [-o out.rs] <file> <symbol>
//! ```
//!
//! Encodings: `-u8` (default), `-u32` (little-endian words), `-base85`
//! (decoded at load). Load the result with:
//!
//! ```ignore
//! include!("out.rs");
//! atlas.add_font_from_memory_compressed(&symbol_compressed_data, 16.0, None);              // -u8
//! atlas.add_font_from_memory_compressed_base85(symbol_compressed_data_base85, 16.0, None); // -base85
//! ```
//!
//! With `-nocompress` the array is the raw file (`add_font_from_memory` / your
//! own use).
//!
//! C++ → Rust: the output is Rust source (`static` items named exactly like the
//! C++ tool's symbols: `<symbol>_compressed_size`, `<symbol>_compressed_data`,
//! `<symbol>_compressed_data_base85`); C++ `static` (file-private) is a private
//! Rust `static`, `-nostatic` makes them `pub`. The base85 alphabet has no `"`
//! or `\`, so the text needs no escaping; long lines continue with `\`.

use std::io::{Read, Write};
use std::process::ExitCode;

use vangui::text::compress::{base85_encode, font_compress};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Enc {
    U8,
    U32,
    Base85,
}

fn valid_symbol(s: &str) -> bool {
    let b = s.as_bytes();
    if b.is_empty() || b[0].is_ascii_digit() {
        return false;
    }
    b.iter().all(|&c| c.is_ascii_alphanumeric() || c == b'_')
}

fn read_file(path: &str) -> Option<Vec<u8>> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut out = Vec::new();
    let mut buf = vec![0u8; 65536];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            return Some(out);
        }
        if out.len() + n > (1usize << 30) {
            return None; // 1 GiB is plenty
        }
        out.extend_from_slice(&buf[..n]);
    }
}

/// The generated source (what the tool writes).
fn generate(path: &str, symbol: &str, data: &[u8], enc: Enc, compress: bool, use_static: bool) -> String {
    use std::fmt::Write as _;
    let payload = if compress { font_compress(data) } else { data.to_vec() };
    let vis = if use_static { "" } else { "pub " };
    let kind = if compress { "compressed_" } else { "" };
    let mut out = String::new();
    let _ = writeln!(out, "// File: '{path}' ({} bytes)", data.len());
    let _ = writeln!(out, "// Exported using vangui_binary_to_compressed (VanGUI-RS {})", vangui::VERSION_STR);
    match enc {
        Enc::Base85 => {
            let text = base85_encode(&payload);
            let _ = writeln!(out, "#[allow(non_upper_case_globals)]");
            let _ = write!(out, "{vis}static {symbol}_{kind}data_base85: &str =\n    \"");
            for (i, c) in text.chars().enumerate() {
                out.push(c);
                if i % 120 == 119 && i + 1 < text.len() {
                    out.push_str("\\\n    "); // a string continuation: the newline and indent are not part of the text
                }
            }
            out.push_str("\";\n");
        }
        Enc::U8 => {
            let _ = writeln!(out, "#[allow(non_upper_case_globals)]");
            let _ = writeln!(out, "{vis}static {symbol}_{kind}size: usize = {};", payload.len());
            let _ = writeln!(out, "#[allow(non_upper_case_globals)]");
            let _ = write!(out, "{vis}static {symbol}_{kind}data: [u8; {}] = [", payload.len());
            for (i, b) in payload.iter().enumerate() {
                if i % 32 == 0 {
                    out.push_str("\n    ");
                }
                let _ = write!(out, "{b},");
            }
            out.push_str("\n];\n");
        }
        Enc::U32 => {
            let mut padded = payload.clone();
            padded.resize((padded.len() + 3) & !3, 0);
            let _ = writeln!(out, "// Little-endian words; the first {symbol}_{kind}size bytes of their little-endian bytes are the data.");
            let _ = writeln!(out, "#[allow(non_upper_case_globals)]");
            let _ = writeln!(out, "{vis}static {symbol}_{kind}size: usize = {};", payload.len());
            let _ = writeln!(out, "#[allow(non_upper_case_globals)]");
            let _ = write!(out, "{vis}static {symbol}_{kind}data: [u32; {}] = [", padded.len() / 4);
            for (i, w) in padded.chunks(4).enumerate() {
                if i % 12 == 0 {
                    out.push_str("\n    ");
                }
                let v = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
                let _ = write!(out, "0x{v:08x}, ");
            }
            out.push_str("\n];\n");
        }
    }
    out
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().collect();
    let argc = argv.len();
    let (mut enc, mut compress, mut use_static) = (Enc::U8, true, true);
    let mut out_path: Option<String> = None;
    let mut argn = 1;
    while argn + 2 < argc && argv[argn].starts_with('-') {
        let a = argv[argn].as_str();
        argn += 1;
        match a {
            "-u8" => enc = Enc::U8,
            "-u32" => enc = Enc::U32,
            "-base85" => enc = Enc::Base85,
            "-nocompress" => compress = false,
            "-nostatic" => use_static = false,
            "-o" if argn + 2 < argc => {
                out_path = Some(argv[argn].clone());
                argn += 1;
            }
            _ => {
                eprintln!("Unknown argument: '{a}'");
                return ExitCode::from(1);
            }
        }
    }
    if argc - argn != 2 {
        let name = argv.first().map_or("vangui_binary_to_compressed", |s| s.as_str());
        println!("Syntax: {name} [-u8|-u32|-base85] [-nocompress] [-nostatic] [-o out.rs] <inputfile> <symbolname>");
        return ExitCode::from(if argc == 1 { 0 } else { 1 });
    }
    let (path, symbol) = (argv[argn].as_str(), argv[argn + 1].as_str());
    if !valid_symbol(symbol) {
        eprintln!("Symbol name must be an identifier: '{symbol}'");
        return ExitCode::from(1);
    }
    let Some(data) = read_file(path) else {
        eprintln!("Error opening or reading file: '{path}'");
        return ExitCode::from(1);
    };
    let text = generate(path, symbol, &data, enc, compress, use_static);
    let ok = match &out_path {
        Some(p) => std::fs::write(p, text.as_bytes()).map_err(|_| eprintln!("Cannot write '{p}'")).is_ok(),
        None => {
            let mut so = std::io::stdout().lock();
            so.write_all(text.as_bytes()).and_then(|_| so.flush()).is_ok()
        }
    };
    ExitCode::from(if ok { 0 } else { 1 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbols_and_encodings() {
        assert!(valid_symbol("Proggy_1") && !valid_symbol("1abc") && !valid_symbol("a-b") && !valid_symbol(""));
        let data: Vec<u8> = (0..40u8).collect();
        let u8s = generate("x.bin", "X", &data, Enc::U8, false, true);
        assert!(u8s.contains("static X_size: usize = 40;") && u8s.contains("static X_data: [u8; 40] = [\n    0,1,2,"));
        let u32s = generate("x.bin", "X", &data[..5], Enc::U32, false, false);
        assert!(u32s.contains("pub static X_data: [u32; 2] = [\n    0x03020100, 0x00000004, \n];"));
        let b85 = generate("x.bin", "X", &data, Enc::Base85, true, true);
        assert!(b85.contains("static X_compressed_data_base85: &str =\n    \""));
    }
}
