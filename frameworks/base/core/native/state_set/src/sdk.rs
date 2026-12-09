// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/util/StateSet.java
// Copyright (C) 2007 The Android Open Source Project

//! Original StateSet public APIs and their fixed writable int[] values.
#![deny(warnings)]
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_state_set_sdk;

use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{
    ffi::c_void,
    mem::MaybeUninit,
    sync::{
        atomic::{AtomicI32, Ordering},
        Arc,
    },
};

/// One actual fixed int[] used by StateSet. The allocating owner supplies only
/// primitive-cell access; this is not an arbitrary object/class projection.
/// object / external hold / original array allocation / last array alias.
#[repr(C)]
#[derive(Clone)]
pub struct StateArray {
    /// Same allocation; cloning retains it without constructing another identity.
    object: Reference,
    /// Original immutable physical array length.
    length: usize,
    /// Reads one original cell. Success writes output; failure transfers its CF.
    read: unsafe extern "C" fn(*const c_void, i32, *mut i32) -> *mut c_void,
    /// Writes one original cell, preserving bounds errors.
    write: unsafe extern "C" fn(*const c_void, i32, i32) -> *mut c_void,
    /// Inherited Object.hashCode using the real array header's unique lazy slot.
    hash: unsafe extern "C" fn(*const c_void) -> i32,
}
// values / member / caller-created int[] cells / last StateArray alias.
// hash is the primitive lazy slot in that same actual array header.
struct Cells {
    values: Box<[AtomicI32]>,
    hash: AtomicI32,
}
fn completed(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() {
        Ok(())
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(failure) })
    }
}
fn bounds(index: i32, length: usize) -> CallbackFailure {
    native_throwable_sdk::array_index_out_of_bounds_message(Some(
        &format!("length={length}; index={index}")
            .encode_utf16()
            .collect::<Vec<_>>(),
    ))
}
// API: M:android.util.StateSet#trimStateSet(int[],int)
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Cells>());
}
// API: M:android.util.StateSet#trimStateSet(int[],int)
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<Cells>()));
}
// API: M:android.util.StateSet#trimStateSet(int[],int)
unsafe extern "C" fn read(data: *const c_void, index: i32, output: *mut i32) -> *mut c_void {
    let cells = &*data.cast::<Cells>();
    if index < 0 || index as usize >= cells.values.len() {
        return bounds(index, cells.values.len()).into_owned_handle();
    }
    output.write(cells.values[index as usize].load(Ordering::Relaxed));
    std::ptr::null_mut()
}
// API: M:android.util.StateSet#trimStateSet(int[],int)
unsafe extern "C" fn write(data: *const c_void, index: i32, value: i32) -> *mut c_void {
    let cells = &*data.cast::<Cells>();
    if index < 0 || index as usize >= cells.values.len() {
        return bounds(index, cells.values.len()).into_owned_handle();
    }
    cells.values[index as usize].store(value, Ordering::Relaxed);
    std::ptr::null_mut()
}
// API: M:java.lang.Object#hashCode()
unsafe extern "C" fn hash(data: *const c_void) -> i32 {
    native_object_sdk::hash_code(&(*data.cast::<Cells>()).hash)
}
impl StateArray {
    /// Creates the descriptor at its actual primitive-array allocating owner.
    /// # Safety
    /// `object` must retain exactly the allocation interpreted by all three
    /// callbacks. Its data address uniquely identifies the live array. Keep
    /// that allocation and the callbacks' code alive through every
    /// call. `length` is its immutable actual int[] length (at most i32::MAX).
    /// Reads/writes access only these fixed primitive cells, validate bounds,
    /// and end every cell guard before constructing or transferring a CF.
    /// `hash` uses this SAME array header's Core Object hash slot. The callbacks
    /// must remain valid on every thread where this resident array is used.
    pub unsafe fn from_parts(
        object: Reference,
        length: usize,
        read: unsafe extern "C" fn(*const c_void, i32, *mut i32) -> *mut c_void,
        write: unsafe extern "C" fn(*const c_void, i32, i32) -> *mut c_void,
        hash: unsafe extern "C" fn(*const c_void) -> i32,
    ) -> Self {
        Self {
            object,
            length,
            read,
            write,
            hash,
        }
    }
    /// Constructs an actual caller-owned zero-filled int[] before a StateSet call.
    /// All aliases retain these same atomic primitive cells and one original hash slot.
    pub fn new(length: i32) -> Result<Self, CallbackFailure> {
        if length < 0 {
            return Err(native_throwable_sdk::negative_array_size_message(Some(
                &length.to_string().encode_utf16().collect::<Vec<_>>(),
            )));
        }
        let mut values = Vec::new();
        values
            .try_reserve_exact(length as usize)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        values.resize_with(length as usize, || AtomicI32::new(0));
        let cells = Arc::new(Cells {
            values: values.into_boxed_slice(),
            hash: AtomicI32::new(0),
        });
        Ok(Self {
            object: unsafe { Reference::from_raw_parts(
                Arc::into_raw(cells).cast(),
                retain,
                release,
            ) },
            length: length as usize,
            read,
            write,
            hash,
        })
    }
    /// Original physical array length, which cannot change through an alias.
    pub fn len(&self) -> usize {
        self.length
    }
    /// Whether this actual fixed array has zero cells.
    pub fn is_empty(&self) -> bool {
        self.length == 0
    }
    /// Reads the same array cell; no value snapshot replaces an array alias.
    pub fn get(&self, index: i32) -> Result<i32, CallbackFailure> {
        let mut out = 0;
        completed(unsafe { (self.read)(self.object.as_ptr(), index, &mut out) })?;
        Ok(out)
    }
    /// Writes the same array cell, including a shared field/cache array.
    pub fn set(&self, index: i32, value: i32) -> Result<(), CallbackFailure> {
        completed(unsafe { (self.write)(self.object.as_ptr(), index, value) })
    }
    /// Real inherited Object hash, issued by the one existing Core Object owner.
    pub fn hash_code(&self) -> i32 {
        unsafe { (self.hash)(self.object.as_ptr()) }
    }
    /// Same actual allocating owner and allocation, even for empty arrays.
    pub fn same_array(&self, other: &Self) -> bool {
        self.object.same_allocation(&other.object)
    }
}
extern "C" {
    fn native_state_set_sdk_wild_card(output: *mut StateArray) -> *mut c_void;
    fn native_state_set_sdk_nothing(output: *mut StateArray) -> *mut c_void;
    fn native_state_set_sdk_is_wild_card(
        array: *const StateArray,
        output: *mut bool,
    ) -> *mut c_void;
    fn native_state_set_sdk_matches_array(
        spec: *const StateArray,
        state: *const StateArray,
        output: *mut bool,
    ) -> *mut c_void;
    fn native_state_set_sdk_matches_state(
        spec: *const StateArray,
        state: i32,
        output: *mut bool,
    ) -> *mut c_void;
    fn native_state_set_sdk_trim(
        array: *const StateArray,
        size: i32,
        output: *mut StateArray,
    ) -> *mut c_void;
    fn native_state_set_sdk_dump(
        array: *const StateArray,
        context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> *mut c_void,
    ) -> *mut c_void;
}
fn pointer(array: Option<&StateArray>) -> *const StateArray {
    array.map_or(std::ptr::null(), |a| a)
}
/// Original shared WILD_CARD field; callers retain its same array object.
pub fn wild_card() -> Result<StateArray, CallbackFailure> {
    let mut out = MaybeUninit::uninit();
    completed(unsafe { native_state_set_sdk_wild_card(out.as_mut_ptr()) })?;
    Ok(unsafe { out.assume_init() })
}
/// Original shared NOTHING field; its single zero cell remains writable.
pub fn nothing() -> Result<StateArray, CallbackFailure> {
    let mut out = MaybeUninit::uninit();
    completed(unsafe { native_state_set_sdk_nothing(out.as_mut_ptr()) })?;
    Ok(unsafe { out.assume_init() })
}
/// Original isWildCard, including the nullable argument's NullPointerException.
pub fn is_wild_card(array: Option<&StateArray>) -> Result<bool, CallbackFailure> {
    let mut out = false;
    completed(unsafe { native_state_set_sdk_is_wild_card(pointer(array), &mut out) })?;
    Ok(out)
}
/// Original stateSetMatches(int[],int[]) over live fixed cells, including nulls.
pub fn matches_array(
    spec: Option<&StateArray>,
    state: Option<&StateArray>,
) -> Result<bool, CallbackFailure> {
    let mut out = false;
    completed(unsafe {
        native_state_set_sdk_matches_array(pointer(spec), pointer(state), &mut out)
    })?;
    Ok(out)
}
/// Original scalar stateSetMatches(int[],int) overload.
pub fn matches_state(spec: Option<&StateArray>, state: i32) -> Result<bool, CallbackFailure> {
    let mut out = false;
    completed(unsafe { native_state_set_sdk_matches_state(pointer(spec), state, &mut out) })?;
    Ok(out)
}
/// Original trimStateSet: equal lengths return the SAME writable array object.
pub fn trim(array: Option<&StateArray>, size: i32) -> Result<StateArray, CallbackFailure> {
    let mut out = MaybeUninit::uninit();
    completed(unsafe { native_state_set_sdk_trim(pointer(array), size, out.as_mut_ptr()) })?;
    Ok(unsafe { out.assume_init() })
}
/// Original dump's String UTF-16 value. StringBuilder remains in shared CoreOj.
pub fn dump(array: Option<&StateArray>) -> Result<Vec<u16>, CallbackFailure> {
    // API: M:android.util.StateSet#dump(int[])
    unsafe extern "C" fn receive(
        context: *mut c_void,
        units: *const u16,
        len: usize,
    ) -> *mut c_void {
        let out = &mut *context.cast::<Vec<u16>>();
        if out.try_reserve_exact(len).is_err() {
            return native_throwable_sdk::out_of_memory_failure().into_owned_handle();
        }
        if len != 0 {
            out.extend_from_slice(std::slice::from_raw_parts(units, len));
        }
        std::ptr::null_mut()
    }
    let mut out = Vec::new();
    completed(unsafe {
        native_state_set_sdk_dump(pointer(array), (&mut out as *mut Vec<u16>).cast(), receive)
    })?;
    Ok(out)
}
