// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/LocaleList.java
//   Copyright (C) 2015 The Android Open Source Project

//! Retained LocaleList values through the original owner's internal C boundary.
#![deny(warnings)]
#![deny(missing_docs)]

use std::ffi::{c_char, c_void, CStr};
use std::ptr::NonNull;
use native_locale_client::LocaleValue;
use native_handler_runtime::CallbackFailure;

extern "C" {
    fn native_locale_list_empty_acquire() -> *mut c_void;
    fn native_locale_list_for_language_tags(input: *const u16, length: usize, output: *mut *mut c_void) -> *mut c_void;
    fn native_locale_list_retain(value: *const c_void) -> *mut c_void;
    fn native_locale_list_size(value: *const c_void) -> usize;
    fn native_locale_list_hash(value: *const c_void) -> i32;
    fn native_locale_list_first_locale(value: *const c_void) -> *mut c_void;
    fn native_locale_list_get(value: *const c_void, index: i32) -> *mut c_void;
    fn native_locale_list_equal(left: *const c_void, right: *const c_void, first_only: bool) -> bool;
    fn native_locale_list_default_acquire(adjusted: bool, output: *mut *mut c_void) -> *mut c_void;
    fn native_locale_list_set_default(value: *const c_void, index: i32) -> *mut c_void;
    fn native_locale_list_set_default_for_preferred(
        value: *const c_void, preferred: *const c_void) -> *mut c_void;
    fn native_locale_list_release(value: *mut c_void);
    fn native_locale_list_first_is_root(value: *const c_void) -> bool;
    fn native_locale_list_tags(
        value: *const c_void,
        callback: unsafe extern "C" fn(*mut c_void, *const *const c_char, usize) -> bool,
        context: *mut c_void,
    ) -> bool;
}

/// Retains the same immutable list instance, not a copy of the default list state.
#[derive(Debug)]
pub struct LocaleList(NonNull<c_void>);
// SAFETY: The handle retains an immutable owner Arc; reads never mutate the list.
unsafe impl Send for LocaleList {}
// SAFETY: Concurrent tag snapshots only read the immutable list.
unsafe impl Sync for LocaleList {}

