// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! StorageManager.isUserKeyUnlocked and its original process-shared sStorageManager field.

#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;
#[cfg(native_framework_libcore)]
use crate::native_package_client::NativePackageClient;
#[cfg(not(native_framework_libcore))]
use native_framework::native_package_client::NativePackageClient;

#[cfg(not(native_framework_libcore))]
extern crate self as native_storage_manager;

#[allow(unused_imports)] // Some consumers are feature/test gated.
#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
use native_utf16::EncodeUtf16 as _;
mod cache_bytes;

use binder::SpIBinder;
use native_binder_process::BinderCallingIdentity;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Mutex};

/// API-34 `StorageManager.computeStorageCacheBytes` after the caller has performed the three
/// DeviceConfig reads, two File reads, and `getStorageLowBytes` in their original order.
#[no_mangle]
pub extern "C" fn native_storage_manager_compute_storage_cache_bytes(
    threshold_percent_high: i32,
    reserve_percent_high: i32,
    reserve_percent_low: i32,
    total_bytes: i64,
    usable_bytes: i64,
    threshold_low_bytes: i64,
) -> i64 {
    cache_bytes::compute(cache_bytes::StorageCacheBytesSnapshot {
        threshold_percent_high,
        reserve_percent_high,
        reserve_percent_low,
        total_bytes,
        usable_bytes,
        threshold_low_bytes,
    })
}

// Original nullable static Binder cache, shared by all images through this DSO. A dead cached
// Binder is not cleared here: StorageManager.java has no retry/death-reset in this helper.
static STORAGE_MANAGER: Mutex<Option<SpIBinder>> = Mutex::new(None);

/// Original StorageManager.isFileEncrypted, through the shared read-only class fields.
pub fn is_file_encrypted() -> Result<bool,CallbackFailure> {
    let fields=crate::native_ro_system_properties::fields()?;
    Ok(fields.crypto_encrypted && fields.crypto_file_encrypted)
}

fn current_op_package_name() -> Result<Option<String>, CallbackFailure> {
    match crate::native_activity_thread_package_manager::current_application_lease() {
        Some(application) => application.op_package_name(),
        None => Ok(None),
    }
}

/// Same original static owner used by Environment.UserEnvironment and the existing API client.
/// A null array and null array elements are preserved for the actual consumer's dereference.
pub fn get_volume_list(user_id: i32, flags: i32)
    -> Result<Option<Vec<Option<crate::native_storage_listener_client::FrameworkStorageVolume>>>, CallbackFailure> {
    // StorageManager.getVolumeList is static: unlike isUserKeyUnlocked, it does a fresh
    // ServiceManager lookup before consulting ActivityThread and never uses the Context cache.
    let mount = crate::native_framework_service_manager::get_service_original("mount")?;
    let result = (|| {
    let package = match current_op_package_name()? {
        Some(package) => package,
        None => {
            extern "C" { fn getuid() -> u32; }
            let package_manager = NativePackageClient::process_package_manager()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let packages = NativePackageClient::package_names_for_uid_on_binder(
                package_manager, unsafe { getuid() } as i32)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            let Some(package) = packages.and_then(|names| names.into_iter().next()) else {
                crate::native_log_output::warning_nullable(crate::native_log_output::MAIN,
                    Some(&"StorageManager".to_utf16_vec()),
                    Some(&"Missing package names; no storage volumes available".to_utf16_vec()))?;
                return Ok(Some(Vec::new()));
            };
            package
        }
    };
    let mount = mount.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    crate::native_storage_listener_client::query_framework_storage_volumes(mount, user_id, &package, flags)
    })();
    match result {
        Err(original) if native_binder_death::is_remote_callback_failure(&original) =>
            Err(native_binder_failure_sdk::rethrow_callback_failure_from_system_server(original)),
        result => result,
    }
}

/// Original static `StorageManager.getVolumeList(userId,flags)` with a synchronous borrowed
/// projection of the two StorageVolume fields consumed by CacheQuotaServiceImpl.
/// # Safety
/// Both callbacks must be non-null, synchronous and non-unwinding. `item` borrows each optional
/// UTF-8 field and FileReference only for its call. `finish` transfers a non-null failure
/// exactly once to its receiver. No item is sent after an error; each borrowed pointer must
/// be retained by its allocating owner before its callback returns if it will escape.
#[no_mangle]
pub unsafe extern "C" fn native_storage_manager_get_volume_list(
    user_id: i32, flags: i32, context: *mut c_void,
    item: unsafe extern "C" fn(*mut c_void, bool, *const u8, usize,
        *const native_file_path_client::FileReference),
    finish: unsafe extern "C" fn(*mut c_void, bool, *mut c_void),
) {
    match get_volume_list(user_id, flags) {
        Ok(Some(volumes)) => {
            for volume in volumes {
                let Some(volume) = volume else {
                    item(context, false, std::ptr::null(), 0, std::ptr::null());
                    continue;
                };
                let uuid = volume.uuid();
                item(context, true, uuid.map_or(std::ptr::null(), str::as_ptr),
                    uuid.map_or(0, str::len),
                    volume.directory().map_or(std::ptr::null(), |file| file.as_reference()));
            }
            finish(context, true, std::ptr::null_mut());
        }
        Ok(None) => finish(context, false, std::ptr::null_mut()),
        Err(original) => finish(context, false, original.into_owned_handle()),
    }
}

fn is_user_key_unlocked(user_id: i32) -> binder::Result<bool> {
    let absent = STORAGE_MANAGER.lock().unwrap_or_else(|e| e.into_inner()).is_none();
    if absent {
        // Preserve separate read/get/assignment operations, not an invented once-only lookup.
        let service = native_framework_service_manager::get_service("mount").ok().flatten();
        let previous = std::mem::replace(
            &mut *STORAGE_MANAGER.lock().unwrap_or_else(|e| e.into_inner()), service);
        drop(previous);
    }
    let service = STORAGE_MANAGER.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let Some(service) = service else {
        crate::native_log_output::warning(crate::native_log_output::SYSTEM, "StorageManager",
            "Early during boot, assuming locked");
        return Ok(false);
    };
    let _identity = BinderCallingIdentity::clear();
    // Existing explicit transaction65 reaches StorageManagerService.mLocalUnlockedUsers.
    // All failures propagate; no recovery/projection readiness or failure-to-locked fallback.
    crate::native_storage_listener_client::query_user_key_unlocked(service, user_id)
}

/// Original static helper. Output is written only on success; error transfers a Runtime lease.
/// # Safety
/// output is writable for one bool. The caller releases any returned failure exactly once.
#[no_mangle]
pub unsafe extern "C" fn native_storage_manager_is_user_key_unlocked(
    user_id: i32, output: *mut bool) -> *mut c_void {
    match is_user_key_unlocked(user_id) {
        Ok(value) => { *output = value; std::ptr::null_mut() }
        Err(error) => CallbackFailure::new(error).into_owned_handle(),
    }
}
