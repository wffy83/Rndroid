// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/LocaleList.java
//   Copyright (C) 2015 The Android Open Source Project

//! LocaleList's shared default/adjusted-default construction and mutation.
#![deny(warnings)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_locale_list;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_locale_client::LocaleValue;
#[cfg(native_framework_libcore)]
use crate::native_locale_value;
use native_handler_runtime::CallbackFailure;
pub mod parcel;
use once_cell::sync::Lazy;
use std::ffi::{c_char, c_void, CString};
use std::sync::{Arc, Mutex};

#[cfg(native_framework_libcore)]
type ListLocale = Arc<native_locale_value::Locale>;
#[cfg(not(native_framework_libcore))]
type ListLocale = LocaleValue;

// Original mList plus its constructor-cached immutable mStringRepresentation.
struct LocaleList(Vec<ListLocale>, Arc<Vec<u16>>);
static EMPTY_STRING: Lazy<Arc<Vec<u16>>> = Lazy::new(|| Arc::new(Vec::new()));

fn fields_failure(error: native_locale_client::FieldsError) -> CallbackFailure {
    match error {
        native_locale_client::FieldsError::Allocation => native_throwable_sdk::out_of_memory_failure(),
        other => CallbackFailure::new(other),
    }
}
#[cfg(native_framework_libcore)]
fn retain_locale(value: &LocaleValue) -> ListLocale {
    // The original Locale SDK lease owns a boxed Arc from this same owner.
    unsafe { Arc::clone(&*value.as_raw().cast::<ListLocale>()) }
}

#[cfg(not(native_framework_libcore))]
fn retain_locale(value: &LocaleValue) -> ListLocale {
    value.clone()
}

#[cfg(native_framework_libcore)]
fn locale_sdk_value(locale: ListLocale) -> LocaleValue {
    // Transfer one reference to the same locale for a real SDK consumer.
    unsafe { LocaleValue::from_owned(native_locale_value::Locale::into_owned_handle(locale)) }
}

#[cfg(not(native_framework_libcore))]
fn locale_sdk_value(locale: ListLocale) -> LocaleValue {
    locale
}

fn language_tag_units(locale: &ListLocale) -> Result<Vec<u16>, CallbackFailure> {
    #[cfg(native_framework_libcore)]
    {
        let tag = CString::new(locale.to_language_tag()).expect("ASCII Locale tag");
        let bytes = tag.as_bytes();
        if !bytes.is_ascii() {
            return Err(fields_failure(native_locale_client::FieldsError::OwnerProtocol));
        }
        let mut units = Vec::new();
        units.try_reserve_exact(bytes.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        units.extend(bytes.iter().copied().map(u16::from));
        Ok(units)
    }
    #[cfg(not(native_framework_libcore))]
    {
        locale.language_tag_units_classified().map_err(fields_failure)
    }
}

fn cached_tags(values: &[ListLocale]) -> Result<Arc<Vec<u16>>, CallbackFailure> {
    let mut string = Vec::new();
    for (index, locale) in values.iter().enumerate() {
        let tag = language_tag_units(locale)?;
        string.try_reserve(tag.len() + usize::from(index + 1 < values.len()))
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        string.extend_from_slice(&tag);
        if index + 1 < values.len() { string.push(44); }
    }
    Ok(if string.is_empty() { EMPTY_STRING.clone() } else { Arc::new(string) })
}
fn from_values(input: &[ListLocale]) -> Result<Arc<LocaleList>, CallbackFailure> {
    if input.is_empty() { return Ok(Arc::new(LocaleList(Vec::new(), EMPTY_STRING.clone()))); }
    let mut values = Vec::new();
    let mut string = Vec::new();
    for (index, locale) in input.iter().enumerate() {
        if values.contains(locale) { continue; }
        let locale = locale.clone();
        values.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        values.push(locale);
        let tag = language_tag_units(values.last().expect("original just-appended Locale"))?;
        string.try_reserve(tag.len() + usize::from(index + 1 < input.len()))
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        string.extend_from_slice(&tag);
        // Original INPUT index, not de-duplicated output index. A repeated last
        // item leaves an earlier comma (en,en -> cached "en,").
        if index + 1 < input.len() { string.push(44); }
    }
    Ok(Arc::new(LocaleList(values, Arc::new(string))))
}
fn from_tags(input: Option<&[u16]>) -> Result<Arc<LocaleList>, CallbackFailure> {
    let input = match input { Some(input) if !input.is_empty() => input, _ => return Ok(EMPTY.clone()) };
    let mut tokens = Vec::new();
    tokens.try_reserve_exact(input.iter().filter(|unit| **unit == 44).count() + 1)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    tokens.extend(input.split(|unit| *unit == 44));
    while tokens.last().map_or(false, |token| token.is_empty()) { tokens.pop(); }
    let mut values = Vec::new();
    values.try_reserve_exact(tokens.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    for token in tokens {
        #[cfg(native_framework_libcore)]
        let locale = Arc::new(crate::native_core_locale::parse_language_tag(token));
        #[cfg(not(native_framework_libcore))]
        let locale = LocaleValue::for_language_tag(token);
        values.push(locale);
    }
    // Even nonempty "," with zero split tokens creates a NEW empty list.
    from_values(&values)
}
fn retain(list: Arc<LocaleList>) -> *mut c_void { Box::into_raw(Box::new(list)).cast() }
fn default_failure(mut error: native_locale_client::DefaultError) -> CallbackFailure {
    if let Some(readout) = error.exception_readout() {
        if let Some(original) = error.take_original_failure() {
            return unsafe { CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
                error: native_thread_abi::Failure { payload: original.payload, destroy: original.destroy,
                    describe: original.describe }, thread_death: readout.operations.thread_death,
                print_stack: readout.operations.print_stack, readout,
            }) };
        }
    }
    CallbackFailure::new(error)
}

