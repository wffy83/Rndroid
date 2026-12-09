// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure SDK for the actual Frame callback superclass constructor.
#[path="back_callback_abi.rs"]mod abi;
pub use abi::Override as BackOverride;
use native_application_abi::Reference;
use native_binder_constructor_abi::Bytes;
use native_handler_runtime::CallbackFailure;
/// # Safety
/// The descriptor matches the actual same subclass and complete root callback.
pub unsafe fn new_back_callback(input:&BackOverride,class_name:&str)
    ->Result<native_binder_constructor_sdk::LogicalBinder,CallbackFailure>{
    extern "C"{fn native_back_callback_sdk_new(input:*const BackOverride,class:Bytes,out:*mut Reference)->*mut std::ffi::c_void;}
    let mut out=std::mem::MaybeUninit::uninit();let failure=native_back_callback_sdk_new(input,
        Bytes{data:class_name.as_ptr(),length:class_name.len()},out.as_mut_ptr());
    if !failure.is_null(){return Err(CallbackFailure::from_owned_handle(failure));}
    Ok(native_binder_constructor_sdk::LogicalBinder::from_owned_reference(out.assume_init()))
}
