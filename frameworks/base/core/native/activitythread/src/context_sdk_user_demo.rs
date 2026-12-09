// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original UserManager.isDemoUser API projection; no result or user cache.
use std::ffi::c_void;
/// # Safety
/// owner borrows this Framework constructor's live cached UserManager payload;
/// output is writable and initialized only on success. Failure is owned once.
// API: M:android.os.UserManager#isDemoUser()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_user_manager_is_demo_user(owner: *const c_void,
    output: *mut bool) -> *mut c_void {
    let result = owner.cast::<super::super::NativeContextUserManager>().as_ref()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)
        .and_then(super::super::NativeContextUserManager::is_demo_user);
    match result {
        Ok(value) => { output.write(value); std::ptr::null_mut() },
        Err(original) => original.into_owned_handle(),
    }
}
