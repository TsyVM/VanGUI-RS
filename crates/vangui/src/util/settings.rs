//! Per-context settings store, INI-serialisable (port of
//! `include/vangui/util/vg_settings.h`; the C++ implementation lives at the
//! end of `src/widgets/vg_property_grid.vg`).
//!
//! Keys are at most 128 bytes and values at most 4096 bytes (longer values
//! are cut, at a character boundary in Rust). Newlines in values are stored
//! as `\n` so a value always fits one `key=value` line.

use std::collections::HashMap;

use crate::core::context::Context;
use crate::core::number_format::{sprintf, Arg, Scalar};

/// `VgSettingsState`.
#[derive(Default)]
pub(crate) struct SettingsState {
    values: HashMap<String, String>,
}

const MAX_KEY: usize = 128;
const MAX_VALUE: usize = 4096;

fn trim_ws(s: &str) -> &str { s.trim_matches([' ', '\t', '\r']) }

fn cut(s: &str, max: usize) -> &str {
    if s.len() <= max { return s; }
    let mut n = max;
    while !s.is_char_boundary(n) { n -= 1; }
    &s[..n]
}

fn encode_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        if c == '\n' {
            out += "\\n";
        } else if c == '\r' {
            continue;
        } else {
            out.push(c);
        }
    }
    out
}

fn decode_value(value: &str) -> String {
    let b = value.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 1 < b.len() && b[i + 1] == b'n' {
            out.push(b'\n');
            i += 1;
        } else {
            out.push(b[i]);
        }
        i += 1;
    }
    String::from_utf8(out).unwrap_or_default()
}

impl Context {
    fn settings_of(&mut self) -> &mut SettingsState { self.enh().modules.get::<SettingsState>("settings") }

    pub fn settings_set(&mut self, key: &str, value: &str) {
        if key.is_empty() || key.len() > MAX_KEY { return; }
        let v = encode_value(cut(value, MAX_VALUE));
        self.settings_of().values.insert(key.to_string(), v);
    }

    /// The value of `key`, or `default_value` when it is not set.
    ///
    /// Uses `default_value = ""`; [`settings_get_with`](Self::settings_get_with) takes every argument.
    pub fn settings_get(&mut self, key: &str) -> String { self.settings_get_with(key, "") }
    /// [`settings_get`](Self::settings_get) with every argument.
    ///
    /// The value of `key`, or `default_value` when it is not set.
    pub fn settings_get_with(&mut self, key: &str, default_value: &str) -> String {
        match self.settings_of().values.get(key) {
            Some(v) => decode_value(v),
            None => default_value.to_string(),
        }
    }

    pub fn settings_set_float(&mut self, key: &str, value: f32) { self.settings_set(key, &sprintf("%.9g", &[Arg::F(value as f64)])); }

    /// `settings_get_float` with the default arguments.
    ///
    /// Uses `default_value = 0.0`; [`settings_get_float_with`](Self::settings_get_float_with) takes every argument.
    pub fn settings_get_float(&mut self, key: &str) -> f32 { self.settings_get_float_with(key, 0.0) }
    /// [`settings_get_float`](Self::settings_get_float) with every argument.
    pub fn settings_get_float_with(&mut self, key: &str, default_value: f32) -> f32 {
        let text = self.settings_get(key);
        if text.is_empty() { return default_value; }
        <f32 as Scalar>::from_chars(&text).unwrap_or(default_value)
    }

    pub fn settings_set_int(&mut self, key: &str, value: i32) { self.settings_set(key, &sprintf("%d", &[Arg::I(value as i64)])); }

    /// `settings_get_int` with the default arguments.
    ///
    /// Uses `default_value = 0`; [`settings_get_int_with`](Self::settings_get_int_with) takes every argument.
    pub fn settings_get_int(&mut self, key: &str) -> i32 { self.settings_get_int_with(key, 0) }
    /// [`settings_get_int`](Self::settings_get_int) with every argument.
    pub fn settings_get_int_with(&mut self, key: &str, default_value: i32) -> i32 {
        let text = self.settings_get(key);
        if text.is_empty() { return default_value; }
        <i32 as Scalar>::from_chars(&text).unwrap_or(default_value)
    }

