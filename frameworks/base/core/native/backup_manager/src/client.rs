// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/backup/BackupManager.java
// Copyright (C) 2009 The Android Open Source Project

//! Stateless call into the one shared BackupManager Framework image.

use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

extern "C" {
    fn native_backup_manager_new(context: *const native_application_abi::Context,
        output: *mut native_application_abi::Reference);
    fn native_backup_manager_instance_data_changed(owner: *const c_void) -> *mut c_void;
}

/// Stateless reference to the original Framework BackupManager and its constructor Context.
#[derive(Clone)]
pub struct BackupManager(native_application_abi::Reference);
impl BackupManager {
    /// Original constructor only stores Context; it neither looks up backup nor queries package.
    pub fn new(context: Option<&native_application_abi::Context>) -> Self {
        let mut output = std::mem::MaybeUninit::uninit();
        unsafe {
            native_backup_manager_new(context.map_or(std::ptr::null(), |context| context),
                output.as_mut_ptr());
            Self(output.assume_init())
        }
    }
    /// Notifies through the same shared sService, with the original RemoteException-only catch.
    pub fn data_changed(&self) -> Result<(), CallbackFailure> {
        let failure = unsafe { native_backup_manager_instance_data_changed(self.0.as_ptr()) };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
}
