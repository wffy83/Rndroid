// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/pm/PackageManager.java
// Copyright (C) 2006 The Android Open Source Project

//! ActivityManager's one Framework PackageManager.checkUidPermission consumer.
//! The PackageManager cache DSO retains AppGlobals' live mPM lookup and local/remote dispatch.

#[cfg(not(native_framework_libcore))]
use {binder::{binder_impl::Parcel, Status}, native_package_uid_abi::{Complete, StatusRef}, std::ffi::c_void};

#[cfg(native_framework_libcore)]
pub use crate::native_package_framework_cache::check_uid_permission;
extern "C" {
    #[cfg(not(native_framework_libcore))]
    fn native_package_framework_check_uid_permission(
        permission: *const u8, length: usize, uid: i32, complete: Complete,
        output: *mut c_void,
    );
}

/// Original `ActivityManager.checkUidPermission(permission, uid) == PERMISSION_GRANTED`.
#[cfg(not(native_framework_libcore))]
pub fn check_uid_permission(permission: &str, uid: i32) -> binder::Result<bool> {
    unsafe extern "C" fn receive(
        output: *mut c_void, status: StatusRef, bytes: *const u8, length: usize,
    ) {
        *output.cast::<Option<binder::Result<Vec<u8>>>>() = Some(status.copy_result().map(|()| {
            if length == 0 { Vec::new() } else { std::slice::from_raw_parts(bytes, length).to_vec() }
        }));
    }
    let mut result: Option<binder::Result<Vec<u8>>> = None;
    unsafe {
        native_package_framework_check_uid_permission(
            permission.as_ptr(), permission.len(), uid, receive,
            (&mut result as *mut Option<binder::Result<Vec<u8>>>).cast(),
        );
    }
    let bytes = result.expect("synchronous Package UID-permission query")?;
    let parcel = Parcel::unmarshal(&bytes).map_err(Status::from)?;
    parcel.read::<bool>().map_err(Status::from)
}
