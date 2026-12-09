// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure original UserManager.getAliveUsers client; no user state/authority copy.
use super::{value_call, Error, UserManager, UserProfile};
use native_application_abi::Reference;
use native_context_sdk_abi::Complete;
use std::ffi::c_void;

impl UserManager {
    /// Original getProcessUserId, independent of Context and Binder caller user.
    pub fn process_user_id(&self) -> i32 {
        unsafe { native_context_sdk_user_manager_process_user(self.0.as_ptr()) }
    }
    /// Original UserHandleAware context/caller selection and system-user predicate.
    pub fn is_system_user(&self) -> Result<bool, Error> {
        let mut value = false;
        let error = unsafe { native_context_sdk_user_manager_is_system_user(self.0.as_ptr(), &mut value) };
        if error.is_null() { Ok(value) } else {
            Err(Error::Original(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(error) }))
        }
    }
    /// Original explicit-UserHandle restriction overload on this cached manager.
    pub fn has_user_restriction_for_user(&self, key: &str, user: i32) -> Result<bool, Error> {
        let mut value = false;
        let error = unsafe { native_context_sdk_user_manager_has_restriction(self.0.as_ptr(),
            key.as_ptr(), key.len(), user, &mut value) };
        if error.is_null() { Ok(value) } else {
            Err(Error::Original(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(error) }))
        }
    }
    /// Same real nullable User owner snapshot, including the original userType string.
    pub fn get_user_info(&self, user: i32) -> Result<Option<UserProfile>, Error> {
        value_call(|parcel, receive, output| unsafe {
            native_context_sdk_user_manager_user_info(self.0.as_ptr(), user, parcel, receive, output)
        })
    }
    /// Original getAliveUsers through the SAME Context-selected manager and
    /// its existing actual user-service query, without IDs/findUser composition.
    pub fn get_alive_users(&self) -> Result<Vec<UserProfile>, Error> {
        value_call(|parcel, receive, output| unsafe {
            native_context_sdk_user_manager_alive_users(self.0.as_ptr(), parcel, receive, output)
        })
    }
    /// Borrows this same retained manager object for constructor fields.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
}
extern "C" {
    fn native_context_sdk_user_manager_user_info(owner: *const c_void, user: i32,
        parcel: *mut c_void, receive: Complete, output: *mut c_void);
    fn native_context_sdk_user_manager_process_user(owner: *const c_void) -> i32;
    fn native_context_sdk_user_manager_is_system_user(owner: *const c_void, output: *mut bool) -> *mut c_void;
    fn native_context_sdk_user_manager_has_restriction(owner: *const c_void, key: *const u8,
        length: usize, user: i32, output: *mut bool) -> *mut c_void;
    fn native_context_sdk_user_manager_alive_users(owner: *const c_void,
        parcel: *mut c_void, receive: Complete, output: *mut c_void);
}
