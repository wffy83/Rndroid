// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/StrictMode.java
//   Copyright (C) 2010 The Android Open Source Project

//! StrictMode.setVmPolicy's original NetworkManagement lookup/call/catch boundary.
#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
use super::{NativeStrictModeCleartextNetworkPolicy, NativeStrictModeVmError};
use std::sync::Arc;

pub(super) fn apply(policy: NativeStrictModeCleartextNetworkPolicy) -> Result<(), NativeStrictModeVmError> {
    let service = native_framework_service_manager::get_service("network_management").ok().flatten();
    let Some(service) = service else {
        if policy != NativeStrictModeCleartextNetworkPolicy::Accept {
            crate::native_log_output::warning(crate::native_log_output::MAIN, "StrictMode",
                "Dropping requested network policy due to missing service!");
        }
        return Ok(());
    };
    // Process.myUid, not Binder.getCallingUid or a host-supplied identity snapshot.
    let uid = unsafe { libc::getuid() } as i32;
    match crate::native_network_management_client::set_uid_cleartext_network_policy(service, uid, policy as i32) {
        Ok(()) => Ok(()),
        Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) => Ok(()),
        Err(error) => Err(NativeStrictModeVmError::NetworkPolicy(Arc::new(error))),
    }
}
