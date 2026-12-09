// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Allocator-issued same Context argument for actual View constructors.
use native_handler_runtime::CallbackFailure;
impl super::Context {
    /// Projects this selected Context; the original owner retains its virtual
    /// Resources/Theme receiver and exact Application/Context identity.
    pub fn constructor_context(&self)->Result<native_view_client::ConstructorContext,CallbackFailure>{
        let mut output=std::mem::MaybeUninit::<native_view_client::ConstructorContext>::uninit();
        let failure=unsafe{(self.base.constructor_context)(self.base.object.as_ptr(),output.as_mut_ptr().cast())};
        if failure.is_null(){Ok(unsafe{output.assume_init()})}
        else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
    }
}
