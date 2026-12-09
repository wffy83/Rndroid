// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same Context-cached UserManager's original explicit UserHandle overload.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
/// # Safety
/// owner is this Context's actual manager; user is the canonical API object.
// API: M:android.os.UserManager#isUserUnlocked(android.os.UserHandle)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_user_manager_is_user_unlocked_object(owner:*const std::ffi::c_void,
    user:*const Reference,output:*mut bool)->*mut std::ffi::c_void{
    let result=(||{
        let user=user.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let user=native_user_handle_sdk::UserHandle::from_borrowed_reference(user);
        let identifier=user.identifier()?;
        let value=(*owner.cast::<super::super::NativeContextUserManager>()).is_user_unlocked(identifier)
            .map_err(native_binder_death::failure::status_to_callback_failure)?;
        output.write(value);Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
