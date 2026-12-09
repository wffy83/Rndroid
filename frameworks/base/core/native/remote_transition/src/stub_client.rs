// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure SDK for the original generated Stub constructor.
use native_application_abi::Reference;
use native_binder_constructor_abi::{Bytes,Declaration};
use native_handler_runtime::CallbackFailure;
/// # Safety
/// Original constructor-issued callback fields and their true independent code.
pub unsafe fn new_stub(declaration:&Declaration,class_name:&str)
    ->Result<native_binder_constructor_sdk::LogicalBinder,CallbackFailure>{
    extern "C"{fn native_remote_transition_stub_sdk_new(declaration:*const Declaration,class:Bytes,out:*mut Reference)->*mut std::ffi::c_void;}
    let mut out=std::mem::MaybeUninit::uninit();let error=native_remote_transition_stub_sdk_new(declaration,
        Bytes{data:class_name.as_ptr(),length:class_name.len()},out.as_mut_ptr());
    if !error.is_null(){return Err(CallbackFailure::from_owned_handle(error));}
    Ok(native_binder_constructor_sdk::LogicalBinder::from_owned_reference(out.assume_init()))
}
