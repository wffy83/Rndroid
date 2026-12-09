// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/AtomicFile.java
//   Copyright (C) 2009 The Android Open Source Project

//! Original File values, called directly inside the same platform build.
//! Only actual SDK constructor ingress retains an API File's same Core allocation.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use native_file_path_client::FilePath as ApiFile;
use std::sync::Arc;
#[cfg(target_os = "android")]
pub(super) use native_core_oj::native_file_path_owner::{FilePath, PathError, QueryError, OperationError};
#[cfg(not(target_os = "android"))]
pub(super) use native_file_path_client::{FilePath, PathError, QueryError, OperationError};
pub(super) fn from_api(file: ApiFile) -> Arc<FilePath> {
    #[cfg(target_os = "android")]
    // Safe File API handles are issued only by this canonical owner; this is the
    // same constructor invariant as the Core SDK's existing original_file ingress.
    { unsafe { native_core_oj::native_file_sdk_owner::original_file(file.as_reference()) }
        .expect("AtomicFile canonical File constructor") }
    #[cfg(not(target_os = "android"))]
    { Arc::new(file) }
}
pub(super) fn allocation(error: std::collections::TryReserveError) -> PathError {
    #[cfg(target_os = "android")]
    { PathError::Allocation(error) }
    #[cfg(not(target_os = "android"))]
    { let _ = error; PathError::Allocation(native_file_path_client::Failure::out_of_memory()) }
}
