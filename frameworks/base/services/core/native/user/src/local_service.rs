// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Publishes the same User LocalService object used by the authority, not a copied registry.
#[cfg(native_services_image)]
use crate::native_user_manager_internal as native_user_manager_internal_client;
use super::NativeUserAuthority;
use native_user_manager_internal_client::{
    StatusRef, UserIdsResult, UserInfoDemoResult, UserExistsResult, UserManagerInternalTable,
    UserProfileIdsResult, UserProfileKindsResult,
};
use native_user_manager_internal_client::UserCreatedListener;
use std::{ffi::c_void, sync::Arc};

unsafe extern "C" fn ids(context: *mut c_void, receive: UserIdsResult, output: *mut c_void) {
    match (*context.cast::<Arc<NativeUserAuthority>>()).snapshot_authority().get_user_ids() {
        Ok(ids) => receive(output, ids.as_ptr(), ids.len(), StatusRef::OK),
        Err(error) => {
            let status = binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
                Some(error));
            receive(output, std::ptr::null(), 0, StatusRef::borrow(&status));
        }
    }
}
unsafe extern "C" fn release(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Arc<NativeUserAuthority>>()));
}
unsafe extern "C" fn exists(context: *mut c_void, user_id: i32,
    receive: UserExistsResult, output: *mut c_void) {
    // LocalService -> getUserInfoNoChecks, not public getUserInfo or getUserDataLU.
    // Lookup stays in the same users map; do not add settings-provider readiness here.
    match (*context.cast::<Arc<NativeUserAuthority>>()).snapshot_authority()
        .exists_no_checks(user_id) {
        Ok(exists) => receive(output, exists, StatusRef::OK),
        Err(error) => {
            let status = binder::Status::new_exception_str(
                binder::ExceptionCode::ILLEGAL_STATE, Some(error));
            receive(output, false, StatusRef::borrow(&status));
        }
    }
}
unsafe extern "C" fn is_user_visible(context: *mut c_void, user_id: i32,
    receive: UserExistsResult, output: *mut c_void) {
    let visible = (*context.cast::<Arc<NativeUserAuthority>>()).is_user_visible(user_id);
    receive(output, visible, StatusRef::OK);
}
unsafe fn user_assigned_to_display(context: *mut c_void, display_id: i32) -> i32 {
    (*context.cast::<Arc<NativeUserAuthority>>()).get_user_assigned_to_display(display_id)
}
unsafe fn user_unlocked(context: *mut c_void, user_id: i32)
    -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
    // Original SparseIntArray.get(negativeId, STATE_NONE) remains locked, not an IAE.
    let Ok(user_id) = u32::try_from(user_id) else { return Ok(false); };
    (*context.cast::<Arc<NativeUserAuthority>>()).is_user_unlocked(user_id)
        .map_err(|error| match error {
            #[cfg(target_os = "android")]
            super::UserServiceError::Original { original, .. } => original,
            error => native_framework::native_handler_runtime::CallbackFailure::new(error),
        })
}
unsafe fn user_unlocking_or_unlocked(context: *mut c_void, user_id: i32)
    -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
    // LocalService reads mUserStates directly; a negative SparseIntArray key is STATE_NONE.
    let Ok(user_id) = u32::try_from(user_id) else { return Ok(false); };
    (*context.cast::<Arc<NativeUserAuthority>>()).is_user_unlocking_or_unlocked(user_id)
        .map_err(|error| match error {
            #[cfg(target_os = "android")]
            super::UserServiceError::Original { original, .. } => original,
            error => native_framework::native_handler_runtime::CallbackFailure::new(error),
        })
}
unsafe fn profile_parent_id(context: *mut c_void, user_id: i32)
    -> Result<i32, native_framework::native_handler_runtime::CallbackFailure> {
    Ok((*context.cast::<Arc<NativeUserAuthority>>()).get_profile_parent_id(user_id))
}
unsafe fn user_running(context: *mut c_void, user_id: i32)
    -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
    let owner = &*context.cast::<Arc<NativeUserAuthority>>();
    // Same mUserStates projection; negative and missing keys are STATE_NONE.
    // Do not impose the public snapshot source's settings-provider readiness gate.
    Ok(owner.is_user_running_local(user_id))
}
unsafe fn has_user_restriction(context: *mut c_void, key: &str, user_id: i32) -> bool {
    (*context.cast::<Arc<NativeUserAuthority>>()).has_user_restriction_local(key, user_id)
}
unsafe fn profile_accessible(context: *mut c_void, calling_user: i32, target_user: i32,
    message: &str, throw_security: bool)
    -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
    (*context.cast::<Arc<NativeUserAuthority>>()).is_profile_accessible(
        calling_user, target_user, message, throw_security)
}
unsafe extern "C" fn user_info_is_demo(
    context: *mut c_void, user_id: i32, receive: UserInfoDemoResult, output: *mut c_void,
) {
    // API-34 LocalService.getUserInfo reads mUsers directly under mUsersLock: partial and
    // pre-created users are not filtered by Binder getUserDataLU here.
    let result = u32::try_from(user_id).ok().map_or(Ok(None), |id| {
        (*context.cast::<Arc<NativeUserAuthority>>())
            .snapshot_authority()
            .user_record(id)
    });
    match result {
        Ok(user) => receive(output, user.is_some(), user.as_ref().map_or(false, |record| record.is_demo()),
            StatusRef::OK),
        Err(error) => {
            let status = binder::Status::new_exception_str(
                binder::ExceptionCode::ILLEGAL_STATE, Some(error),
            );
            receive(output, false, false, StatusRef::borrow(&status));
        }
    }
}
unsafe extern "C" fn user_profile_kinds(
    context: *mut c_void, user_id: i32, receive: UserProfileKindsResult, output: *mut c_void,
) {
    // No public Binder permission checks, partial-user filter, or readiness prerequisite.
    // In particular USER_ALL still queries mUsers under its original lock.
    match (*context.cast::<Arc<NativeUserAuthority>>()).snapshot_authority()
        .user_record_signed(user_id) {
        Ok(user) => receive(output, user.is_some(),
            user.as_ref().map_or(false, |record| record.is_managed_profile()),
            user.as_ref().map_or(false, |record| record.is_clone_profile()), StatusRef::OK),
        Err(error) => {
            let status = binder::Status::new_exception_str(
                binder::ExceptionCode::ILLEGAL_STATE, Some(error));
            receive(output, false, false, false, StatusRef::borrow(&status));
        }
    }
}
unsafe extern "C" fn profile_ids(
    context: *mut c_void, user_id: i32, enabled_only: bool,
    receive: UserProfileIdsResult, output: *mut c_void,
) {
    match (*context.cast::<Arc<NativeUserAuthority>>()).snapshot_authority()
        .profile_ids_signed(user_id, enabled_only) {
        Ok(ids) => receive(output, ids.as_ptr(), ids.len(), StatusRef::OK),
        Err(error) => {
            let status = binder::Status::new_exception_str(
                binder::ExceptionCode::ILLEGAL_STATE, Some(error));
            receive(output, std::ptr::null(), 0, StatusRef::borrow(&status));
        }
    }
}
struct CreatedListener(UserCreatedListener);
// The paired client only admits Send + Sync callbacks; User retains and releases this wrapper.
unsafe impl Send for CreatedListener {}
unsafe impl Sync for CreatedListener {}
impl Drop for CreatedListener {
    fn drop(&mut self) { unsafe { (self.0.release)(self.0.context); } }
}
impl crate::native_user_client::UserLifecycleListener for CreatedListener {
    fn on_user_created(&self, user: &crate::native_user_client::UserLifecycleRecord) -> Result<(), String> {
        unsafe extern "C" fn report(output: *mut c_void, text: *const u8, len: usize) {
            let bytes = if len == 0 { &[] } else { std::slice::from_raw_parts(text, len) };
            *output.cast::<Option<String>>() = Some(std::str::from_utf8(bytes)
                .expect("paired lifecycle diagnostic UTF-8").to_owned());
        }
        let mut error: Option<String> = None;
        if unsafe { (self.0.created)(self.0.context, user.id, report,
            (&mut error as *mut Option<String>).cast()) } { Ok(()) }
        else { Err(error.expect("paired lifecycle failure")) }
    }
}
unsafe extern "C" fn add_created(context: *mut c_void, listener: UserCreatedListener) {
    (*context.cast::<Arc<NativeUserAuthority>>()).snapshot_authority()
        .add_user_lifecycle_listener(Arc::new(CreatedListener(listener)));
}
static TABLE: UserManagerInternalTable = UserManagerInternalTable {
    get_user_ids: ids, add_user_created_listener: add_created,
    get_user_info_is_demo: user_info_is_demo,
    exists,
    is_user_visible,
    get_user_profile_kinds: user_profile_kinds,
    get_profile_ids: profile_ids,
    get_user_assigned_to_display: user_assigned_to_display,
    is_user_unlocked: user_unlocked,
    is_user_unlocking_or_unlocked: user_unlocking_or_unlocked,
    get_profile_parent_id: profile_parent_id,
    is_user_running: user_running,
    has_user_restriction,
    is_profile_accessible: profile_accessible,
};

pub(crate) fn publish(owner: &Arc<NativeUserAuthority>) -> Result<(), String> {
    unsafe { native_user_manager_internal_client::publish(
        Box::into_raw(Box::new(owner.clone())).cast(), &TABLE, release) }
        .map_err(|error| error.to_string())
}