/// Original ordered LocaleList.get values for a same-platform Framework caller.
/// Each element retains its actual immutable Locale; tags/defaults are not reconstructed.
/// # Safety
/// The caller keeps the original LocaleList SDK lease live throughout this read.
pub unsafe fn retained_locales(value: *const c_void) -> Vec<LocaleValue> {
    (&*value.cast::<Arc<LocaleList>>()).0.iter().cloned().map(locale_sdk_value).collect()
}

/// Same original toLanguageTags String allocation. Native same-Frame consumers
/// use this cached constructor field, never deduplicate/join tags at read time.
pub fn cached_language_tags(value: &native_locale_list_client::LocaleList) -> Arc<Vec<u16>> {
    // SAFETY: The SDK value keeps its immutable same-owner handle live.
    unsafe { (&*value.borrow_owner().cast::<Arc<LocaleList>>()).1.clone() }
}

/// Borrows the constructor-cached toLanguageTags String without rebuilding tags.
/// # Safety
/// The LocaleList and synchronous receiver/output stay live through this call.
// API: M:android.os.LocaleList#toLanguageTags()
#[no_mangle]
pub unsafe extern "C" fn native_locale_list_to_language_tags(value:*const c_void,
    output:*mut c_void,receive:unsafe extern "C" fn(*mut c_void,*const u16,usize)) {
    let value=&*value.cast::<Arc<LocaleList>>();
    receive(output,value.1.as_ptr(),value.1.len());
}

/// Same immutable LocaleList allocation retained for a same-platform Rust call.
/// This is only a lease, not a cloned list/default state or an APP SDK object.
pub struct RetainedLocaleList(Arc<LocaleList>);

/// Retain the SDK value's SAME owner allocation without calling the C SDK.
/// The borrowed SDK handle stays live during this original-owner Arc retention.
pub fn retain_same_list(value: &native_locale_list_client::LocaleList) -> RetainedLocaleList {
    // Same owner knows its boxed Arc representation; no object crosses an ABI.
    RetainedLocaleList(unsafe { Arc::clone(&*value.borrow_owner().cast::<Arc<LocaleList>>()) })
}

impl PartialEq for RetainedLocaleList {
    fn eq(&self, other: &Self) -> bool { list_equals(&self.0, &other.0, false) }
}
impl Eq for RetainedLocaleList {}

fn list_equals(left: &Arc<LocaleList>, right: &Arc<LocaleList>, first_only: bool) -> bool {
    Arc::ptr_eq(left, right) || if first_only {
        left.0.first() == right.0.first()
    } else {
        left.0 == right.0
    }
}

// LocaleList.sEmptyLocaleList. It is independent of the mutable process-default state.
static EMPTY: Lazy<Arc<LocaleList>> = Lazy::new(|| Arc::new(LocaleList(Vec::new(), EMPTY_STRING.clone())));

