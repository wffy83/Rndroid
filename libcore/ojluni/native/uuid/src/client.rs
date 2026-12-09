// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! SDK client for the shared libcore UUID owner.

use std::ffi::c_ulong;
#[path = "random_error.rs"]
mod random_error;
pub use random_error::RandomUuidError;

extern "C" {
    fn native_uuid_random_v4_string_bytes(output: *mut u8, boring_ssl_error: *mut c_ulong) -> bool;
}

/// Calls the process-shared UUID/SecureRandom owner and returns the exact
/// `UUID.randomUUID().toString().getBytes()` result on Android's UTF-8 default Charset.
pub fn random_uuid_v4_string_bytes() -> Result<[u8; 36], RandomUuidError> {
    let mut output = [0u8; 36];
    let mut boring_ssl_error = 0;
    let success =
        unsafe { native_uuid_random_v4_string_bytes(output.as_mut_ptr(), &mut boring_ssl_error) };
    if success {
        Ok(output)
    } else {
        Err(RandomUuidError(boring_ssl_error))
    }
}
