//! Key-value state storage (port of `src/core/vg_state_storage.vg` and
//! `VgStateStorage`).
//!
//! Widget state that must survive across frames (tree open flags, column
//! widths, ...) is kept per context, keyed by [`Id`]. The C++ `void*` slot is
//! a `usize` here (an application value; the library never dereferences it).

use std::collections::HashMap;

use crate::core::types::Id;

/// Per-context key-value storage.
#[derive(Clone, Debug, Default)]
pub struct StateStorage {
    pub ints: HashMap<u64, i32>,
    pub floats: HashMap<u64, f32>,
    pub bools: HashMap<u64, bool>,
    pub ptrs: HashMap<u64, usize>,
}

impl StateStorage {
    pub fn get_int(&self, key: Id, default_val: i32) -> i32 { self.ints.get(&key.0).copied().unwrap_or(default_val) }
    pub fn set_int(&mut self, key: Id, val: i32) { self.ints.insert(key.0, val); }
    pub fn get_float(&self, key: Id, default_val: f32) -> f32 { self.floats.get(&key.0).copied().unwrap_or(default_val) }
    pub fn set_float(&mut self, key: Id, val: f32) { self.floats.insert(key.0, val); }
    pub fn get_bool(&self, key: Id, default_val: bool) -> bool { self.bools.get(&key.0).copied().unwrap_or(default_val) }
    pub fn set_bool(&mut self, key: Id, val: bool) { self.bools.insert(key.0, val); }
    /// True when a bool is stored under `key`.
    pub fn has_bool(&self, key: Id) -> bool { self.bools.contains_key(&key.0) }
    pub fn get_ptr(&self, key: Id) -> usize { self.ptrs.get(&key.0).copied().unwrap_or(0) }
    pub fn set_ptr(&mut self, key: Id, val: usize) { self.ptrs.insert(key.0, val); }
    /// Reference to an int, inserting `default_val` when missing.
    pub fn get_int_ref(&mut self, key: Id, default_val: i32) -> &mut i32 { self.ints.entry(key.0).or_insert(default_val) }
    pub fn get_bool_ref(&mut self, key: Id, default_val: bool) -> &mut bool { self.bools.entry(key.0).or_insert(default_val) }
    pub fn get_float_ref(&mut self, key: Id, default_val: f32) -> &mut f32 { self.floats.entry(key.0).or_insert(default_val) }
    pub fn get_ptr_ref(&mut self, key: Id, default_val: usize) -> &mut usize { self.ptrs.entry(key.0).or_insert(default_val) }
    /// Sets every stored int.
    pub fn set_all_int(&mut self, val: i32) { for v in self.ints.values_mut() { *v = val; } }
    pub fn clear(&mut self) {
        self.ints.clear();
        self.floats.clear();
        self.bools.clear();
        self.ptrs.clear();
    }
    /// Hashed storage: nothing to sort (1.x compatibility).
    pub fn build_sort_by_key(&mut self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_round_trip() {
        let mut s = StateStorage::default();
        assert_eq!(s.get_int(Id(1), 7), 7);
        s.set_int(Id(1), 3);
        *s.get_int_ref(Id(2), 5) += 1;
        assert_eq!((s.get_int(Id(1), 0), s.get_int(Id(2), 0)), (3, 6));
        s.set_all_int(9);
        assert_eq!(s.get_int(Id(1), 0), 9);
        s.set_bool(Id(3), true);
        assert!(s.get_bool(Id(3), false));
        s.clear();
        assert!(!s.get_bool(Id(3), false));
    }
}
