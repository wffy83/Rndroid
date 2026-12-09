// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SDK operations keep the complete original cached IMM Instance, not only its owner facet.
use super::InputMethodManager;
use native_application_abi::Reference;
use crate::native_input_method_manager_reference::InputMethodManagerReference;
use native_input_method_manager_client::InputMethodManager as SdkManager;
use native_input_method_info_client::{InputMethodInfo as SdkInfo, InfoList};
use native_input_method_subtype_client::{InputMethodSubtype as SdkSubtype, SubtypeList, Text};
use std::{ffi::c_void, sync::Arc};
// API: M:android.content.Context#getSystemService(String)
unsafe extern "C" fn retain(data: *const c_void) { Arc::<InputMethodManagerReference>::increment_strong_count(data.cast()); }
// API: M:android.content.Context#getSystemService(String)
unsafe extern "C" fn release(data: *const c_void) { Arc::<InputMethodManagerReference>::decrement_strong_count(data.cast()); }
pub(super) fn reference(value: &InputMethodManagerReference) -> SdkManager {
    let value = Arc::new(value.clone());
    SdkManager { object: unsafe { Reference::from_raw_parts(Arc::into_raw(value).cast(), retain, release) },
        list, current, additional, enabled_subtypes, shortcut, hide }
}
extern "C" { fn AIBinder_incStrong(value: *mut binder::unstable_api::AIBinder); }
// API: M:android.view.inputmethod.InputMethodManager#hideSoftInputFromWindow(android.os.IBinder,int)
unsafe extern "C" fn hide(data: *const c_void, window: *mut c_void, flags: i32, output: *mut bool) -> *mut c_void {
    let window = if window.is_null() { None } else {
        AIBinder_incStrong(window.cast());
        binder::unstable_api::new_spibinder(window.cast())
    };
    match owner(data).hide_soft_input_from_window(window, flags) {
        Ok(value) => { output.write(value); std::ptr::null_mut() },
        Err(error) => error.into_owned_handle(),
    }
}
unsafe fn owner(data: *const c_void) -> Arc<InputMethodManager> {
    InputMethodManager::from_reference(&*data.cast::<InputMethodManagerReference>())
}
// API: M:android.view.inputmethod.InputMethodManager#getInputMethodList(), M:android.view.inputmethod.InputMethodManager#getEnabledInputMethodList()
unsafe extern "C" fn list(data: *const c_void, enabled: bool, output: *mut InfoList) -> *mut c_void {
    let same = owner(data);
    match if enabled { same.enabled_input_method_list() } else { same.input_method_list() } {
        Ok(value) => { output.write(crate::native_input_method_info::sdk_list(value)); std::ptr::null_mut() },
        Err(error) => error.into_owned_handle(),
    }
}
// API: M:android.view.inputmethod.InputMethodManager#getCurrentInputMethodSubtype()
unsafe extern "C" fn current(data: *const c_void, output: *mut SdkSubtype, present: *mut bool) -> *mut c_void {
    match owner(data).current_input_method_subtype() {
        Ok(value) => { present.write(value.is_some());
            if let Some(value) = value { output.write(crate::native_input_method_subtype::sdk_reference(value)); }
            std::ptr::null_mut() },
        Err(error) => error.into_owned_handle(),
    }
}
// API: M:android.view.inputmethod.InputMethodManager#setAdditionalInputMethodSubtypes(String,android.view.inputmethod.InputMethodSubtype[])
unsafe extern "C" fn additional(data: *const c_void, id: Text, values: *const *const SdkSubtype,
    len: usize, present: bool) -> *mut c_void {
    let values = if present {
        let values = if len == 0 { &[] } else { std::slice::from_raw_parts(values, len) };
        Some(values.iter().map(|v| v.as_ref().map(|v| crate::native_input_method_subtype::retain_sdk_subtype(v))).collect::<Vec<_>>())
    } else { None };
    match owner(data).set_additional_input_method_subtypes(id.borrowed(), values.as_deref()) {
        Ok(()) => std::ptr::null_mut(), Err(error) => error.into_owned_handle(),
    }
}
// API: M:android.view.inputmethod.InputMethodManager#getEnabledInputMethodSubtypeList(android.view.inputmethod.InputMethodInfo,boolean)
unsafe extern "C" fn enabled_subtypes(data: *const c_void, info: *const SdkInfo, implicit: bool,
    output: *mut SubtypeList) -> *mut c_void {
    let info = info.as_ref().map(|info| crate::native_input_method_info::borrowed_sdk_info(info));
    match owner(data).enabled_input_method_subtype_list(info, implicit) {
        Ok(value) => { output.write(crate::native_input_method_subtype::sdk_list(value)); std::ptr::null_mut() },
        Err(error) => error.into_owned_handle(),
    }
}
// API: M:android.view.inputmethod.InputMethodManager#getShortcutInputMethodsAndSubtypes()
unsafe extern "C" fn shortcut(data: *const c_void, info: *mut SdkInfo,
    subtype: *mut SdkSubtype, present: *mut bool) -> *mut c_void {
    match owner(data).shortcut_input_methods_and_subtypes() {
        Ok(mut values) => {
            present.write(!values.is_empty());
            if let Some((same_info, mut subtypes)) = values.pop() {
                // The original helper only returns an empty map or one voice entry/list.
                let same_subtype = subtypes.pop().expect("original singleton voice list")
                    .expect("original voice getMode dereferenced the same subtype");
                info.write(crate::native_input_method_info::sdk_reference(same_info));
                subtype.write(crate::native_input_method_subtype::sdk_reference(same_subtype));
            }
            std::ptr::null_mut()
        },
        Err(error) => error.into_owned_handle(),
    }
}
