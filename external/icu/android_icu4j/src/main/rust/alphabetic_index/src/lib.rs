// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ICU4J AlphabeticIndex's selected record-free path over the paired shared ICU4C owner.
//! Android Locale/ULocale and defaults retain their existing authority and caches.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::{Reference, SharedReference};
use native_handler_failure_client::CallbackFailure;
use std::{ffi::{c_char, c_void, CString}, ptr::NonNull, sync::{Arc, Mutex}};
extern "C" {
    fn native_icu_alpha_cpp_new(locale: *const c_char, error: *mut i32) -> *mut c_void;
    fn native_icu_alpha_cpp_delete(value: *mut c_void);
    fn native_icu_alpha_cpp_max(value: *mut c_void, count: i32) -> i32;
    fn native_icu_alpha_cpp_add(value: *mut c_void, locale: *const c_char) -> i32;
    fn native_icu_alpha_cpp_immutable(value: *mut c_void, error: *mut i32) -> *mut c_void;
    fn native_icu_alpha_cpp_immutable_delete(value: *mut c_void);
    fn native_icu_alpha_cpp_count(value: *const c_void) -> i32;
    fn native_icu_alpha_cpp_index(value: *const c_void, text: *const u16, length: i32, error: *mut i32) -> i32;
    fn native_icu_alpha_cpp_label(value: *const c_void, index: i32, text: *mut *const u16, length: *mut i32) -> bool;
}
fn locale_failure(error: native_icu_ulocale_owner::DateLocaleError) -> CallbackFailure {
    error.into_callback_failure()
}
fn locale_name(locale: &native_locale_client::LocaleValue) -> Result<CString, CallbackFailure> {
    let name = native_icu_ulocale_owner::date_locale_name(locale).map_err(locale_failure)?;
    // ICU locale IDs are ASCII protocol output from the original ULocale conversion, not
    // a toLanguageTag round trip or ICU4C's independent process-global default.
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(name.len() + 1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    for unit in name.iter() {
        if *unit == 0 || *unit > 127 { return Err(unpaired("ULocale name outside the paired ICU4C locale-ID encoding")); }
        bytes.push(*unit as u8);
    }
    Ok(CString::new(bytes).unwrap())
}
fn unpaired(message: &str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}
fn checked(status: i32) -> Result<(), CallbackFailure> {
    match status {
        code if code <= 0 => Ok(()),
        7 => Err(native_throwable_sdk::out_of_memory_failure()),
        code => Err(unpaired(&format!("AlphabeticIndex shared ICU4C failed with UErrorCode {code}"))),
    }
}
struct Mutable(NonNull<c_void>);
unsafe impl Send for Mutable {}
impl Drop for Mutable { fn drop(&mut self) { unsafe { native_icu_alpha_cpp_delete(self.0.as_ptr()); } } }
struct AlphabeticIndex(Mutex<Mutable>);
struct ImmutableIndex(NonNull<c_void>);
// ICU's own ImmutableIndex contract guarantees concurrent record-free lookups.
unsafe impl Send for ImmutableIndex {}
unsafe impl Sync for ImmutableIndex {}
impl Drop for ImmutableIndex { fn drop(&mut self) { unsafe { native_icu_alpha_cpp_immutable_delete(self.0.as_ptr()); } } }
// API: C:android.icu.text.AlphabeticIndex#<init>(java.util.Locale)
unsafe extern "C" fn retain(value: *const c_void) { Arc::increment_strong_count(value.cast::<AlphabeticIndex>()); }
// API: C:android.icu.text.AlphabeticIndex#<init>(java.util.Locale)
unsafe extern "C" fn release(value: *const c_void) { drop(Arc::from_raw(value.cast::<AlphabeticIndex>())); }
// API: M:android.icu.text.AlphabeticIndex#buildImmutableIndex()
unsafe extern "C" fn retain_immutable(value: *const c_void) { Arc::increment_strong_count(value.cast::<ImmutableIndex>()); }
// API: M:android.icu.text.AlphabeticIndex#buildImmutableIndex()
unsafe extern "C" fn release_immutable(value: *const c_void) { drop(Arc::from_raw(value.cast::<ImmutableIndex>())); }
fn complete(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original Locale constructor, after ULocale.forLocale's real conversion/error boundary.
/// # Safety
/// locale is live; output is uninitialized storage written only on success.
// API: C:android.icu.text.AlphabeticIndex#<init>(java.util.Locale)
#[no_mangle]
pub unsafe extern "C" fn native_icu_alphabetic_index_new(locale: *const c_void, output: *mut Reference) -> *mut c_void {
    complete((|| {
        if locale.is_null() { return Err(native_throwable_sdk::null_pointer_failure()); }
        let locale = native_locale_client::LocaleValue::clone_borrowed(locale);
        let name = locale_name(&locale)?;
        let mut status = 0;
        let engine = native_icu_alpha_cpp_new(name.as_ptr(), &mut status);
        checked(status)?;
        let engine = NonNull::new(engine).ok_or_else(native_throwable_sdk::out_of_memory_failure)?;
        let index = Arc::new(AlphabeticIndex(Mutex::new(Mutable(engine))));
        output.write(unsafe { Reference::from_raw_parts(Arc::into_raw(index).cast(), retain, release) });
        Ok(())
    })())
}
/// Original selected positive setMaxLabelCount; nonpositive Java's deferred behavior is not
/// replaced by ICU4C's different eager IllegalArgumentException.
/// # Safety
/// owner is this same live mutable index.
// API: M:android.icu.text.AlphabeticIndex#setMaxLabelCount(int)
#[no_mangle]
pub unsafe extern "C" fn native_icu_alphabetic_index_max(owner: *const c_void, count: i32) -> *mut c_void {
    if count <= 0 { return unpaired("AlphabeticIndex nonpositive Java max-label-count deferred branch is not paired").into_owned_handle(); }
    let owner = &*owner.cast::<AlphabeticIndex>();
    complete(checked(native_icu_alpha_cpp_max(owner.0.lock().unwrap().0.as_ptr(), count)))
}
/// Original addLabels(Locale), with the same ULocale conversion and shared initial-label set.
/// # Safety
/// owner and the original Locale borrow remain live synchronously.
// API: M:android.icu.text.AlphabeticIndex#addLabels(java.util.Locale...)
#[no_mangle]
pub unsafe extern "C" fn native_icu_alphabetic_index_add(owner: *const c_void, locale: *const c_void) -> *mut c_void {
    complete((|| {
        if locale.is_null() { return Err(native_throwable_sdk::null_pointer_failure()); }
        let locale = native_locale_client::LocaleValue::clone_borrowed(locale);
        let name = locale_name(&locale)?;
        checked(native_icu_alpha_cpp_add((*owner.cast::<AlphabeticIndex>()).0.lock().unwrap().0.as_ptr(), name.as_ptr()))
    })())
}
/// Original record-free immutable snapshot, not a global index/cache or APP engine copy.
/// # Safety
/// owner is live and output is uninitialized storage written only on success.
// API: M:android.icu.text.AlphabeticIndex#buildImmutableIndex()
#[no_mangle]
pub unsafe extern "C" fn native_icu_alphabetic_index_build(owner: *const c_void, output: *mut SharedReference) -> *mut c_void {
    complete((|| {
        let mut status = 0;
        let engine = native_icu_alpha_cpp_immutable((*owner.cast::<AlphabeticIndex>()).0.lock().unwrap().0.as_ptr(), &mut status);
        checked(status)?;
        let engine = NonNull::new(engine).ok_or_else(native_throwable_sdk::out_of_memory_failure)?;
        let reference = Reference::from_raw_parts(
            Arc::into_raw(Arc::new(ImmutableIndex(engine))).cast(), retain_immutable, release_immutable);
        output.write(SharedReference::from_owned(reference));
        Ok(())
    })())
}
/// ImmutableIndex.getBucketCount, including underflow/inflow/overflow.
/// # Safety
/// owner borrows a live immutable index.
// API: M:android.icu.text.AlphabeticIndex.ImmutableIndex#getBucketCount()
#[no_mangle]
pub unsafe extern "C" fn native_icu_alphabetic_index_count(owner: *const c_void) -> i32 {
    native_icu_alpha_cpp_count((*owner.cast::<ImmutableIndex>()).0.as_ptr())
}
/// ImmutableIndex.getBucketIndex on the actual shared collator and original UTF-16 name.
/// # Safety
/// owner/text/output are live for the declared synchronous spans.
// API: M:android.icu.text.AlphabeticIndex.ImmutableIndex#getBucketIndex(CharSequence)
#[no_mangle]
pub unsafe extern "C" fn native_icu_alphabetic_index_lookup(owner: *const c_void, text: *const u16,
    length: usize, output: *mut i32) -> *mut c_void {
    complete((|| {
        let length = i32::try_from(length).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        let mut status = 0;
        let index = native_icu_alpha_cpp_index((*owner.cast::<ImmutableIndex>()).0.as_ptr(), text, length, &mut status);
        checked(status)?;
        *output = index;
        Ok(())
    })())
}
/// Immutable getBucket(index)→Bucket.getLabel; invalid index is the original null bucket.
/// # Safety
/// owner is live; receive borrows text only until it returns and never unwinds.
// API: M:android.icu.text.AlphabeticIndex.ImmutableIndex#getBucket(int), M:android.icu.text.AlphabeticIndex.Bucket#getLabel()
#[no_mangle]
pub unsafe extern "C" fn native_icu_alphabetic_index_label(owner: *const c_void, index: i32,
    context: *mut c_void, receive: unsafe extern "C" fn(*mut c_void, *const u16, usize, bool)) {
    let mut text = std::ptr::null();
    let mut length = 0;
    let present = native_icu_alpha_cpp_label((*owner.cast::<ImmutableIndex>()).0.as_ptr(), index, &mut text, &mut length);
    receive(context, text, length as usize, present);
}
/// VersionInfo.ICU_VERSION.toString: the ICU4J packaged constant, not ICU4C's mutable default.
/// # Safety
/// receive borrows the fixed original UTF-16 String synchronously.
// API: F:android.icu.util.VersionInfo#ICU_VERSION, M:java.lang.Object#toString()
#[no_mangle]
pub unsafe extern "C" fn native_icu_version_info_string(context: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u16, usize)) {
    // VersionInfo.java ICU_VERSION=getInstance(72,1,0,0), four-field toString.
    let version: Vec<u16> = "72.1.0.0".to_utf16_vec();
    receive(context, version.as_ptr(), version.len());
}
