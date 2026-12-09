// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Info operations/lifetimes for the Android SDK, not an APP business copy.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::InputMethodInfo;
use native_application_abi::Reference;
use native_input_method_info_client::{InputMethodInfo as SdkInfo, InfoList};
use native_input_method_subtype_client::{InputMethodSubtype as SdkSubtype, StringValue};
use std::{ffi::c_void, sync::Arc};
// API: M:android.view.inputmethod.InputMethodManager#getInputMethodList(), M:android.view.inputmethod.InputMethodManager#getEnabledInputMethodList()
unsafe extern "C" fn retain(data: *const c_void) { Arc::<InputMethodInfo>::increment_strong_count(data.cast()); }
// API: M:android.view.inputmethod.InputMethodManager#getInputMethodList(), M:android.view.inputmethod.InputMethodManager#getEnabledInputMethodList()
unsafe extern "C" fn release(data: *const c_void) { Arc::<InputMethodInfo>::decrement_strong_count(data.cast()); }
/// Transfers one same-object Info lease to its stateless Android SDK capability.
pub fn sdk_reference(value: Arc<InputMethodInfo>) -> SdkInfo {
    SdkInfo { object: unsafe { Reference::from_raw_parts(Arc::into_raw(value).cast(), retain, release) },
        id, package, count, subtype, equal, service_uid }
}
/// # Safety
/// The borrowed Info SDK reference was issued by this original Framework owner.
pub unsafe fn borrowed_sdk_info(value: &SdkInfo) -> &InputMethodInfo {
    &*value.object.as_ptr().cast::<InputMethodInfo>()
}
// API: M:android.view.inputmethod.InputMethodInfo#getId()
unsafe extern "C" fn id(data: *const c_void) -> StringValue {
    crate::native_input_method_subtype::sdk_string((*data.cast::<InputMethodInfo>()).id_utf16())
}
// API: M:android.view.inputmethod.InputMethodInfo#getPackageName()
unsafe extern "C" fn package(data: *const c_void) -> StringValue {
    crate::native_input_method_subtype::sdk_string(Some((*data.cast::<InputMethodInfo>()).package_name().to_utf16_vec()))
}
// API: M:android.view.inputmethod.InputMethodInfo#getServiceInfo(), F:android.content.pm.ApplicationInfo#uid
unsafe extern "C" fn service_uid(data: *const c_void) -> i32 {
    (*data.cast::<InputMethodInfo>()).service().service.uid
}
// API: M:android.view.inputmethod.InputMethodInfo#getSubtypeCount()
unsafe extern "C" fn count(data: *const c_void) -> i32 { (*data.cast::<InputMethodInfo>()).subtype_count() }
// API: M:android.view.inputmethod.InputMethodInfo#getSubtypeAt(int)
unsafe extern "C" fn subtype(data: *const c_void, index: i32, output: *mut SdkSubtype,
    present: *mut bool) -> *mut c_void {
    match (*data.cast::<InputMethodInfo>()).subtype_at(index) {
        Ok(value) => { present.write(value.is_some());
            if let Some(value) = value { output.write(crate::native_input_method_subtype::sdk_reference(value)); }
            std::ptr::null_mut() },
        Err(error) => error.into_owned_handle(),
    }
}
// API: M:java.lang.Object#equals(Object)
unsafe extern "C" fn equal(data: *const c_void, other: *const c_void, output: *mut bool) -> *mut c_void {
    match (*data.cast::<InputMethodInfo>()).equals_info(other.cast::<InputMethodInfo>().as_ref()) {
        Ok(value) => { output.write(value); std::ptr::null_mut() }, Err(error) => error.into_owned_handle(),
    }
}
struct List { _values: Vec<Option<SdkInfo>>, items: Vec<*const SdkInfo> }
unsafe impl Send for List {}
unsafe impl Sync for List {}
// API: M:android.view.inputmethod.InputMethodManager#getInputMethodList(), M:android.view.inputmethod.InputMethodManager#getEnabledInputMethodList()
unsafe extern "C" fn retain_list(data: *const c_void) { if !data.is_null() { Arc::<List>::increment_strong_count(data.cast()); } }
// API: M:android.view.inputmethod.InputMethodManager#getInputMethodList(), M:android.view.inputmethod.InputMethodManager#getEnabledInputMethodList()
unsafe extern "C" fn release_list(data: *const c_void) { if !data.is_null() { Arc::<List>::decrement_strong_count(data.cast()); } }
/// Publishes the nullable original result list while retaining every same Info object.
pub fn sdk_list(values: Option<Vec<Option<Arc<InputMethodInfo>>>>) -> InfoList {
    if let Some(values) = values {
        let values: Vec<_> = values.into_iter().map(|v| v.map(sdk_reference)).collect();
        let items: Vec<_> = values.iter().map(|v| v.as_ref().map_or(std::ptr::null(), |v| v as *const SdkInfo)).collect();
        let value = Arc::new(List { _values: values, items });
        InfoList { items: value.items.as_ptr(), len: value.items.len(), present: true,
            object: unsafe { Reference::from_raw_parts(Arc::into_raw(value).cast(), retain_list, release_list) } }
    } else {
        InfoList { items: std::ptr::null(), len: 0, present: false,
            object: unsafe { Reference::from_raw_parts(std::ptr::null(), retain_list, release_list) } }
    }
}
