// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure constructor SDK for the original Frame IRemoteAnimationRunner.Stub.
#[path="runner_abi.rs"]mod abi;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
pub use abi::Override as RunnerOverride;
/// # Safety
/// The descriptor's object/root callback are paired with this actual subclass.
pub unsafe fn new_runner(input:&RunnerOverride,class_name:&str)->Result<native_binder_constructor_sdk::LogicalBinder,CallbackFailure>{
    extern "C"{fn native_remote_animation_runner_sdk_new(input:*const RunnerOverride,class_name:native_binder_constructor_abi::Bytes,out:*mut Reference)->*mut std::ffi::c_void;}
    let mut output=std::mem::MaybeUninit::uninit();let failure=native_remote_animation_runner_sdk_new(input,
        native_binder_constructor_abi::Bytes{data:class_name.as_ptr(),length:class_name.len()},output.as_mut_ptr());
    if !failure.is_null(){return Err(CallbackFailure::from_owned_handle(failure));}
    Ok(native_binder_constructor_sdk::LogicalBinder::from_owned_reference(output.assume_init()))
}
