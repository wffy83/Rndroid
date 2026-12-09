// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless original Context/Vibrator API transport, no manager or device state.
use super::Context;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,mem::MaybeUninit};
impl Context{
    /// Original ContextImpl's real cached SystemVibrator. Its original fetcher
    /// constructs this non-null manager; all factory failures remain failures.
    pub fn vibrator(&self)->Result<native_vibrator_reference::VibratorReference,CallbackFailure>{
        extern "C"{fn native_context_sdk_vibrator(context:*const c_void,
            output:*mut native_vibrator_reference::VibratorReference)->*mut c_void;}
        let mut output=MaybeUninit::uninit();
        let error=unsafe{native_context_sdk_vibrator(self.as_abi().object.as_ptr(),output.as_mut_ptr())};
        if error.is_null(){Ok(unsafe{output.assume_init()})}
        else{Err(unsafe{CallbackFailure::from_owned_handle(error)})}
    }
}
