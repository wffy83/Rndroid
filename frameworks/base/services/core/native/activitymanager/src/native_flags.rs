// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SettingsToPropertiesMapper's original static native-reset gate, in its AMS owner.
//! The normal prefix reads only the same SystemProperties value; it does not construct/start
//! another mapper or pre-read the reset record. A selected record still requires its real
//! FileReader/BufferedReader and Config reset path, not a business-local std parser.

#[cfg(not(native_services_image))]
extern crate self as native_settings_to_properties_native_flags;

use native_framework::{native_context_impl::NativeApplicationContext,
    native_handler_runtime::CallbackFailure, native_system_properties as properties};

/// Reads the original exact-string reset gate on each call, without caching.
pub fn reset_performed() -> Result<bool, CallbackFailure> {
    Ok(properties::get("device_config.reset_performed").map_err(CallbackFailure::new)? == "true")
}

/// Checks the original reset gate; the selected reset-file path remains unpaired.
pub fn handle_native_flag_resets(_: &NativeApplicationContext) -> Result<(), CallbackFailure> {
    if !reset_performed()? { return Ok(()); }
    // Original getResetNativeCategories rechecks the flag, including a change between reads.
    if !reset_performed()? { return Ok(()); }
    Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
        "selected native reset_flags FileReader/BufferedReader and Config reset are not paired")))
}