    pub fn settings_set_bool(&mut self, key: &str, value: bool) { self.settings_set(key, if value { "true" } else { "false" }); }

    /// `settings_get_bool` with the default arguments.
    ///
    /// Uses `default_value = false`; [`settings_get_bool_with`](Self::settings_get_bool_with) takes every argument.
    pub fn settings_get_bool(&mut self, key: &str) -> bool { self.settings_get_bool_with(key, false) }
    /// [`settings_get_bool`](Self::settings_get_bool) with every argument.
    pub fn settings_get_bool_with(&mut self, key: &str, default_value: bool) -> bool {
        let text = self.settings_get(key);
        if text == "true" || text == "1" { return true; }
        if text == "false" || text == "0" { return false; }
        default_value
    }

    pub fn settings_has(&mut self, key: &str) -> bool { self.settings_of().values.contains_key(key) }

    pub fn settings_erase(&mut self, key: &str) { self.settings_of().values.remove(key); }

    pub fn settings_clear(&mut self) { self.settings_of().values.clear(); }

    pub fn settings_count(&self) -> i32 {
        let Some(es) = self.enhancements.as_deref() else { return 0 };
        es.modules.try_get::<SettingsState>("settings").map_or(0, |s| s.values.len() as i32)
    }

    /// `key=value` lines, sorted by key.
    pub fn settings_to_string(&mut self) -> String {
        let s = self.settings_of();
        let mut keys: Vec<&String> = s.values.keys().collect();
        keys.sort();
        let mut out = String::new();
        for k in keys {
            out += k;
            out.push('=');
            out += &s.values[k];
            out.push('\n');
        }
        out
    }

    /// Replaces the store with `key=value` lines; bounded parsing, malformed
    /// lines and lines starting with '#' or ';' are ignored.
    pub fn settings_from_string(&mut self, data: &str) -> bool {
        let s = self.settings_of();
        s.values.clear();
        for raw in data.split('\n') {
            let line = trim_ws(raw);
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') { continue; }
            let Some(eq) = line.find('=') else { continue };
            if eq == 0 || eq > MAX_KEY { continue; } // bounded
            let key = trim_ws(&line[..eq]);
            let value = trim_ws(&line[eq + 1..]);
            if key.is_empty() { continue; }
            s.values.insert(key.to_string(), cut(value, MAX_VALUE).to_string());
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use crate::core::context::Context;

    #[test]
    fn settings_round_trip() {
        let mut ctx = Context::new();
        assert_eq!(ctx.settings_count(), 0);
        ctx.settings_set_float("volume", 0.1);
        ctx.settings_set_int("size", -42);
        ctx.settings_set_bool("vsync", true);
        ctx.settings_set("motd", "two\nlines");
        assert_eq!(ctx.settings_get("volume"), "0.100000001");
        assert_eq!(ctx.settings_get_float("volume"), 0.1);
        assert_eq!(ctx.settings_get_int("size"), -42);
        assert!(ctx.settings_get_bool("vsync"));
        let text = ctx.settings_to_string();
        assert_eq!(text, "motd=two\\nlines\nsize=-42\nvolume=0.100000001\nvsync=true\n");
        ctx.settings_clear();
        assert!(ctx.settings_from_string(&text));
        assert_eq!(ctx.settings_get("motd"), "two\nlines");
        assert_eq!(ctx.settings_count(), 4);
        assert!(ctx.settings_from_string("# c\n=bad\nx = 12abc\nf = 1e40\n"));
        assert_eq!(ctx.settings_get_int("x"), 12);
        assert_eq!(ctx.settings_get_float_with("f", 7.0), 7.0);
        ctx.settings_erase("x");
        assert!(!ctx.settings_has("x"));
    }
}
