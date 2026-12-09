// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/ArraySet.java
//   Copyright (C) 2013 The Android Open Source Project

//! Complete android.util.ArraySet owner: shared physical arrays, class caches,
//! ordering, callbacks and errors. Concrete window Rect/List projections live
//! at their display-window callback owner and reuse this same Set algorithm.

#[cfg(not(native_framework_libcore))]
extern crate self as native_array_set;

use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{
    ffi::c_void,
    sync::{Arc, Mutex, MutexGuard},
};
mod core;
mod storage;
pub use crate::native_array_set::core::{ArraySet, CollectionRef};
/// Same process UtilConfig policy, shared by the original util-array owners.
pub use crate::native_util_config as util_config;
mod objects;
mod utf16_copy;
/// Original ArraySet's finite permanent Framework object facet, not an APP SDK.
pub use objects::{ResidentObjects, ResidentValue};

// Original ArraySet(Collection<String>) API body remains in this same owner.
pub mod empty;
pub mod nullable_string;
mod string_collection_api;

fn int_hash(value: &i32) -> Result<i32, CallbackFailure> {
    Ok(*value)
}
fn int_equals(a: &i32, b: Option<&i32>) -> Result<bool, CallbackFailure> {
    Ok(b == Some(a))
}
fn text_hash(value: &String) -> Result<i32, CallbackFailure> {
    Ok(value
        .encode_utf16()
        .fold(0_i32, |h, v| h.wrapping_mul(31).wrapping_add(i32::from(v))))
}
fn text_equals(a: &String, b: Option<&String>) -> Result<bool, CallbackFailure> {
    Ok(b == Some(a))
}
fn units_hash(value: &Vec<u16>) -> Result<i32, CallbackFailure> {
    Ok(value
        .iter()
        .fold(0_i32, |h, v| h.wrapping_mul(31).wrapping_add(i32::from(*v))))
}
fn units_equals(a: &Vec<u16>, b: Option<&Vec<u16>>) -> Result<bool, CallbackFailure> {
    Ok(b == Some(a))
}
// Existing infallible, pure native-value facades retain their Rust allocation
// policy. Android/API and fallible consumers use try_* or the full ArraySet
// operations below, which propagate the actual original CallbackFailure.
fn native_value<T>(result: Result<T, CallbackFailure>) -> T {
    match result {
        Ok(value) => value,
        Err(error) => {
            if native_throwable_sdk::has_catch_membership(
                &error,
                native_throwable_sdk::CatchMembership::OutOfMemory,
            ) {
                std::alloc::handle_alloc_error(std::alloc::Layout::new::<usize>());
            }
            panic!("serialized pure value ArraySet invariant: {error}")
        }
    }
}
/// elements / member / same original nullable Integer Set storage / owner end.
pub struct IntegerSet {
    elements: ArraySet<i32>,
}
impl IntegerSet {
    /// Original empty constructor.
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            elements: ArraySet::new(int_hash, int_equals),
        })
    }
    /// Original size.
    pub fn size(&self) -> i32 {
        self.elements.size()
    }
    /// Original isEmpty.
    pub fn is_empty(&self) -> bool {
        self.elements.is_empty()
    }
    /// Original nullable Integer contains.
    pub fn contains(&self, value: Option<i32>) -> bool {
        native_value(
            self.elements
                .index_by(value.unwrap_or(0), |v| Ok(v.map(|v| **v) == value)),
        ) >= 0
    }
    /// Original fallible add, preserving the first resident.
    pub fn try_add(&self, value: Option<i32>) -> Result<bool, CallbackFailure> {
        self.elements.add(value.map(Arc::new))
    }
    /// Pure native value facade with its existing infallible allocation policy.
    pub fn add(&self, value: Option<i32>) -> bool {
        native_value(self.try_add(value))
    }
    /// Original fallible removal.
    pub fn try_remove(&self, value: Option<i32>) -> Result<bool, CallbackFailure> {
        self.elements.remove(value.map(Arc::new).as_ref())
    }
    /// Original serialized native value removal.
    pub fn remove(&self, value: Option<i32>) -> bool {
        native_value(self.try_remove(value))
    }
    /// Original clear.
    pub fn clear(&self) {
        native_value(self.elements.clear())
    }
    /// Original occupied valueAt loan; actual unboxing belongs to the consumer.
    /// # Safety
    /// The original UI owner serializes this same Set and supplies a valid index.
    pub unsafe fn value_at(&self, index: i32) -> Option<i32> {
        native_value(self.elements.value_at_unchecked(index)).map(|v| *v)
    }
}
/// elements / member / original String Set and same immutable members / owner end.
pub struct StringSet {
    elements: ArraySet<String>,
}
impl Default for StringSet {
    fn default() -> Self {
        Self::new()
    }
}
impl Clone for StringSet {
    fn clone(&self) -> Self {
        native_value(self.try_copy())
    }
}
impl StringSet {
    /// Original empty constructor.
    pub fn new() -> Self {
        Self {
            elements: ArraySet::new(text_hash, text_equals),
        }
    }
    /// Original copy constructor; keeps the same String handles, not new buffers.
    pub fn try_copy(&self) -> Result<Self, CallbackFailure> {
        Ok(Self {
            elements: ArraySet::copy_of(Some(&self.elements), text_hash, text_equals)?,
        })
    }
    /// Original current size.
    pub fn len(&self) -> usize {
        self.elements.size() as usize
    }
    /// Original isEmpty.
    pub fn is_empty(&self) -> bool {
        self.elements.is_empty()
    }
    /// Original fallible add.
    pub fn try_add(&mut self, value: String) -> Result<bool, CallbackFailure> {
        self.elements.add(Some(Arc::new(value)))
    }
    /// Existing pure native value API; Android fallible boundaries use try_add.
    pub fn add(&mut self, value: String) -> bool {
        native_value(self.try_add(value))
    }
    /// Same native collection spelling.
    pub fn insert(&mut self, value: String) -> bool {
        self.add(value)
    }
    /// Original value contains.
    pub fn contains(&self, value: &str) -> bool {
        let hash = value
            .encode_utf16()
            .fold(0_i32, |h, v| h.wrapping_mul(31).wrapping_add(i32::from(v)));
        native_value(
            self.elements
                .index_by(hash, |v| Ok(v.map_or(false, |v| v.as_str() == value))),
        ) >= 0
    }
    /// Original fallible remove.
    pub fn try_remove(&mut self, value: &str) -> Result<bool, CallbackFailure> {
        let hash = value
            .encode_utf16()
            .fold(0_i32, |h, v| h.wrapping_mul(31).wrapping_add(i32::from(v)));
        let index = self
            .elements
            .index_by(hash, |v| Ok(v.map_or(false, |v| v.as_str() == value)))?;
        if index < 0 {
            Ok(false)
        } else {
            self.elements.remove_at(index).map(|_| true)
        }
    }
    /// Original serialized native-value remove.
    pub fn remove(&mut self, value: &str) -> bool {
        native_value(self.try_remove(value))
    }
    /// Same occupied signed-hash order. Exclusive mutators cannot run during this borrow.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &str> {
        (0..self.len()).map(|i| unsafe { self.elements.element_ref(i).as_str() })
    }
    /// Original clear.
    pub fn clear(&mut self) {
        native_value(self.elements.clear())
    }
}
impl std::fmt::Debug for StringSet {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_set().entries(self.iter()).finish()
    }
}
impl PartialEq for StringSet {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().all(|v| other.contains(v))
    }
}
impl Eq for StringSet {}
impl FromIterator<String> for StringSet {
    fn from_iter<I: IntoIterator<Item = String>>(values: I) -> Self {
        let mut set = Self::new();
        for value in values {
            set.add(value);
        }
        set
    }
}
/// elements / member / original UTF-16 String Set, preserving same immutable buffers / owner end.
pub struct Utf16StringSet {
    elements: ArraySet<Vec<u16>>,
}
impl Default for Utf16StringSet {
    fn default() -> Self {
        Self::new()
    }
}
impl Clone for Utf16StringSet {
    fn clone(&self) -> Self {
        native_value(self.try_copy())
    }
}
impl Utf16StringSet {
    /// Original empty constructor.
    pub fn new() -> Self {
        Self {
            elements: ArraySet::new(units_hash, units_equals),
        }
    }
    /// Original current size.
    pub fn len(&self) -> usize {
        self.elements.size() as usize
    }
    /// Original isEmpty.
    pub fn is_empty(&self) -> bool {
        self.elements.is_empty()
    }
    /// Original fallible add.
    pub fn try_add(&mut self, value: Vec<u16>) -> Result<bool, CallbackFailure> {
        self.elements.add(Some(Arc::new(value)))
    }
    /// Existing pure native value API; fallible Android boundaries use try_add.
    pub fn add(&mut self, value: Vec<u16>) -> bool {
        native_value(self.try_add(value))
    }
    /// Original String value contains.
    pub fn contains(&self, value: &[u16]) -> bool {
        let hash = value
            .iter()
            .fold(0_i32, |h, v| h.wrapping_mul(31).wrapping_add(i32::from(*v)));
        native_value(
            self.elements
                .index_by(hash, |v| Ok(v.map_or(false, |v| v.as_slice() == value))),
        ) >= 0
    }
    /// Same signed-hash/collision order and immutable String buffers.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &[u16]> {
        (0..self.len()).map(|i| unsafe { self.elements.element_ref(i).as_slice() })
    }
    /// Original clear.
    pub fn clear(&mut self) {
        native_value(self.elements.clear())
    }
}
impl std::fmt::Debug for Utf16StringSet {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_set().entries(self.iter()).finish()
    }
}
impl PartialEq for Utf16StringSet {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().all(|v| other.contains(v))
    }
}
impl Eq for Utf16StringSet {}
impl FromIterator<Vec<u16>> for Utf16StringSet {
    fn from_iter<I: IntoIterator<Item = Vec<u16>>>(values: I) -> Self {
        let mut set = Self::new();
        for value in values {
            set.add(value);
        }
        set
    }
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

// The SDK's LocusId projection is the same immutable String content already
// carried by TaskInfo/LocusListener. Hash/equality remain the LocusId class's
// original 31 + String.hashCode and exact UTF-16 equality, including null keys.
fn locus_hash(value: &Vec<u16>) -> Result<i32, CallbackFailure> {
    Ok(31_i32.wrapping_add(units_hash(value)?))
}
/// elements / member / same nullable LocusId value Set / owner end.
struct LocusArraySet {
    elements: ArraySet<Vec<u16>>,
}
// API: C:android.util.ArraySet#<init>()
unsafe extern "C" fn retain_locus_set(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<LocusArraySet>());
}
// API: C:android.util.ArraySet#<init>()
unsafe extern "C" fn release_locus_set(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<LocusArraySet>()));
}
unsafe fn locus_set<'a>(reference: *const Reference) -> Result<&'a LocusArraySet, CallbackFailure> {
    let reference = reference
        .as_ref()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !reference.has_class(LOCUS_SET_REFERENCE_CLASS.identity())
    {
        return Err(CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "ArraySet Locus operation has another actual constructor issuer",
        )));
    }
    Ok(&*reference.as_ptr().cast::<LocusArraySet>())
}
/// Original zero-capacity ArraySet constructor at the actual BubbleData field initializer.
/// # Safety
/// output exclusively transfers one owned same-Frame object reference.
// API: C:android.util.ArraySet#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_array_set_sdk_new(output: *mut Reference) -> *mut c_void {
    let set = Arc::new(LocusArraySet {
        elements: ArraySet::new(locus_hash, units_equals),
    });
    output.write(unsafe { Reference::from_class_parts(
        Arc::into_raw(set).cast(),
        retain_locus_set,
        release_locus_set, LOCUS_SET_REFERENCE_CLASS.identity()) });
    std::ptr::null_mut()
}
/// Original ArraySet.add for the actual initial LocusId visibility replay.
/// # Safety
/// same constructor-issued set, immutable nullable LocusId units and writable result.
// API: M:android.util.ArraySet#add(E)
#[no_mangle]
pub unsafe extern "C" fn native_array_set_sdk_add_locus(
    reference: *const Reference,
    id: *const u16,
    length: usize,
    present: bool,
    output: *mut bool,
) -> *mut c_void {
    locus_membership(reference, id, length, present, output, true)
}
/// Original ArraySet.remove with the same LocusId/null equality and shrinking.
/// # Safety
/// same live API loans as add_locus; no callback runs under the field borrow.
// API: M:android.util.ArraySet#remove(Object)
#[no_mangle]
pub unsafe extern "C" fn native_array_set_sdk_remove_locus(
    reference: *const Reference,
    id: *const u16,
    length: usize,
    present: bool,
    output: *mut bool,
) -> *mut c_void {
    locus_membership(reference, id, length, present, output, false)
}
unsafe fn locus_membership(
    reference: *const Reference,
    id: *const u16,
    length: usize,
    present: bool,
    output: *mut bool,
    add: bool,
) -> *mut c_void {
    let result = (|| {
        let set = locus_set(reference)?;
        let key = if present {
            let mut units = Vec::new();
            units
                .try_reserve_exact(length)
                .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            if length != 0 {
                units.extend_from_slice(std::slice::from_raw_parts(id, length));
            }
            Some(Arc::new(units))
        } else {
            None
        };
        let changed = if add {
            set.elements.add(key)?
        } else {
            set.elements.remove(key.as_ref())?
        };
        output.write(changed);
        Ok::<_, CallbackFailure>(())
    })();
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

static LOCUS_SET_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
