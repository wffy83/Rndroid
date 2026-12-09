// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original UserManager realtime API on the SAME Context-cached Framework manager.
use super::NativeContextUserManager;
use std::ffi::c_void;

/// Nullable UserInfo.id from the original cached manager's getProfileParent.
/// No profile-list composition or default parent is introduced.
/// # Safety
/// owner is a live original SDK UserManager; both outputs are writable for this call.
// API: M:android.os.UserManager#getProfileParent(int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_user_manager_profile_parent_id(owner: *const c_void,
    user: i32, output: *mut i32, present: *mut bool) -> *mut c_void {
    match (*owner.cast::<NativeContextUserManager>()).get_profile_parent(user) {
        Ok(value) => {
            present.write(value.is_some());
            if let Some(value) = value { output.write(value.id); }
            std::ptr::null_mut()
        },
        Err(original) => native_binder_death::failure::status_to_callback_failure(original)
            .into_owned_handle(),
    }
}

/// Original getUserStartRealtime; the Context-user gate and Remote catch stay in UserManager.
/// # Safety
/// owner is a live original Context SDK UserManager reference; output is exclusively writable.
// API: M:android.os.UserManager#getUserStartRealtime()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_user_manager_start_realtime(owner: *const c_void,
    output: *mut i64) -> *mut c_void {
    match (*owner.cast::<NativeContextUserManager>()).user_start_realtime() {
        Ok(value) => { output.write(value); std::ptr::null_mut() },
        Err(original) => original.into_owned_handle(),
    }
}
/// Original getUserUnlockRealtime; zero is only the actual UMS absent/not-unlocked state.
/// # Safety
/// owner/output have the same original live SDK contract as getUserStartRealtime.
// API: M:android.os.UserManager#getUserUnlockRealtime()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_user_manager_unlock_realtime(owner: *const c_void,
    output: *mut i64) -> *mut c_void {
    match (*owner.cast::<NativeContextUserManager>()).user_unlock_realtime() {
        Ok(value) => { output.write(value); std::ptr::null_mut() },
        Err(original) => original.into_owned_handle(),
    }
}
