// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure API SDK; no APP singleton, preferences or key-state implementation.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,mem::MaybeUninit};
extern "C"{
    fn native_text_key_listener_default(out:*mut Reference)->*mut c_void;
    fn native_text_key_listener_release(value:*const Reference)->*mut c_void;
}
/// Actual TextKeyListener.getInstance().release(), in that original order.
pub fn release_default()->Result<(),CallbackFailure>{unsafe{
    let mut out=MaybeUninit::uninit();check(native_text_key_listener_default(out.as_mut_ptr()))?;
    let same=out.assume_init();check(native_text_key_listener_release(&same))
}}
unsafe fn check(value:*mut c_void)->Result<(),CallbackFailure>{
    if value.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(value))}
}
