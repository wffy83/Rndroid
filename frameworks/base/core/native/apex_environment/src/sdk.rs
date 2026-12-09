// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/ApexEnvironment.java
// Copyright (C) 2020 The Android Open Source Project

//! Two reached system API operations on the original ApexEnvironment class.
#[cfg(native_framework_libcore)]
use crate::native_environment_root;
use super::ApexEnvironment;
use native_apex_environment_sdk::{DirectoryResult, ErrorView};
use native_application_abi::Reference;
use native_environment_root::DirectoryError;
use std::{ffi::c_void, sync::Arc};

// API: M:android.content.ApexEnvironment#getApexEnvironment(String)
unsafe extern "C" fn retain(raw: *const c_void) { Arc::increment_strong_count(raw.cast::<ApexEnvironment>()); }
// API: M:android.content.ApexEnvironment#getApexEnvironment(String)
unsafe extern "C" fn release(raw: *const c_void) { drop(Arc::from_raw(raw.cast::<ApexEnvironment>())); }
// API: M:android.content.ApexEnvironment#getDeviceProtectedDataDir()
unsafe extern "C" fn retain_error(raw: *const c_void) { Arc::increment_strong_count(raw.cast::<DirectoryError>()); }
// API: M:android.content.ApexEnvironment#getDeviceProtectedDataDir()
unsafe extern "C" fn release_error(raw: *const c_void) { drop(Arc::from_raw(raw.cast::<DirectoryError>())); }
// API: M:android.content.ApexEnvironment#getDeviceProtectedDataDir()
unsafe extern "C" fn describe_error(raw: *const c_void, out: *mut c_void,
    emit: unsafe extern "C" fn(*mut c_void, *const u8, usize)) {
    let text = (*raw.cast::<DirectoryError>()).to_string();
    emit(out, text.as_ptr(), text.len());
}
/// Original factory: fresh module field, no installation validation or path creation.
/// # Safety
/// Input module units remain valid for this synchronous original construction.
// API: M:android.content.ApexEnvironment#getApexEnvironment(String)
#[no_mangle]
pub unsafe extern "C" fn native_apex_environment_sdk_new(module: *const u16, length: usize) -> Reference {
    unsafe { Reference::from_raw_parts( Arc::into_raw(Arc::new(ApexEnvironment::new(
        std::slice::from_raw_parts(module, length)))).cast(), retain, release ) }
}
/// Original DE path construction; filesystem exists/mkdirs belongs to the caller, not this API.
/// # Safety
/// Owner and callback are valid. All result views are borrowed only until callback return.
// API: M:android.content.ApexEnvironment#getDeviceProtectedDataDir()
#[no_mangle]
pub unsafe extern "C" fn native_apex_environment_sdk_device_protected_data_dir(owner: *const c_void,
    result: DirectoryResult, out: *mut c_void) {
    match (*owner.cast::<ApexEnvironment>()).device_protected_data_dir() {
        Ok(path) => result(out, path.as_utf16().as_ptr(), path.as_utf16().len(), std::ptr::null()),
        Err(error) => {
            let view = ErrorView {
                reference: unsafe { native_application_abi::SharedReference::from_owned(Reference::from_raw_parts(
                    Arc::into_raw(Arc::new(error)).cast(), retain_error, release_error,
                )) },
                describe: describe_error,
            };
            result(out, std::ptr::null(), 0, &view);
        },
    }
}
