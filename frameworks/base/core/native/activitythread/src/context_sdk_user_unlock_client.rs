// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless explicit UserHandle overload on the same UserManager API object.
use native_handler_runtime::CallbackFailure;
impl super::UserManager{
    /// Original isUserUnlocked overload on the same nullable UserHandle argument.
    pub fn is_user_unlocked_object(&self,user:Option<&native_user_handle_sdk::UserHandle>)->Result<bool,CallbackFailure>{
        extern "C"{fn native_context_sdk_user_manager_is_user_unlocked_object(owner:*const std::ffi::c_void,
            user:*const native_application_abi::Reference,output:*mut bool)->*mut std::ffi::c_void;}
        let mut output=std::mem::MaybeUninit::uninit();let failure=unsafe{
            native_context_sdk_user_manager_is_user_unlocked_object(self.0.as_ptr(),
                user.map_or(std::ptr::null(),|user|user.as_reference()),output.as_mut_ptr())};
        if failure.is_null(){Ok(unsafe{output.assume_init()})}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
    }
}