/// Configuration.fixUpLocaleList's original one-Locale constructor. Retain the
/// supplied immutable Locale, not a language-tag reconstruction or process default.
/// This same-Framework Rust call introduces no separate exported ABI or state.
pub fn singleton(locale: &LocaleValue) -> Result<native_locale_list_client::LocaleList, CallbackFailure> {
    let locale = retain_locale(locale);
    let handle = retain(from_values(std::slice::from_ref(&locale))?);
    // Same owner handle transfers once, rather than retain/release a temporary.
    Ok(unsafe { native_locale_list_client::LocaleList::from_owned_handle(
        std::ptr::NonNull::new_unchecked(handle)) })
}

/// Acquires the original immutable empty-list singleton, without reading Locale defaults.
#[no_mangle]
pub extern "C" fn native_locale_list_empty_acquire() -> *mut c_void {
    Box::into_raw(Box::new(Arc::clone(&EMPTY))).cast()
}

/// Original LocaleList.toString, distinct from its cached language-tag representation.
/// # Safety
/// The list and synchronous receiver are live; receiver does not unwind.
// API: M:java.lang.Object#toString()
#[no_mangle]
pub unsafe extern "C" fn native_locale_list_to_string(value: *const c_void,
    context: *mut c_void, receive: unsafe extern "C" fn(*mut c_void, *const u16, usize)) -> *mut c_void {
    let result = (|| {
        let list = &(&*value.cast::<Arc<LocaleList>>()).0;
        let mut text = Vec::new();
        text.try_reserve(2).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        text.push(91);
        for (index, locale) in list.iter().enumerate() {
            #[cfg(native_framework_libcore)]
            let item = locale.locale_string();
            #[cfg(not(native_framework_libcore))]
            let item = locale.locale_string().map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            text.try_reserve(item.len() + 2).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            text.extend_from_slice(&item);
            if index + 1 < list.len() { text.push(44); }
        }
        text.push(93);
        Ok::<_, CallbackFailure>(text)
    })();
    match result {
        Ok(text) => { receive(context, text.as_ptr(), text.len()); std::ptr::null_mut() },
        Err(error) => error.into_owned_handle(),
    }
}

/// LocaleList.forLanguageTags: Java split(",") discards trailing empty tokens, then its
/// varargs constructor drops repeated Locale values while preserving first occurrence.
/// # Safety
/// A non-null input points to `length` UTF-16 units live through this synchronous call.
/// output is a live exclusive owner-handle slot, written only after success.
#[no_mangle]
pub unsafe extern "C" fn native_locale_list_for_language_tags(
    input: *const u16, length: usize, output: *mut *mut c_void,
) -> *mut c_void {
    let input = if input.is_null() { None } else { Some(std::slice::from_raw_parts(input, length)) };
    match from_tags(input) {
        Ok(value) => { output.write(retain(value)); std::ptr::null_mut() }
        Err(error) => error.into_owned_handle(),
    }
}

/// Retains the same immutable list, not a reconstructed list of language tags.
/// # Safety
/// Value must be a live list handle; the returned handle must be released once.
#[no_mangle]
pub unsafe extern "C" fn native_locale_list_retain(value: *const c_void) -> *mut c_void {
    Box::into_raw(Box::new(Arc::clone(&*value.cast::<Arc<LocaleList>>()))).cast()
}

/// Original LocaleList.size; no tag conversion or default-list refresh occurs.
/// # Safety
/// Value must be a live retained list handle.
#[no_mangle]
pub unsafe extern "C" fn native_locale_list_size(value: *const c_void) -> usize {
    (&*value.cast::<Arc<LocaleList>>()).0.len()
}

/// Original ordered `LocaleList.hashCode`, used as part of Configuration's key hash.
/// # Safety
/// Value must be a live retained list handle.
#[no_mangle]
pub unsafe extern "C" fn native_locale_list_hash(value: *const c_void) -> i32 {
    (&*value.cast::<Arc<LocaleList>>()).0.iter().fold(1_i32, |hash, locale| {
        #[cfg(native_framework_libcore)]
        let value = locale.java_hash_code();
        #[cfg(not(native_framework_libcore))]
        let value = locale.hash_code();
        hash.wrapping_mul(31).wrapping_add(value)
    })
}

/// Retains the first original Locale, as Configuration.locale does; no tag reconstruction.
/// # Safety
/// Value must be a live retained LocaleList handle; non-null result transfers one retention.
#[no_mangle]
pub unsafe extern "C" fn native_locale_list_first_locale(value: *const c_void) -> *mut c_void {
    match (&*value.cast::<Arc<LocaleList>>()).0.first() {
        Some(locale) => locale_sdk_value(locale.clone()).into_raw(),
        None => std::ptr::null_mut(),
    }
}

