// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! FrameworkAppSearchEnvironment's original File and Context composition.
//! No directory-existence inference, private root cache or storage authority.
#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_core_oj::native_file_path_client::{FilePath, OperationError};
use native_framework::native_environment_root as roots;
use native_handler_runtime::CallbackFailure;
/// Original operation error operation on this owner's actual fields/objects.
pub(crate) fn operation_error(error: OperationError) -> CallbackFailure {
    match error.into_uncaught() {
        Ok(error) => unsafe { CallbackFailure::from_uncaught(error) },
        Err(error) => CallbackFailure::new(error),
    }
}
/// Original appsearch directory operation on this owner's actual fields/objects.
pub(crate) fn appsearch_directory(user: i32) -> Result<FilePath, CallbackFailure> {
    let root = roots::data_path().map_err(|error| match error.into_uncaught() {
        Ok(error) => unsafe { CallbackFailure::from_uncaught(error) },
        Err(error) => CallbackFailure::new(error),
    })?;
    let data = FilePath::new(Some(root)).map_err(|error| operation_error(error.into()))?;
    let system_ce = data
        .child(Some(&"system_ce".to_utf16_vec()))
        .map_err(|error| operation_error(error.into()))?;
    let user_directory = system_ce
        .child(Some(&user.to_string().to_utf16_vec()))
        .map_err(|error| operation_error(error.into()))?;
    user_directory
        .child(Some(&"appsearch".to_utf16_vec()))
        .map_err(|error| operation_error(error.into()))
}
