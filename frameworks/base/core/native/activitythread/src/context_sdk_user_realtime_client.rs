// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless original UserManager two realtime queries; no Context or timestamp cache.
use super::{Error, UserManager};
use std::ffi::c_void;
extern "C" {
    fn native_context_sdk_user_manager_profile_parent_id(owner: *const c_void, user: i32,
        output: *mut i32, present: *mut bool) -> *mut c_void;
    fn native_context_sdk_user_manager_start_realtime(owner: *const c_void, output: *mut i64) -> *mut c_void;
    fn native_context_sdk_user_manager_unlock_realtime(owner: *const c_void, output: *mut i64) -> *mut c_void;
}
impl UserManager {
    /// Same cached UserManager.getProfileParent; None is the actual nullable
    /// service result, never an error or a guessed non-profile user.
    pub fn profile_parent_id(&self, user: i32) -> Result<Option<i32>, Error> {
        let mut value = 0;
        let mut present = false;
        let failure = unsafe { native_context_sdk_user_manager_profile_parent_id(
            self.0.as_ptr(), user, &mut value, &mut present) };
        if failure.is_null() { Ok(present.then_some(value)) }
        else { Err(Error::Original(unsafe {
            native_handler_runtime::CallbackFailure::from_owned_handle(failure) })) }
    }
    /// Original getUserStartRealtime, retaining the same Context and original producer failure.
    pub fn user_start_realtime(&self) -> Result<i64, Error> {
        let mut value = 0;
        let failure = unsafe { native_context_sdk_user_manager_start_realtime(self.0.as_ptr(), &mut value) };
        if failure.is_null() { Ok(value) }
        else { Err(Error::Original(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) })) }
    }
    /// Original getUserUnlockRealtime; errors are not returned as zero timestamps.
    pub fn user_unlock_realtime(&self) -> Result<i64, Error> {
        let mut value = 0;
        let failure = unsafe { native_context_sdk_user_manager_unlock_realtime(self.0.as_ptr(), &mut value) };
        if failure.is_null() { Ok(value) }
        else { Err(Error::Original(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) })) }
    }
}
