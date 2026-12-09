// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless BackProgressAnimator API client; no APP SpringAnimation engine.
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,mem::MaybeUninit};
#[path="back_callback_client.rs"]mod back_callback;
pub use back_callback::{new_back_callback,BackOverride};
#[derive(Clone)]
/// Same shared Framework BackProgressAnimator; no APP animation state is duplicated.
pub struct BackProgressAnimator(SharedReference);
impl BackProgressAnimator{
    /// Original constructor and its same Frame dynamic-animation parents.
    pub fn new()->Result<Self,CallbackFailure>{
        extern "C"{fn native_back_progress_animator_sdk_new(out:*mut Reference)->*mut c_void;}
        let mut out=MaybeUninit::uninit();unsafe{checked(native_back_progress_animator_sdk_new(out.as_mut_ptr()))?;
            Ok(Self(SharedReference::from_owned(out.assume_init())))}
    }
    /// # Safety
    /// Same original Looper and enclosing object's lifetime through return.
    pub unsafe fn reset(&self)->Result<(),CallbackFailure>{
        extern "C"{fn native_back_progress_animator_sdk_reset(value:*const Reference)->*mut c_void;}
        checked(native_back_progress_animator_sdk_reset(self.0.as_reference()))
    }
}
unsafe fn checked(error:*mut c_void)->Result<(),CallbackFailure>{
    if error.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(error))}
}
