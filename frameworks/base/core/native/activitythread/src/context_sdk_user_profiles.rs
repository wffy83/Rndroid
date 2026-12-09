// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Reached UserManager.getAliveUsers projection of the same original manager.
use super::{complete, parcel_value, Error};
use native_context_sdk_abi::Complete;
use std::ffi::c_void;

/// Original nullable getUserInfo and same manager's RemoteException rethrow.
/// # Safety
/// owner, parcel and synchronous sink are live until return.
// API: M:android.os.UserManager#getUserInfo(int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_user_manager_user_info(owner: *const c_void,
    user: i32, parcel: *mut c_void, receive: Complete, output: *mut c_void) {
    let result = (*owner.cast::<super::super::NativeContextUserManager>()).get_user_info(user)
        .map_err(Error::Framework).and_then(|user| parcel_value(parcel, &user));
    complete(result, receive, output);
}
/// Original getProcessUserId, not this manager's Context user.
/// # Safety
/// owner is its live Context-selected UserManager.
// API: M:android.os.UserManager#getProcessUserId()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_user_manager_process_user(owner: *const c_void) -> i32 {
    (*owner.cast::<super::super::NativeContextUserManager>()).process_user_id()
}
/// Original context-user-aware predicate.
/// # Safety
/// owner and writable output live until return.
// API: M:android.os.UserManager#isSystemUser()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_user_manager_is_system_user(owner: *const c_void,
    output: *mut bool) -> *mut c_void {
    match (*owner.cast::<super::super::NativeContextUserManager>()).is_system_user() {
        Ok(value) => { output.write(value); std::ptr::null_mut() },
        Err(original) => original.into_owned_handle(),
    }
}
/// Original explicit-user restriction key query, not a cached permission result.
/// # Safety
/// owner/key/output are borrowed through the synchronous original query.
// API: M:android.os.UserManager#hasUserRestriction(String,android.os.UserHandle)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_user_manager_has_restriction(owner: *const c_void,
    key: *const u8, length: usize, user: i32, output: *mut bool) -> *mut c_void {
    let key = std::str::from_utf8_unchecked(std::slice::from_raw_parts(key, length));
    match (*owner.cast::<super::super::NativeContextUserManager>()).has_user_restriction_for_user(key, user) {
        Ok(value) => { output.write(value); std::ptr::null_mut() },
        Err(original) => native_binder_death::failure::status_to_callback_failure(original).into_owned_handle(),
    }
}

/// Original getAliveUsers, retaining its one user-service snapshot and failure.
/// # Safety
/// owner is the original retained UserManager issued by Context; parcel/sink are
/// synchronously borrowed exact SDK arguments, not a copied manager state.
// API: M:android.os.UserManager#getAliveUsers()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_user_manager_alive_users(owner: *const c_void,
    parcel: *mut c_void, receive: Complete, output: *mut c_void) {
    let result = (*owner.cast::<super::super::NativeContextUserManager>()).get_alive_users()
        .map_err(Error::Framework).and_then(|users| parcel_value(parcel, &users));
    complete(result, receive, output);
}
