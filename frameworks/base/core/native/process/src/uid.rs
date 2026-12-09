// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Process.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless android.os.Process UID operations; no process/UID registry or cached identity.

#[cfg(native_framework_libcore)]
use crate::native_user_handle;

/// Process.myUid -> Os.getuid: process identity, never Binder transaction identity.
pub fn my_uid() -> i32 { unsafe { libc::getuid() as i32 } }

/// Original Process.myUserHandle identifier from this process, never Binder identity.
// API: M:android.os.Process#myUserHandle()
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub extern "C" fn native_process_sdk_my_user_handle() -> i32 {
    native_user_handle::get_user_id(my_uid())
}

/// Original Process.isIsolatedUid: classify the actual UserHandle app id.
pub fn is_isolated_uid(uid: i32) -> bool {
    let app_id = native_user_handle::get_app_id(uid);
    (99_000..=99_999).contains(&app_id) || (90_000..=98_999).contains(&app_id)
}

/// Original Process.isSdkSandboxUid, after UserHandle's signed app-id projection.
pub fn is_sdk_sandbox_uid(uid: i32) -> bool {
    (20_000..=29_999).contains(&native_user_handle::get_app_id(uid))
}

/// Original Process.getAppUidForSdkSandboxUid; like Java, this does not validate its input.
pub fn get_app_uid_for_sdk_sandbox_uid(uid: i32) -> i32 {
    uid.wrapping_sub(10_000)
}
