// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/content/InstallLocationUtils.java
// Copyright (C) 2009 The Android Open Source Project

//! Reached com.android.internal.content.InstallLocationUtils operations.
//! Storage authority and service lookup stay with their existing shared Framework owners.
#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
use binder::{FromIBinder, Strong};
use native_handler_runtime::CallbackFailure;
use crate::native_storage_listener_client::StorageListenerRegistrar;

/// Original getStorageManager performs a fresh ServiceManager.getService("mount") lookup.
/// A missing service logs then throws its explicit checked RemoteException; no null result,
/// private Binder cache or direct-vold fallback is introduced here.
pub fn get_storage_manager() -> Result<Strong<dyn StorageListenerRegistrar>, CallbackFailure> {
    let service = native_framework_service_manager::get_service("mount")
        .map_err(CallbackFailure::new)?;
    let Some(service) = service else {
        crate::native_log_output::error_record(crate::native_log_output::MAIN, "PackageHelper",
            "Can't get storagemanager service");
        return Err(native_binder_death::remote_exception::new_exception(
            "Could not contact storagemanager service"));
    };
    <dyn StorageListenerRegistrar>::try_from(service)
        .map_err(|error| native_binder_death::failure::status_to_callback_failure(error.into()))
}