/// Original LocaleList.get(int), retaining the same immutable Locale object.
/// Negative or out-of-range indexes return null, as the original public API does.
///
/// # Safety
/// `value` is a live borrowed list handle. A non-null result transfers one
/// Locale retention, released through the existing Locale SDK.
// API: M:android.os.LocaleList#get(int)
#[no_mangle]
pub unsafe extern "C" fn native_locale_list_get(
    value: *const c_void, index: i32,
) -> *mut c_void {
    if index < 0 {
        return std::ptr::null_mut();
    }
    match (&*value.cast::<Arc<LocaleList>>()).0.get(index as usize) {
        Some(locale) => locale_sdk_value(locale.clone()).into_raw(),
        None => std::ptr::null_mut(),
    }
}

/// Ordered Locale.equals comparison, optionally restricted to the first Locale.
/// # Safety
/// Both values must be live retained list handles.
#[no_mangle]
pub unsafe extern "C" fn native_locale_list_equal(
    left: *const c_void, right: *const c_void, first_only: bool,
) -> bool {
    let left = &*left.cast::<Arc<LocaleList>>();
    let right = &*right.cast::<Arc<LocaleList>>();
    list_equals(left, right, first_only)
}

impl LocaleList {
    fn prepend(locale: &ListLocale, other: Option<&Self>) -> Result<Self, CallbackFailure> {
        let mut values = vec![locale.clone()];
        if let Some(other) = other {
            values.extend(other.0.iter().filter(|value| *value != locale).cloned());
        }
        let string = cached_tags(&values)?;
        Ok(Self(values, string))
    }
}

struct Defaults {
    last_locale: Option<ListLocale>,
    last_explicit: Option<Arc<LocaleList>>,
    default: Option<Arc<LocaleList>>,
    adjusted: Option<Arc<LocaleList>>,
}

static DEFAULTS: Mutex<Defaults> = Mutex::new(Defaults {
    last_locale: None,
    last_explicit: None,
    default: None,
    adjusted: None,
});

fn default_list() -> Result<Option<Arc<LocaleList>>, CallbackFailure> {
    // Preserve Locale.getDefault before LocaleList.sLock, not a tag-based or nested-lock lookup.
    let locale = LocaleValue::default_value().map_err(default_failure)?;
    #[cfg(native_framework_libcore)]
    let locale = *unsafe { Box::from_raw(locale.into_raw().cast::<ListLocale>()) };
    let mut state = DEFAULTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if state.last_locale.as_ref() != Some(&locale) {
        state.last_locale = Some(locale.clone());
        if let Some(default) = &state.default {
            if default.0.first() == Some(&locale) {
                return Ok(Some(Arc::clone(default)));
            }
        }
        let list = Arc::new(LocaleList::prepend(&locale, state.last_explicit.as_deref())?);
        state.default = Some(Arc::clone(&list));
        state.adjusted = Some(list);
    }
    // Original constructor failure may have committed last_locale but not
    // default. Its next unchanged-locale read returns the actual null field.
    Ok(state.default.clone())
}

/// Retains the original default or adjusted-default list; the caller must release the handle.
/// # Safety
/// output is a live exclusive slot. Successful original null fields are written
/// as null, not made into an owner-protocol error or a fabricated empty list.
#[no_mangle]
pub unsafe extern "C" fn native_locale_list_default_acquire(adjusted: bool,
    output: *mut *mut c_void) -> *mut c_void {
    let result: Result<Option<Arc<LocaleList>>, CallbackFailure> = (|| {
        let default = default_list()?;
        if adjusted {
            Ok(DEFAULTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .adjusted.clone())
        } else { Ok(default) }
    })();
    match result { Ok(value) => { output.write(value.map_or(std::ptr::null_mut(), retain)); std::ptr::null_mut() },
        Err(error) => error.into_owned_handle() }
}

// Original setDefault field assignment precedes Locale.setDefault; constructor
// failure when prepending leaves earlier last-explicit/default fields committed.
fn set_default_list(list: Arc<LocaleList>, index: i32) -> Result<(), CallbackFailure> {
    if list.0.is_empty() { return Err(native_throwable_sdk::illegal_argument_message(Some(
        &"locales is empty".to_utf16_vec()))); }
    let locale = if index < 0 { None } else { list.0.get(index as usize).cloned() };
    let mut state = DEFAULTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    state.last_locale = locale.clone();
    let locale = locale.ok_or_else(|| native_throwable_sdk::null_pointer_message(Some(
        &"Can't set default locale to NULL".to_utf16_vec())))?;
    #[cfg(native_framework_libcore)]
    let result = match crate::native_core_locale::set_process_default(&locale) {
        0 => Ok(()),
        code => Err(code),
    };
    #[cfg(not(native_framework_libcore))]
    let result = locale.set_default();
    result.map_err(|code| default_failure(native_locale_client::DefaultError::from_codes(code, 0)))?;
    state.last_explicit = Some(list.clone());
    state.default = Some(list.clone());
    state.adjusted = Some(if index == 0 { list } else { Arc::new(LocaleList::prepend(&locale, Some(&list))?) });
    Ok(())
}

