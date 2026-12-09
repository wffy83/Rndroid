// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-only AlphabeticIndex/VersionInfo reader; all indexes, ICU state and data remain shared.
use native_application_abi::{Reference, SharedReference};
use native_handler_failure_client::CallbackFailure;
use std::ffi::c_void;
/// Original mutable AlphabeticIndex, with a same-owner record-free label set.
pub struct AlphabeticIndex(Reference);
/// Original thread-safe immutable bucket/collator snapshot.
#[derive(Clone)]
pub struct ImmutableIndex(SharedReference);
extern "C" {
    fn native_icu_alphabetic_index_new(locale: *const c_void, output: *mut Reference) -> *mut c_void;
    fn native_icu_alphabetic_index_max(owner: *const c_void, count: i32) -> *mut c_void;
    fn native_icu_alphabetic_index_add(owner: *const c_void, locale: *const c_void) -> *mut c_void;
    fn native_icu_alphabetic_index_build(owner: *const c_void, output: *mut SharedReference) -> *mut c_void;
    fn native_icu_alphabetic_index_count(owner: *const c_void) -> i32;
    fn native_icu_alphabetic_index_lookup(owner: *const c_void, text: *const u16, length: usize, output: *mut i32) -> *mut c_void;
    fn native_icu_alphabetic_index_label(owner: *const c_void, index: i32, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, usize, bool));
    fn native_icu_version_info_string(context: *mut c_void, receive: unsafe extern "C" fn(*mut c_void, *const u16, usize));
}
fn checked(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
impl AlphabeticIndex {
    /// Original Locale constructor; original Locale/ULocale errors propagate unchanged.
    pub fn new(locale: &native_locale_client::LocaleValue) -> Result<Self, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        checked(unsafe { native_icu_alphabetic_index_new(locale.as_raw(), output.as_mut_ptr()) })?;
        Ok(Self(unsafe { output.assume_init() }))
    }
    /// Original selected positive maximum label count (the Contacts consumer sets300).
    pub fn set_max_label_count(&self, count: i32) -> Result<(), CallbackFailure> {
        checked(unsafe { native_icu_alphabetic_index_max(self.0.as_ptr(), count) })
    }
    /// Add this actual Locale's index exemplars, without changing any default Locale.
    pub fn add_labels(&self, locale: &native_locale_client::LocaleValue) -> Result<(), CallbackFailure> {
        checked(unsafe { native_icu_alphabetic_index_add(self.0.as_ptr(), locale.as_raw()) })
    }
    /// Original independent immutable, record-free bucket index.
    pub fn build_immutable_index(&self) -> Result<ImmutableIndex, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        checked(unsafe { native_icu_alphabetic_index_build(self.0.as_ptr(), output.as_mut_ptr()) })?;
        Ok(ImmutableIndex(unsafe { output.assume_init() }))
    }
}
impl ImmutableIndex {
    /// Original count, including all underflow/inflow/overflow buckets.
    pub fn bucket_count(&self) -> i32 { unsafe { native_icu_alphabetic_index_count(self.0.as_ptr()) } }
    /// Original immutable lookup for the actual UTF-16 name.
    pub fn bucket_index(&self, name: &[u16]) -> Result<i32, CallbackFailure> {
        let mut output = 0;
        checked(unsafe { native_icu_alphabetic_index_lookup(self.0.as_ptr(), name.as_ptr(), name.len(), &mut output) })?;
        Ok(output)
    }
    /// getBucket(index).getLabel for a valid index; None is an invalid-index null bucket.
    pub fn bucket_label(&self, index: i32) -> Result<Option<Vec<u16>>, CallbackFailure> {
        // API: M:android.icu.text.AlphabeticIndex.ImmutableIndex#getBucket(int)
        unsafe extern "C" fn receive(context: *mut c_void, text: *const u16, length: usize, present: bool) {
            let output = &mut *context.cast::<Result<Option<Vec<u16>>, CallbackFailure>>();
            if !present { *output = Ok(None); return; }
            let mut value = Vec::new();
            *output = match value.try_reserve_exact(length) {
                Err(_) => Err(native_throwable_sdk::out_of_memory_failure()),
                Ok(()) => { if length != 0 { value.extend_from_slice(std::slice::from_raw_parts(text, length)); } Ok(Some(value)) },
            };
        }
        let mut output = Ok(None);
        unsafe { native_icu_alphabetic_index_label(self.0.as_ptr(), index,
            (&mut output as *mut Result<Option<Vec<u16>>, CallbackFailure>).cast(), receive); }
        output
    }
}
/// Original VersionInfo.ICU_VERSION.toString, supplied by the original ICU4J product.
pub fn icu_version_string() -> Result<Vec<u16>, CallbackFailure> {
    // API: M:java.lang.Object#toString()
    unsafe extern "C" fn receive(context: *mut c_void, text: *const u16, length: usize) {
        let mut value = Vec::new();
        *context.cast::<Result<Vec<u16>, CallbackFailure>>() = match value.try_reserve_exact(length) {
            Err(_) => Err(native_throwable_sdk::out_of_memory_failure()),
            Ok(()) => { if length != 0 { value.extend_from_slice(std::slice::from_raw_parts(text, length)); } Ok(value) },
        };
    }
    let mut output = Ok(Vec::new());
    unsafe { native_icu_version_info_string((&mut output as *mut Result<Vec<u16>, CallbackFailure>).cast(), receive); }
    output
}
