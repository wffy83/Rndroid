// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Core IdentityHashMap selected MAIN Object-key/Boolean-value operations.
//! Keys compare original allocation identity, never virtual equals/hashCode,
//! a Rust vtable, or a newly allocated API loan/wrapper's address.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{cell::RefCell, rc::{Rc, Weak}};
/// Canonical MAIN map references and the original constructor API.
pub mod sdk_owner;
/// Original nullable object key and its constructor-issued identity hash/code.
pub struct Key {
    /// Same actual object; None represents the original null key.
    pub object: Option<Reference>,
    /// Actual owner-issued identityHashCode, not a temporary wrapper address.
    pub identity_hash: i32,
    /// Optional actual key data owner, independent of identity/hash. Drop the
    /// key Reference before this held source; never maintain a second key map.
    pub source: Option<Reference>,
}
impl Key {
    fn same(&self, other: &Self) -> bool { match (&self.object, &other.object) {
        (None, None) => true, (Some(left), Some(right)) => left.as_ptr() == right.as_ptr(), _ => false,
    } }
    fn hash(&self) -> i32 { if self.object.is_none() { &NULL_KEY as *const u8 as usize as i32 } else { self.identity_hash } }
}
static NULL_KEY: u8 = 0;
struct Entry { key: Key, value: Option<Reference> }
struct State { table: Vec<Option<Entry>>, size: i32, mod_count: i32 }
/// Same original table, size/modCount and cached keySet fields on MAIN.
pub struct IdentityHashMap { state: RefCell<State>, key_set: RefCell<Option<Rc<KeySet>>> }
/// Original keySet view backed by the same map, not a copied set.
pub struct KeySet { _map: Weak<IdentityHashMap> }
fn empty(capacity: usize) -> Result<Vec<Option<Entry>>, CallbackFailure> {
    let mut table = Vec::new(); table.try_reserve_exact(capacity).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    table.resize_with(capacity, || None); Ok(table)
}
// Original alternating key/value Object[] is represented by paired slots;
// original even-index probing is preserved exactly after division by two.
fn hash(hash: i32, capacity: usize) -> usize {
    ((hash.wrapping_shl(1).wrapping_sub(hash.wrapping_shl(8)) as u32 as usize) & (capacity * 2 - 1)) / 2
}
fn next(index: usize, length: usize) -> usize { if index + 1 < length { index + 1 } else { 0 } }
impl IdentityHashMap {
    /// Original default constructor and initial identity-probing table.
    pub fn new() -> Result<Rc<Self>, CallbackFailure> { Ok(Rc::new(Self { state: RefCell::new(State {
        table: empty(32)?, size: 0, mod_count: 0 }), key_set: RefCell::new(None) })) }
    /// Same current mapping count.
    pub fn size(&self) -> i32 { self.state.borrow().size }
    /// Original identity-only key probe, without virtual equals/hashCode calls.
    pub fn contains_key(&self, key: &Key) -> bool {
        let state = self.state.borrow(); let length = state.table.len(); let mut index = hash(key.hash(), length);
        loop { match &state.table[index] {
            None => return false, Some(entry) if key.same(&entry.key) => return true,
            _ => index = next(index, length),
        } }
    }
    /// Returns or creates this map's one cached backed keySet view.
    pub fn key_set(this: &Rc<Self>) -> Rc<KeySet> {
        let existing = this.key_set.borrow().clone(); if let Some(existing) = existing { return existing; }
        let value = Rc::new(KeySet { _map: Rc::downgrade(this) }); *this.key_set.borrow_mut() = Some(value.clone()); value
    }
    /// Original identity-key insertion/replacement and growth failure prefix.
    pub fn put(&self, key: Key, value: Option<Reference>) -> Result<Option<Reference>, CallbackFailure> {
        loop {
            let mut state = self.state.borrow_mut(); let length = state.table.len();
            let mut index = hash(key.hash(), length);
            while let Some(entry) = &mut state.table[index] {
                if key.same(&entry.key) { return Ok(std::mem::replace(&mut entry.value, value)); }
                index = next(index, length);
            }
            let size = state.size.wrapping_add(1);
            if size.wrapping_add(size.wrapping_shl(1)) > (length * 2) as i32 {
                // Original resize(len) allocates before modCount/key/value
                // stores. OOME leaves the original state/prefix unchanged.
                if length == 1 << 29 {
                    if state.size == (1 << 29) - 1 { return Err(native_throwable_sdk::illegal_state_message(Some(
                        &"Capacity exhausted.".to_utf16_vec()))); }
                } else {
                    let mut table = empty(length * 2)?;
                    for old in &mut state.table {
                        if let Some(entry) = old.take() {
                            let mut index = hash(entry.key.hash(), table.len());
                            while table[index].is_some() { index = next(index, table.len()); }
                            table[index] = Some(entry);
                        }
                    }
                    state.table = table; drop(state); continue;
                }
            }
            state.mod_count = state.mod_count.wrapping_add(1);
            state.table[index] = Some(Entry { key, value }); state.size = size; return Ok(None);
        }
    }
    /// Removes the first same-identity entry and repairs its original probe chain.
    pub fn remove(&self, key: &Key) -> Option<Reference> {
        let (old_key, old_value) = {
            let mut state = self.state.borrow_mut(); let length = state.table.len(); let mut index = hash(key.hash(), length);
            loop { match &state.table[index] {
                None => return None, Some(entry) if key.same(&entry.key) => break, _ => index = next(index, length),
            } }
            state.mod_count = state.mod_count.wrapping_add(1); state.size -= 1;
            let entry = state.table[index].take().expect("found original occupied key");
            let mut deleted = index; let mut index = next(deleted, length);
            while let Some(entry) = &state.table[index] {
                let original = hash(entry.key.hash(), length);
                if (index < original && (original <= deleted || deleted <= index)) || (original <= deleted && deleted <= index) {
                    state.table[deleted] = state.table[index].take(); deleted = index;
                }
                index = next(index, length);
            }
            (entry.key, entry.value)
        };
        // Original key/capability release RETURN is outside Native storage.
        drop(old_key); old_value
    }
}
