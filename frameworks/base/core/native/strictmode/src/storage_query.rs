// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/StrictMode.java
//   Copyright (C) 2010 The Android Open Source Project

//! StrictMode.java's private isUserKeyUnlocked, NOT StorageManager's static helper.
//! Each call uses Framework ServiceManager.getService; identity is preserved and no mount
//! cache, death watcher, wait-for-service loop or fallback key state is introduced here.
#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
use super::NativeStrictModeVmError;
use std::sync::Arc;

pub(super) fn is_user_key_unlocked(user_id: i32) -> Result<bool, NativeStrictModeVmError> {
    let mount = native_framework_service_manager::get_service("mount").ok().flatten();
    let Some(mount) = mount else { return Ok(false); };
    match crate::native_storage_listener_client::query_user_key_unlocked(mount, user_id) {
        Ok(unlocked) => Ok(unlocked),
        // The original helper ignores only checked RemoteException. Do not turn service
        // security/runtime exceptions into a locked result or clear the incoming Binder UID.
        Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) => Ok(false),
        Err(error) => Err(NativeStrictModeVmError::StorageQuery(Arc::new(error))),
    }
}
