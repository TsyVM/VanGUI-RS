//! The 1.x utility kit (port of `include/vangui/van_kit.h`).
//!
//! In 1.x `van_kit.h` was a generated amalgam of the header-only utilities:
//! typed signals, undo stacks, the settings object, theme generation and the
//! reflection editor. In 2.0 they are ordinary modules; this one gathers them
//! under one path and adds the one function the header defines.
//!
//! | 1.x                          | Rust                                             |
//! |------------------------------|--------------------------------------------------|
//! | `VanSignal` / `VanConnection`| [`Signal`] / [`Connection`]                      |
//! | `VanUndoStack<T>`            | [`UndoStack`]                                    |
//! | `VanCommandStack`            | [`CommandStack`]                                 |
//! | `VanSettings`                | [`Settings`]                                     |
//! | `GenerateTheme(accent, dark)`| [`generate_theme`] = [`theme_generate_tokens`]   |
//! | `van::Reflector` / `Inspect` | [`Reflector`] / [`Context::inspect`](crate::Context::inspect) |
//! | `VAN_REFLECT_BEGIN ...`      | [`vg_reflect!`](crate::vg_reflect)               |

use crate::core::types::Color;

pub use crate::style::engine::{theme_generate_tokens, ThemeTokenSet};
pub use crate::util::objects::{CommandStack, Connection, Describe, Reflector, Settings, Signal, UndoStack};

/// 1.x `GenerateTheme()`: a token set from one accent colour (C++ default: dark).
pub fn generate_theme(accent: Color, dark: bool) -> ThemeTokenSet { theme_generate_tokens(accent, dark) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generate_theme_is_theme_generate_tokens() {
        let accent = Color::rgba(60, 130, 230, 255);
        assert_eq!(format!("{:?}", generate_theme(accent, true)), format!("{:?}", theme_generate_tokens(accent, true)));
        assert_eq!(format!("{:?}", generate_theme(accent, false)), format!("{:?}", theme_generate_tokens(accent, false)));
    }
}
