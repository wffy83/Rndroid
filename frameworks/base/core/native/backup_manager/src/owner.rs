// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/backup/BackupManager.java
// Copyright (C) 2009 The Android Open Source Project

//! `android.app.backup.BackupManager.dataChanged(String)` static Framework client.
//! This must be a single shared image: sService is process-static, not NMS-local or copied
//! into every Rust consumer. The BackupManagerService remains the sole backup authority.

#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::SpIBinder;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::{Arc, Mutex}};

static SERVICE: Mutex<Option<SpIBinder>> = Mutex::new(None);
const DESCRIPTOR: &str = "android.app.backup.IBackupManager";
const DATA_CHANGED: u32 = binder::binder_impl::FIRST_CALL_TRANSACTION + 1;

fn cached_service() -> Result<Option<SpIBinder>, CallbackFailure> {
    if let Some(service) = SERVICE.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        return Ok(Some(service.clone()));
    }
    // checkServiceBinder retries every time sService is null. The existing *shared*
    // Framework ServiceManager already catches/logs its RemoteException and returns null;
    // do not add a second catch or reconstruct its retained BinderFailure here.
    let found = native_framework_service_manager::get_service("backup")
        .map_err(CallbackFailure::new)?;
    if let Some(service) = found.as_ref() {
        *SERVICE.lock().unwrap_or_else(|e| e.into_inner()) = Some(service.clone());
    }
    Ok(found)
}

fn send_data_changed(service: &SpIBinder, package: &str) -> binder::Result<()> {
    let descriptor = DESCRIPTOR.to_utf16_vec();
    (|| {
        let reply = native_binder_death::proxy::transact_with_descriptor(
            service, &descriptor, DATA_CHANGED, 0, true,
            |mut data| data.write(package),
        )?.parcel.expect("synchronous IBackupManager.dataChanged reply");
        native_binder_death::proxy::read_exception(reply.borrowed_ref())
    })()
}

/// Original static BackupManager.dataChanged through the shared service cache.
pub fn data_changed(package: &str) -> Result<(), CallbackFailure> {
    let Some(service) = cached_service()? else { return Ok(()); };
    let result = send_data_changed(&service, package);
    match result {
        Ok(()) => Ok(()),
        Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) => {
            crate::native_log_output::error(crate::native_log_output::MAIN, "BackupManager",
                "dataChanged(pkg) couldn't connect");
            Ok(())
        }
        Err(error) => Err(native_binder_death::failure::status_to_callback_failure(error)),
    }
}

// BackupManager(Context) keeps that Context only. It performs no Binder query or
// package-name evaluation until instance dataChanged after sService is non-null.
struct BackupManager { context: Option<native_application_abi::Context> }
impl BackupManager {
    fn data_changed(&self) -> Result<(), CallbackFailure> {
        let Some(service) = cached_service()? else { return Ok(()); };
        let context = self.context.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let package = context.package_name();
        match send_data_changed(&service, &package) {
            Ok(()) => Ok(()),
            Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) => {
                crate::native_log_output::debug_record(crate::native_log_output::MAIN, "BackupManager",
                    "dataChanged() couldn't connect");
                Ok(())
            }
            Err(error) => Err(native_binder_death::failure::status_to_callback_failure(error)),
        }
    }
}

/// Original public BackupManager(Context) constructor; null Context is stored unchanged.
///
/// # Safety
/// A non-null Context is a live Framework SDK table borrowed through this call.
/// Output is writable and takes ownership of the one original class reference.
// API: C:android.app.backup.BackupManager#<init>(android.content.Context)
#[no_mangle]
pub unsafe extern "C" fn native_backup_manager_new(context: *const native_application_abi::Context,
    output: *mut native_application_abi::Reference) {
    // API: C:android.app.backup.BackupManager#<init>(android.content.Context)
    unsafe extern "C" fn retain(data: *const c_void) {
        Arc::<BackupManager>::increment_strong_count(data.cast());
    }
    // API: C:android.app.backup.BackupManager#<init>(android.content.Context)
    unsafe extern "C" fn release(data: *const c_void) {
        Arc::<BackupManager>::decrement_strong_count(data.cast());
    }
    let manager = Arc::new(BackupManager { context: context.as_ref().cloned() });
    output.write(unsafe { native_application_abi::Reference::from_raw_parts(
        Arc::into_raw(manager).cast(), retain, release,
    ) });
}

/// Original instance dataChanged on the same constructor-selected Context.
///
/// # Safety
/// Owner is the live SDK class reference issued by native_backup_manager_new.
/// A returned non-null pointer transfers one original CallbackFailure exactly once.
// API: M:android.app.backup.BackupManager#dataChanged()
#[no_mangle]
pub unsafe extern "C" fn native_backup_manager_instance_data_changed(owner: *const c_void)
    -> *mut c_void {
    (*owner.cast::<BackupManager>()).data_changed().err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
