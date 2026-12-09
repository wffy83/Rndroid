// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/inputmethod/InputMethodSubtype.java
// Copyright (C) 2010 The Android Open Source Project

//! Android API operations on the same Framework subtype allocations.
use super::InputMethodSubtype;
use native_application_abi::Reference;
use native_input_method_subtype_client::{InputMethodSubtype as SdkSubtype, StringValue, SubtypeList, Text};
use std::{ffi::c_void, sync::Arc};

// API: M:android.view.inputmethod.InputMethodSubtype#getLocale(), M:android.view.inputmethod.InputMethodSubtype#getLanguageTag(), M:android.view.inputmethod.InputMethodSubtype#getMode(), M:android.view.inputmethod.InputMethodSubtype#getExtraValue()
unsafe extern "C" fn retain_subtype(data: *const c_void) { Arc::<InputMethodSubtype>::increment_strong_count(data.cast()); }
// API: M:android.view.inputmethod.InputMethodSubtype#getLocale(), M:android.view.inputmethod.InputMethodSubtype#getLanguageTag(), M:android.view.inputmethod.InputMethodSubtype#getMode(), M:android.view.inputmethod.InputMethodSubtype#getExtraValue()
unsafe extern "C" fn release_subtype(data: *const c_void) { Arc::<InputMethodSubtype>::decrement_strong_count(data.cast()); }
/// Same immutable subtype allocation, not a public field layout or a copied owner.
pub fn sdk_reference(value: Arc<InputMethodSubtype>) -> SdkSubtype {
    SdkSubtype { object: unsafe { Reference::from_raw_parts( Arc::into_raw(value).cast(),
        retain_subtype, release_subtype ) },
        text, flag, hash, equal, contains_extra, extra, name_res_id }
}
// API: C:android.view.inputmethod.InputMethodSubtype#<init>(int,int,String,String,String,boolean,boolean,int)
/// Allocates the original public eight-argument subtype and transfers its SDK lease.
/// # Safety
/// Present Text spans must remain readable for this call; output receives one owned reference.
#[no_mangle]
pub unsafe extern "C" fn native_input_method_subtype_sdk_new(name: i32, icon: i32, locale: Text,
    mode: Text, extra: Text, auxiliary: bool, implicit: bool, id: i32,
    output: *mut SdkSubtype) -> *mut c_void {
    output.write(sdk_reference(InputMethodSubtype::new(name, icon, locale.borrowed(),
        mode.borrowed(), extra.borrowed(), auxiliary, implicit, id)));
    std::ptr::null_mut()
}
/// # Safety
/// value is an unchanged original SDK reference issued by this owner, borrowed for this call.
pub unsafe fn retain_sdk_subtype(value: &SdkSubtype) -> Arc<InputMethodSubtype> {
    let data = value.object.as_ptr().cast::<InputMethodSubtype>();
    Arc::increment_strong_count(data); Arc::from_raw(data)
}
// API: M:android.view.inputmethod.InputMethodSubtype#getLocale(), M:android.view.inputmethod.InputMethodSubtype#getLanguageTag(), M:android.view.inputmethod.InputMethodSubtype#getMode(), M:android.view.inputmethod.InputMethodSubtype#getExtraValue(), M:android.view.inputmethod.InputMethodSubtype#getExtraValueOf(String), M:android.view.inputmethod.InputMethodInfo#getId(), M:android.view.inputmethod.InputMethodInfo#getPackageName()
unsafe extern "C" fn retain_text(data: *const c_void) {
    if !data.is_null() { Arc::<Vec<u16>>::increment_strong_count(data.cast()); }
}
// API: M:android.view.inputmethod.InputMethodSubtype#getLocale(), M:android.view.inputmethod.InputMethodSubtype#getLanguageTag(), M:android.view.inputmethod.InputMethodSubtype#getMode(), M:android.view.inputmethod.InputMethodSubtype#getExtraValue(), M:android.view.inputmethod.InputMethodSubtype#getExtraValueOf(String), M:android.view.inputmethod.InputMethodInfo#getId(), M:android.view.inputmethod.InputMethodInfo#getPackageName()
unsafe extern "C" fn release_text(data: *const c_void) {
    if !data.is_null() { Arc::<Vec<u16>>::decrement_strong_count(data.cast()); }
}
/// C-shaped immutable String result; original Java units survive without APP Rust ABI reads.
pub fn sdk_string(value: Option<Vec<u16>>) -> StringValue {
    let (data, text) = match value {
        Some(value) => { let value = Arc::new(value);
            let text = Text::new(Some(&value)); (Arc::into_raw(value).cast(), text) },
        None => (std::ptr::null(), Text::new(None)),
    };
    StringValue { object: unsafe { Reference::from_raw_parts(data, retain_text, release_text) }, text }
}
// API: M:android.view.inputmethod.InputMethodSubtype#getLocale(), M:android.view.inputmethod.InputMethodSubtype#getLanguageTag(), M:android.view.inputmethod.InputMethodSubtype#getMode(), M:android.view.inputmethod.InputMethodSubtype#getExtraValue()
unsafe extern "C" fn text(data: *const c_void, field: u32) -> StringValue {
    let subtype = &*data.cast::<InputMethodSubtype>();
    sdk_string(match field { 0 => subtype.nullable_locale(), 1 => Some(subtype.values().language_tag),
        2 => subtype.nullable_mode(), 3 => subtype.nullable_extra_value(),
        _ => unreachable!("owner-issued subtype String SDK slot") }.map(<[u16]>::to_vec))
}
// API: M:android.view.inputmethod.InputMethodSubtype#isAuxiliary(), M:android.view.inputmethod.InputMethodSubtype#overridesImplicitlyEnabledSubtype(), M:android.view.inputmethod.InputMethodSubtype#isAsciiCapable()
unsafe extern "C" fn flag(data: *const c_void, field: u32) -> bool {
    let value = (*data.cast::<InputMethodSubtype>()).values();
    match field { 0 => value.auxiliary, 1 => value.overrides_implicitly_enabled,
        2 => value.ascii_capable, _ => unreachable!("owner-issued subtype Boolean SDK slot") }
}
// API: M:java.lang.Object#hashCode()
unsafe extern "C" fn hash(data: *const c_void) -> i32 { (*data.cast::<InputMethodSubtype>()).hash_code() }
// API: M:android.view.inputmethod.InputMethodSubtype#getNameResId()
unsafe extern "C" fn name_res_id(data: *const c_void) -> i32 {
    (*data.cast::<InputMethodSubtype>()).values().name_resource_id
}
// API: M:java.lang.Object#equals(Object)
unsafe extern "C" fn equal(data: *const c_void, other: *const c_void, output: *mut bool) -> *mut c_void {
    match (*data.cast::<InputMethodSubtype>()).equals(other.cast::<InputMethodSubtype>().as_ref()) {
        Ok(value) => { output.write(value); std::ptr::null_mut() }, Err(error) => error.into_owned_handle(),
    }
}
// API: M:android.view.inputmethod.InputMethodSubtype#containsExtraValueKey(String)
unsafe extern "C" fn contains_extra(data: *const c_void, key: Text, output: *mut bool) -> *mut c_void {
    match (*data.cast::<InputMethodSubtype>()).contains_extra_value_key_utf16(key.borrowed()) {
        Ok(value) => { output.write(value); std::ptr::null_mut() }, Err(error) => error.into_owned_handle(),
    }
}
// API: M:android.view.inputmethod.InputMethodSubtype#getExtraValueOf(String)
unsafe extern "C" fn extra(data: *const c_void, key: Text, output: *mut StringValue) -> *mut c_void {
    match (*data.cast::<InputMethodSubtype>()).extra_value_of_utf16(key.borrowed()) {
        Ok(value) => { output.write(sdk_string(value)); std::ptr::null_mut() }, Err(error) => error.into_owned_handle(),
    }
}
struct List {
    _values: Vec<Option<SdkSubtype>>,
    items: Vec<*const SdkSubtype>,
}
// The immutable pointers refer into _values' fixed backing allocation; every subtype retains its
// same thread-safe Framework object. Neither backing vector can change after publication.
unsafe impl Send for List {}
unsafe impl Sync for List {}
// API: M:android.view.inputmethod.InputMethodManager#getEnabledInputMethodSubtypeList(android.view.inputmethod.InputMethodInfo,boolean)
unsafe extern "C" fn retain_list(data: *const c_void) { if !data.is_null() { Arc::<List>::increment_strong_count(data.cast()); } }
// API: M:android.view.inputmethod.InputMethodManager#getEnabledInputMethodSubtypeList(android.view.inputmethod.InputMethodInfo,boolean)
unsafe extern "C" fn release_list(data: *const c_void) { if !data.is_null() { Arc::<List>::decrement_strong_count(data.cast()); } }
/// Adapts only the returned List representation. Elements retain their original subtype objects.
pub fn sdk_list(values: Option<Vec<Option<Arc<InputMethodSubtype>>>>) -> SubtypeList {
    if let Some(values) = values {
        let values: Vec<_> = values.into_iter().map(|value| value.map(sdk_reference)).collect();
        let items: Vec<_> = values.iter().map(|value| value.as_ref().map_or(std::ptr::null(), |v| v as *const SdkSubtype)).collect();
        let list = Arc::new(List { _values: values, items });
        SubtypeList { items: list.items.as_ptr(), len: list.items.len(), present: true,
            object: unsafe { Reference::from_raw_parts(Arc::into_raw(list).cast(), retain_list, release_list) } }
    } else {
        SubtypeList { items: std::ptr::null(), len: 0, present: false,
            object: unsafe { Reference::from_raw_parts(std::ptr::null(), retain_list, release_list) } }
    }
}
