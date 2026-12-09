// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure SDK calls; the logical callback/native peer and remote mService remain
//! in their original shared Framework owners, including the original CF cause.
use super::LauncherApps;
use native_application_abi::Reference;
use native_dump_callback_sdk::DumpCallback;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

extern "C" {
    fn native_context_sdk_launcher_apps_register_dump_callback(manager: *const Reference, callback: *const Reference) -> *mut c_void;
    fn native_context_sdk_launcher_apps_unregister_dump_callback(manager: *const Reference, callback: *const Reference) -> *mut c_void;
}
fn checked(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
impl LauncherApps {
    /// Registers the same logical dump callback through the original LauncherApps API.
    pub fn register_dump_callback(&self, callback: Option<&DumpCallback>) -> Result<(), CallbackFailure> {
        checked(unsafe { native_context_sdk_launcher_apps_register_dump_callback(self.as_reference(),
            callback.map_or(std::ptr::null(), |callback| callback.as_reference())) })
    }
    /// Unregisters that same callback without discarding its original Binder identity.
    pub fn unregister_dump_callback(&self, callback: Option<&DumpCallback>) -> Result<(), CallbackFailure> {
        checked(unsafe { native_context_sdk_launcher_apps_unregister_dump_callback(self.as_reference(),
            callback.map_or(std::ptr::null(), |callback| callback.as_reference())) })
    }
}
