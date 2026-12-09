// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Client projection of the same process-shared ViewRootImpl class initializer.

use std::ffi::c_void;
pub mod root_abi;
mod root_client;
pub use root_client::{ViewRoot,ViewRootMember};

extern "C" {
    fn native_view_root_impl_client_transient(
        context: *mut c_void,
        complete: unsafe extern "C" fn(*mut c_void, bool, *const u8, usize),
    );
}

/// Evaluates the original ViewRootImpl class once, then returns CLIENT_TRANSIENT.
pub fn client_transient() -> Result<bool, String> {
    unsafe extern "C" fn complete(
        context: *mut c_void,
        value: bool,
        error: *const u8,
        length: usize,
    ) {
        let result = if error.is_null() {
            Ok(value)
        } else {
            Err(String::from_utf8_lossy(std::slice::from_raw_parts(error, length)).into_owned())
        };
        *context.cast::<Option<Result<bool, String>>>() = Some(result);
    }
    let mut result = None;
    unsafe {
        native_view_root_impl_client_transient(
            (&mut result as *mut Option<Result<bool, String>>).cast(),
            complete,
        )
    };
    result.expect("synchronous ViewRootImpl class-initializer result")
}
