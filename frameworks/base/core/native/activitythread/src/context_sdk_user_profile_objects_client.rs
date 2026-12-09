// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure original getUserProfiles object-result projection. This owns only the
//! returned API sequence, never UserManager state or another canonical cache.
use super::UserManager;
use native_application_abi::Reference;
use native_user_handle_sdk::UserHandle;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
impl UserManager {
    /// Returns the original profile sequence with its same canonical UserHandle objects.
    pub fn user_profile_objects(&self) -> Result<Vec<UserHandle>, CallbackFailure> {
        let mut objects = Vec::new();
        let error = unsafe { native_context_sdk_user_manager_profile_objects(self.0.as_ptr(),
            (&mut objects as *mut Vec<UserHandle>).cast(), receive) };
        if error.is_null() { Ok(objects) } else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
    }
}
// API: M:android.os.UserManager#getUserProfiles()
unsafe extern "C" fn receive(context: *mut c_void, values: *const Reference, length: usize) -> *mut c_void {
    let output = &mut *context.cast::<Vec<UserHandle>>();
    if output.try_reserve_exact(length).is_err() { return native_throwable_sdk::out_of_memory_failure().into_owned_handle(); }
    let values = if length == 0 { &[][..] } else { std::slice::from_raw_parts(values, length) };
    for value in values { output.push(UserHandle::from_borrowed_reference(value)); }
    std::ptr::null_mut()
}
extern "C" {
    fn native_context_sdk_user_manager_profile_objects(owner: *const c_void, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const Reference, usize) -> *mut c_void) -> *mut c_void;
}