impl LocaleList {
    /// Original cached toLanguageTags String; no new locale lookup or tag joining.
    pub fn to_language_tags(&self) -> Result<Vec<u16>, CallbackFailure> {
        extern "C" {
            fn native_locale_list_to_language_tags(value:*const c_void,output:*mut c_void,
                receive:unsafe extern "C" fn(*mut c_void,*const u16,usize));
        }
        // API: M:android.os.LocaleList#toLanguageTags()
        unsafe extern "C" fn receive(output:*mut c_void,text:*const u16,count:usize) {
            let output=&mut *output.cast::<Result<Vec<u16>,CallbackFailure>>();
            let mut units=Vec::new();
            *output=match units.try_reserve_exact(count) {
                Ok(())=>{if count!=0{units.extend_from_slice(std::slice::from_raw_parts(text,count));}Ok(units)},
                Err(_)=>Err(native_throwable_sdk::out_of_memory_failure()),
            };
        }
        let mut output=Ok(Vec::new());
        unsafe{native_locale_list_to_language_tags(self.borrow_owner(),
            (&mut output as *mut Result<Vec<u16>,CallbackFailure>).cast(),receive);}
        output
    }
    /// Original LocaleList.toString using each retained Locale.toString in list order.
    pub fn to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        extern "C" {
            fn native_locale_list_to_string(value: *const c_void, context: *mut c_void,
                receive: unsafe extern "C" fn(*mut c_void, *const u16, usize)) -> *mut c_void;
        }
        // API: M:java.lang.Object#toString()
        unsafe extern "C" fn receive(context: *mut c_void, text: *const u16, size: usize) {
            let result = &mut *context.cast::<Result<Vec<u16>, CallbackFailure>>();
            let mut output = Vec::new();
            *result = match output.try_reserve_exact(size) {
                Ok(()) => { output.extend_from_slice(std::slice::from_raw_parts(text, size)); Ok(output) },
                Err(_) => Err(native_throwable_sdk::out_of_memory_failure()),
            };
        }
        let mut result = Ok(Vec::new());
        outcome(unsafe { native_locale_list_to_string(self.borrow_owner(),
            (&mut result as *mut Result<Vec<u16>, CallbackFailure>).cast(), receive) })?;
        result
    }
    /// Adopt exactly one retention returned by the original LocaleList owner.
    /// # Safety
    /// value is an independently owned live original list handle, never a
    /// borrowed field pointer. This object releases it exactly once on Drop.
    pub unsafe fn from_owned_handle(value: NonNull<c_void>) -> Self { Self(value) }
    /// ConfigurationController's preferred-locale/default-list update in the one LocaleList owner.
    pub fn set_default_for_preferred(&self, preferred: &LocaleValue) -> Result<(), CallbackFailure> {
        // SAFETY: Both immutable owner leases survive this original update.
        outcome(unsafe { native_locale_list_set_default_for_preferred(self.borrow_owner(), preferred.as_raw()) })
    }
    /// Original process-wide setDefault; signed indexes retain get(index)'s null.
    pub fn set_default(&self, index: i32) -> Result<(), CallbackFailure> {
        outcome(unsafe { native_locale_list_set_default(self.borrow_owner(), index) })
    }
    /// Borrows this immutable owner handle for a synchronous internal C value exchange.
    pub fn borrow_owner(&self) -> *const c_void { self.0.as_ptr() }

    /// Retains an original locale owner handle received through the internal C boundary.
    /// # Safety
    /// The non-null handle must be borrowed from a live LocaleList in this owner cohort.
    pub unsafe fn retain_owner(value: *const c_void) -> Self {
        Self(NonNull::new(native_locale_list_retain(value)).expect("live LocaleList retain"))
    }

    /// Original preconstructed empty-list value; this does not initialize process defaults.
    pub fn empty() -> Self {
        // SAFETY: Acquisition has no borrowed input and transfers one retained handle.
        Self(NonNull::new(unsafe { native_locale_list_empty_acquire() })
            .expect("LocaleList empty owner handle"))
    }

    /// LocaleList.forLanguageTags on the original shared LocaleList owner. The caller
    /// performs only its own `|` to `,` replacement before this factory is entered.
    pub fn for_language_tags(tags: Option<&str>) -> Result<Self, CallbackFailure> {
        let tags = tags.unwrap_or_default();
        let mut units = Vec::new();
        units.try_reserve_exact(tags.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        units.extend(tags.encode_utf16());
        Self::for_language_tags_utf16(Some(&units))
    }

    /// Same original UTF16 argument and constructor-cached String representation.
    /// Real owner failure transfers once, with no NULL-as-empty recovery.
    pub fn for_language_tags_utf16(tags: Option<&[u16]>) -> Result<Self, CallbackFailure> {
        let units = tags.unwrap_or_default();
        let mut value = std::ptr::null_mut();
        let failure = unsafe { native_locale_list_for_language_tags(units.as_ptr(), units.len(), &mut value) };
        outcome(failure)?;
        Ok(Self(NonNull::new(value).expect("successful original LocaleList constructor transfers one handle")))
    }

    /// Number of retained Locale values, independent of language-tag rendering.
    pub fn len(&self) -> usize {
        // SAFETY: This handle retains the immutable original list.
        unsafe { native_locale_list_size(self.0.as_ptr()) }
    }

    /// Original ordered `LocaleList.hashCode` over the retained Locale values.
    pub fn hash_code(&self) -> i32 {
        // SAFETY: This handle retains the immutable list during the synchronous read.
        unsafe { native_locale_list_hash(self.0.as_ptr()) }
    }

    /// Whether the list has no Locale values.
    pub fn is_empty(&self) -> bool { self.len() == 0 }

    /// Retains the first original Locale (Configuration.locale), without converting a tag.
    pub fn first_locale(&self) -> Option<LocaleValue> {
        // SAFETY: The list remains live and the owner transfers one independent retention.
        let value = unsafe { native_locale_list_first_locale(self.0.as_ptr()) };
        (!value.is_null()).then(|| unsafe { LocaleValue::from_owned(value) })
    }

    /// Original LocaleList.get(int), with null for negative or out-of-range
    /// indexes. The existing Locale SDK owns the returned object's retention;
    /// no tags or private Rust list layout cross this client boundary.
    pub fn get(&self, index: i32) -> Option<LocaleValue> {
        // SAFETY: This immutable list lease remains live through the SDK read.
        // A non-null result transfers exactly one original Locale retention.
        let value = unsafe { native_locale_list_get(self.0.as_ptr(), index) };
        (!value.is_null()).then(|| unsafe { LocaleValue::from_owned(value) })
    }

    /// Configuration distinguishes first-Locale changes from changes elsewhere in its list.
    pub fn first_locale_equals(&self, other: &Self) -> bool {
        // SAFETY: Both immutable owner handles remain live through comparison.
        unsafe { native_locale_list_equal(self.0.as_ptr(), other.0.as_ptr(), true) }
    }
    /// Tests the first locale against Locale.ROOT using its original value identity.
    pub fn first_is_root(&self) -> bool {
        // SAFETY: The list and its immutable Locale values are retained by this handle.
        unsafe { native_locale_list_first_is_root(self.0.as_ptr()) }
    }

    /// Acquires the process default or adjusted-default list, including a real
    /// null field retained after an earlier constructor failure. Its consumer
    /// dereferences at the original point rather than inventing an empty list.
    pub fn default_list(adjusted: bool) -> Result<Option<Self>, CallbackFailure> {
        let mut value = std::ptr::null_mut();
        outcome(unsafe { native_locale_list_default_acquire(adjusted, &mut value) })?;
        Ok(NonNull::new(value).map(Self))
    }

    /// Reads language tags without giving away the retained list identity.
    pub fn language_tags(&self) -> Result<Vec<String>, String> {
        unsafe extern "C" fn collect(
            context: *mut c_void,
            tags: *const *const c_char,
            count: usize,
        ) -> bool {
            let result = &mut *context.cast::<Vec<String>>();
            for index in 0..count {
                let Ok(tag) = CStr::from_ptr(*tags.add(index)).to_str() else { return false };
                result.push(tag.to_owned());
            }
            true
        }
        let mut tags = Vec::new();
        // SAFETY: The retained list and output are live through the synchronous callback.
        if unsafe {
            native_locale_list_tags(
                self.0.as_ptr(),
                collect,
                (&mut tags as *mut Vec<String>).cast(),
            )
        } {
            Ok(tags)
        } else {
            Err("LocaleList tag snapshot failed".to_owned())
        }
    }
}

impl Clone for LocaleList {
    fn clone(&self) -> Self {
        // SAFETY: Retain clones the Arc in the original owner; no Rust object crosses the ABI.
        Self(NonNull::new(unsafe { native_locale_list_retain(self.0.as_ptr()) })
            .expect("live LocaleList retain"))
    }
}

impl PartialEq for LocaleList {
    fn eq(&self, other: &Self) -> bool {
        // SAFETY: Both immutable owner handles remain live through comparison.
        unsafe { native_locale_list_equal(self.0.as_ptr(), other.0.as_ptr(), false) }
    }
}
impl Eq for LocaleList {}

impl Drop for LocaleList {
    fn drop(&mut self) {
        // SAFETY: This wrapper uniquely owns this retention handle.
        unsafe { native_locale_list_release(self.0.as_ptr()) };
    }
}

fn outcome(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else {
        // SAFETY: Original owner transfers one CF retention on failure.
        Err(unsafe { CallbackFailure::from_owned_handle(failure) })
    }
}
