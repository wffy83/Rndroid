// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original UserManager profile conversion at its Framework return point.
//! The existing manager retains context-user/permission/Binder authority; this
//! leaf preserves canonical UserHandle.of for ALL results before APP iteration.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
type Receive = unsafe extern "C" fn(*mut c_void, *const Reference, usize) -> *mut c_void;
fn failure(status: binder::Status) -> CallbackFailure {
    let status = if native_binder_death::is_remote_aidl_exception_status(&status) {
        native_binder_death::remote_exception::rethrow_from_system_server(status)
    } else { status };
    native_binder_death::failure::status_to_callback_failure(status)
}
/// # Safety
/// owner is the SAME retained Context-selected UserManager; sink only retains
/// the synchronous constructor-issued object array, never another service/cache.
// API: M:android.os.UserManager#getUserProfiles()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_user_manager_profile_objects(owner: *const c_void,
    context: *mut c_void, receive: Receive) -> *mut c_void {
    let result = (|| {
        let users = (*owner.cast::<super::super::NativeContextUserManager>()).user_profiles().map_err(failure)?;
        let mut objects = Vec::new(); objects.try_reserve_exact(users.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        for user in users { objects.push(crate::native_user_handle_object::reference(crate::native_user_handle_object::of(user)?)); }
        let error = receive(context, objects.as_ptr(), objects.len());
        if error.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(error)) }
    })(); result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
