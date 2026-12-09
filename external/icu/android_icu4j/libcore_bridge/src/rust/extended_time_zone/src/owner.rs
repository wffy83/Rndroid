// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ExtendedTimeZone.clearDefaultTimeZone: preserve the original bridge to ICU.
#![allow(missing_docs)]
#[no_mangle]
pub extern "C" fn native_extended_time_zone_clear_default() {
    unsafe {
        native_icu_time_zone_abi::native_icu_timezone_set_default(std::ptr::null());
    }
}
