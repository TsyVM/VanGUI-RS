//! File helpers (port of `include/vangui/core/vg_file.h`).
//!
//! The C++ header wraps `fopen` so UTF-8 paths work on Windows; Rust's
//! `std::fs` already does, so what remains is a bounded whole-file read used by
//! every loader of outside bytes (fonts, PNG, WAV, settings): a file larger
//! than the cap is refused before it is read into memory.

use std::io::Read;
use std::path::Path;

/// Why a capped read failed.
#[derive(Debug)]
pub enum ReadError {
    /// The file could not be opened or read.
    Io(std::io::Error),
    /// The file is larger than the cap.
    TooLarge,
}

impl core::fmt::Display for ReadError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            ReadError::Io(e) => write!(f, "{e}"),
            ReadError::TooLarge => f.write_str("file too large"),
        }
    }
}

impl std::error::Error for ReadError {}

/// Reads a whole file, refusing files over `cap` bytes.
pub fn read_file_capped(path: &Path, cap: usize) -> Result<Vec<u8>, ReadError> {
    let file = std::fs::File::open(path).map_err(ReadError::Io)?;
    if let Ok(meta) = file.metadata() {
        if meta.len() > cap as u64 { return Err(ReadError::TooLarge); }
    }
    let mut out = Vec::new();
    // take(cap + 1) bounds the read even when the size changed after metadata().
    file.take(cap as u64 + 1).read_to_end(&mut out).map_err(ReadError::Io)?;
    if out.len() > cap { return Err(ReadError::TooLarge); }
    Ok(out)
}

/// Writes bytes to a file, replacing it.
pub fn write_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> { std::fs::write(path, bytes) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capped_read() {
        let dir = std::env::temp_dir().join(format!("vangui_file_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("f.bin");
        write_file(&p, &[1, 2, 3, 4]).unwrap();
        assert_eq!(read_file_capped(&p, 4).unwrap(), vec![1, 2, 3, 4]);
        assert!(matches!(read_file_capped(&p, 3), Err(ReadError::TooLarge)));
        assert!(matches!(read_file_capped(&dir.join("missing"), 3), Err(ReadError::Io(_))));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
