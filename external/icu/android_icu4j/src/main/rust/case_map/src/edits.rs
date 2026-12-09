// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Edits storage/Iterator reused from the SAME mature ICU4C owner.
//! Only the real private CaseMap/TextUtils caller is paired here; there is no
//! exported Java object hierarchy, expanded edit list or independent engine.
use std::{ffi::c_void, marker::PhantomData, ptr::NonNull};
use super::FineEdit;

extern "C" {
    // ABI-INTEROP: Original Edits/Iterator construction, access and release.
    fn native_icu_edits_new() -> *mut c_void;
    fn native_icu_edits_delete(value: *mut c_void);
    fn native_icu_edits_reset(value: *mut c_void);
    fn native_icu_edits_has_changes(value: *const c_void) -> bool;
    fn native_icu_edits_length_delta(value: *const c_void) -> i32;
    fn native_icu_edits_add_unchanged(value: *mut c_void, length: i32) -> i32;
    fn native_icu_edits_add_replace(value: *mut c_void, old: i32, new: i32) -> i32;
    fn native_icu_edits_fine_new(value: *const c_void) -> *mut c_void;
    fn native_icu_edits_fine_delete(value: *mut c_void);
    fn native_icu_edits_fine_find(value: *mut c_void, index: i32, window: *mut i32, error: *mut i32) -> bool;
}
/// Actual mature storage/error facts; Android consumers construct the original
/// specific exceptions, without classifying all failures as IO/ICU success.
#[derive(Debug)]
pub enum EditsError {
    /// Actual object/backing-array allocation failure.
    Allocation,
    /// addReplace's original overflow after committed change count, before delta.
    DeltaOverflow,
    /// Original growArray capacity limit, not an index/delta error.
    CapacityOverflow,
    /// Actual positive ICU status, including negative arguments if a caller
    /// omitted its original guard. No substitute Android class is manufactured.
    Icu(i32),
}
impl std::fmt::Display for EditsError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Allocation => out.write_str("Edits allocation failed"),
            Self::DeltaOverflow => out.write_str("Edits delta overflow"),
            Self::CapacityOverflow => out.write_str("Edits capacity overflow"),
            Self::Icu(code) => write!(out, "Edits ICU failure {code}"),
        }
    }
}
impl std::error::Error for EditsError {}
fn status(code: i32, delta_overflow: bool) -> Result<(), EditsError> {
    match code {
        ..=0 => Ok(()),
        7 => Err(EditsError::Allocation),
        8 if delta_overflow => Err(EditsError::DeltaOverflow),
        8 => Err(EditsError::CapacityOverflow),
        other => Err(EditsError::Icu(other)),
    }
}
/// Same original mutable Edits; compressed representation stays in ICU4C.
/// The actual paired consumer stops on its first error, then drops this object.
/// ICU4C's sticky error is not claimed equivalent to public ICU4J mutation after
/// catching a failure; reset retains its original mature allocation and clears it.
pub struct Edits { value: NonNull<c_void> }
impl Edits {
    /// Original default allocation, before resolving the actual source/Locale.
    pub fn new() -> Result<Self, EditsError> {
        NonNull::new(unsafe { native_icu_edits_new() }).map(|value| Self { value })
            .ok_or(EditsError::Allocation)
    }
    /// Original reset, retaining the existing underlying allocation.
    pub fn reset(&mut self) { unsafe { native_icu_edits_reset(self.value.as_ptr()); } }
    /// Original actual change-count fact, not a comparison of output strings.
    pub fn has_changes(&self) -> bool { unsafe { native_icu_edits_has_changes(self.value.as_ptr()) } }
    /// Original committed destination/source length delta.
    pub fn length_delta(&self) -> i32 { unsafe { native_icu_edits_length_delta(self.value.as_ptr()) } }
    /// Same mature addUnchanged and immediate error read. The Android caller
    /// retains its original negative-length guard/message before this operation.
    pub fn add_unchanged(&mut self, length: i32) -> Result<(), EditsError> {
        status(unsafe { native_icu_edits_add_unchanged(self.value.as_ptr(), length) }, false)
    }
    /// Same mature addReplace; distinguish its real delta overflow from capacity
    /// overflow using the original pre-delta state, without reproducing storage.
    pub fn add_replace(&mut self, old: i32, new: i32) -> Result<(), EditsError> {
        let before = self.length_delta();
        let delta = new.wrapping_sub(old);
        let overflow = old >= 0 && new >= 0 &&
            ((delta > 0 && before >= 0 && delta > i32::MAX - before) ||
             (delta < 0 && before < 0 && delta < i32::MIN - before));
        status(unsafe { native_icu_edits_add_replace(self.value.as_ptr(), old, new) }, overflow)
    }
    /// Original getFineIterator point. This real consumer does not modify Edits
    /// again while reading its fine iterator; the borrow protects mature storage,
    /// including all virtual span queries and error/finally retirement.
    pub fn fine_iterator(&self) -> Result<FineIterator<'_>, EditsError> {
        NonNull::new(unsafe { native_icu_edits_fine_new(self.value.as_ptr()) })
            .map(|value| FineIterator { value, owner: PhantomData, window: FineEdit {
                source: 0, destination: 0, old_length: 0, new_length: 0, changed: false } })
            .ok_or(EditsError::Allocation)
    }
}
impl Drop for Edits { fn drop(&mut self) { unsafe { native_icu_edits_delete(self.value.as_ptr()); } } }

/// Same original fine iterator, never a reconstructed list or index shortcut.
pub struct FineIterator<'a> { value: NonNull<c_void>, owner: PhantomData<&'a Edits>, window: FineEdit }
impl FineIterator<'_> {
    /// Original search; a negative index leaves the old actual window untouched.
    /// Fields are read back even when found=false, as TextUtils originally does.
    pub fn find_source_index(&mut self, index: i32) -> Result<bool, EditsError> {
        let mut fields = [0_i32; 5];
        let mut error = 0;
        let found = unsafe { native_icu_edits_fine_find(self.value.as_ptr(), index, fields.as_mut_ptr(), &mut error) };
        self.window = FineEdit { source: fields[0], destination: fields[1], old_length: fields[2],
            new_length: fields[3], changed: fields[4] != 0 };
        status(error, false)?;
        Ok(found)
    }
    /// Actual four coordinates and hasChange from the original current window.
    pub fn window(&self) -> FineEdit { self.window }
}
impl Drop for FineIterator<'_> { fn drop(&mut self) { unsafe { native_icu_edits_fine_delete(self.value.as_ptr()); } } }
