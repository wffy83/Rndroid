// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/security/FileIntegrity.java
// Copyright (C) 2023 The Android Open Source Project

//! Original in-process services FileIntegrity API, with no service or cached state.

#[cfg(not(native_services_image))]
extern crate self as native_file_integrity;

use native_file_path_client::{FilePath, OperationError};
use native_handler_runtime::CallbackFailure;

/// Original FileIntegrity.setUpFsVerity(File). File/UnixFileSystem owns absolute
/// pathname resolution; Framework VerityUtils owns the kernel call/error.
pub fn set_up_fs_verity(file: &FilePath) -> Result<(), CallbackFailure> {
    let absolute = file.absolute_file().map_err(|error| {
        match OperationError::Path(error).into_uncaught() {
            Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
            Err(original) => CallbackFailure::new(original),
        }
    })?;
    native_framework::native_verity_utils::set_up_fsverity(absolute.as_utf16())
}
/// Original ParcelFileDescriptor overload on the same descriptor allocation.
pub fn set_up_fs_verity_descriptor(file: &native_framework::native_parcel_file_descriptor::ParcelFileDescriptor)
    -> Result<(), CallbackFailure> {
    native_framework::native_verity_utils::set_up_fsverity_fd(file.fd()?)
}
