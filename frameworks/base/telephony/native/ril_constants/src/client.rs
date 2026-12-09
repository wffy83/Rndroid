// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless C-only access to the original RIL default field.

#[cfg(not(native_framework_libcore))]
extern crate self as native_ril_constants_client;

use std::ffi::c_void;
extern "C" {
    fn native_ril_preferred_network_mode(output: *mut i32,
        receive: unsafe extern "C" fn(*mut c_void, *const u8, usize), context: *mut c_void) -> bool;
}

/// RILConstants.PREFERRED_NETWORK_MODE, also aliased by TelephonyManager's default field.
pub fn preferred_network_mode() -> Result<i32, String> {
    unsafe extern "C" fn receive(context: *mut c_void, bytes: *const u8, length: usize) {
        *context.cast::<String>() = String::from_utf8_lossy(std::slice::from_raw_parts(bytes, length)).into_owned();
    }
    let mut value = 0;
    let mut error = String::new();
    if unsafe { native_ril_preferred_network_mode(&mut value, receive,
        (&mut error as *mut String).cast()) } { Ok(value) } else { Err(error) }
}
