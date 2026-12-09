// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure client of the same Context-cached UserManager's demo query.
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
impl super::UserManager {
    /// Queries this same cached UserManager's original demo-user state.
    pub fn is_demo_user(&self) -> Result<bool, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe { native_context_sdk_user_manager_is_demo_user(self.0.as_ptr(), output.as_mut_ptr()) };
        if failure.is_null() { Ok(unsafe { output.assume_init() }) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
}
extern "C" {
    fn native_context_sdk_user_manager_is_demo_user(owner: *const c_void, output: *mut bool) -> *mut c_void;
}