/// Original nullable list, signed index and owned failure; no default-state copy.
/// # Safety
/// value is null or a live retained owner list, borrowed throughout this call.
#[no_mangle]
pub unsafe extern "C" fn native_locale_list_set_default(value: *const c_void, index: i32) -> *mut c_void {
    let result = if value.is_null() { Err(native_throwable_sdk::null_pointer_message(Some(
        &"locales is null".to_utf16_vec()))) }
        else { set_default_list((&*value.cast::<Arc<LocaleList>>()).clone(), index) };
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Same original preferred-locale search or prepend, retaining exact list identity.
/// # Safety
/// Both values are live borrowed owner handles. No raw handle escapes this call.
#[no_mangle]
pub unsafe extern "C" fn native_locale_list_set_default_for_preferred(
    value: *const c_void, preferred: *const c_void) -> *mut c_void {
    let result = (|| {
        if value.is_null() || preferred.is_null() { return Err(native_throwable_sdk::null_pointer_failure()); }
        let list = (&*value.cast::<Arc<LocaleList>>()).clone();
        #[cfg(native_framework_libcore)]
        let preferred = Arc::clone(&*preferred.cast::<ListLocale>());
        #[cfg(not(native_framework_libcore))]
        let preferred = LocaleValue::clone_borrowed(preferred);
        if let Some(index) = list.0.iter().position(|locale| locale == &preferred) {
            set_default_list(list, index as i32)
        } else { set_default_list(Arc::new(LocaleList::prepend(&preferred, Some(&list))?), 0) }
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Tests the first original Locale value against Locale.ROOT.
///
/// # Safety
/// A non-null pointer must be a live list handle from this owner.
#[no_mangle]
pub unsafe extern "C" fn native_locale_list_first_is_root(value: *const c_void) -> bool {
    !value.is_null()
        && (&*value.cast::<Arc<LocaleList>>())
            .0
            .first()
            .is_some_and(|locale| {
                #[cfg(native_framework_libcore)]
                { locale.as_ref() == &native_locale_value::Locale::default() }
                #[cfg(not(native_framework_libcore))]
                { locale.is_root() }
            })
}

/// Releases one owned list retention handle.
///
/// # Safety
/// A non-null pointer must be an unreleased handle acquired from this owner.
#[no_mangle]
pub unsafe extern "C" fn native_locale_list_release(value: *mut c_void) {
    if !value.is_null() {
        drop(Box::from_raw(value.cast::<Arc<LocaleList>>()));
    }
}

/// Borrows the retained list's tags for a synchronous callback without holding the owner lock.
///
/// # Safety
/// The value and callback/context must remain valid; the callback must not retain the pointers.
#[no_mangle]
pub unsafe extern "C" fn native_locale_list_tags(
    value: *const c_void,
    callback: Option<unsafe extern "C" fn(*mut c_void, *const *const c_char, usize) -> bool>,
    context: *mut c_void,
) -> bool {
    if value.is_null() {
        return false;
    }
    let Some(callback) = callback else { return false };
    let list = &*value.cast::<Arc<LocaleList>>();
    #[cfg(native_framework_libcore)]
    let tags: Vec<_> = list.0.iter().map(|locale| {
        CString::new(locale.to_language_tag()).expect("ASCII Locale tag")
    }).collect();
    #[cfg(not(native_framework_libcore))]
    let tags = {
        let tags = list.0.iter().map(|locale| {
            locale.language_tag().map_err(|_| ()).and_then(|tag| CString::new(tag).map_err(|_| ()))
        }).collect::<Result<Vec<_>, _>>();
        let Ok(tags) = tags else { return false };
        tags
    };
    let pointers = tags.iter().map(|tag| tag.as_ptr()).collect::<Vec<_>>();
    // The retained immutable list and all temporary strings outlive the unlocked callback.
    callback(context, pointers.as_ptr(), pointers.len())
}
