// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! HashSet's original default Object identity profile, backed by the same Core HashMap.
use native_application_abi::Reference;
use crate::native_integer_hash_map::{HashMap, Key};
use std::cmp::Ordering;

#[derive(Clone)]
struct Element { object: Reference, identity: u64, hash: i32 }
impl PartialEq for Element { fn eq(&self, other: &Self) -> bool { self.identity == other.identity } }
impl Eq for Element {}
impl Key for Element {
    fn class_hash(&self) -> i32 { self.hash }
    fn compare(&self, other: &Self) -> Ordering {
        if self.identity == other.identity { Ordering::Equal }
        // Original non-Comparable tieBreakOrder for this SAME final class:
        // equal identity hashes choose the <= branch, not a wrapper address.
        else if (self.hash as u32) <= (other.hash as u32) { Ordering::Less }
        else { Ordering::Greater }
    }
    fn comparable_order(&self,_:&Self)->Option<Ordering>{None}
}
/// Original HashSet of same-class permanent Frame objects with Object.equals/hashCode.
/// No APP callback/code/source profile is admitted through this ordinary Rust projection.
pub struct ResidentIdentitySet { map: HashMap<Element, ()> }
impl Default for ResidentIdentitySet { fn default() -> Self { Self::new() } }
impl ResidentIdentitySet {
    /// Original HashSet() constructs one initially unallocated HashMap.
    pub fn new() -> Self {
        // Original HashSet class initialization's single PRESENT, shared with
        // its existing object family, not another sentinel allocation.
        drop(super::main_object::present_reference());
        // The private PRESENT value folds to unit, with no foreign retain.
        Self { map: unsafe { HashMap::new() } }
    }
    /// Original add delegates the same canonical object to HashMap.put/PRESENT.
    /// # Safety
    /// Object operations are permanently resident; identity/hash were issued once by
    /// its actual constructor. All elements have the same final non-Comparable class.
    pub unsafe fn add(&mut self, object: &Reference, identity: u64, hash: i32)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        let old = self.map.put(Element { object: object.clone(), identity, hash }, ())?;
        Ok(old.is_none())
    }
    /// Same objects in the original table/bin order, not encounter-order deduplication.
    pub fn retained_values(&self) -> Result<Vec<Reference>, native_handler_runtime::CallbackFailure> {
        self.map.keys_to_array(|element|element.object.clone())
            .map_err(|_|native_throwable_sdk::out_of_memory_failure())
    }
}
