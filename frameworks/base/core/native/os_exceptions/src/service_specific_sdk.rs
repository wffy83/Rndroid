// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Stateless public API client. Exception fields/code stay in Framework.
use native_handler_failure_client::CallbackFailure;
use native_throwable_print_abi::BorrowedException;
extern "C"{
    fn native_service_specific_exception_sdk_new_message(code:i32,message:*const u16,length:usize)->native_throwable_sdk::ConstructorResult;
    fn native_service_specific_exception_sdk_error_code(original:BorrowedException,output:*mut i32)->bool;
}
/// Original public constructor, as an exception to be thrown by Binder ingress.
/// A failed construction returns that original failure, without another capture.
pub fn exception(code:i32,message:Option<&[u16]>)->CallbackFailure{
    let empty=[0u16;0];let value=message.unwrap_or(&empty);
    unsafe{native_throwable_sdk::constructor_failure(native_service_specific_exception_sdk_new_message(
        code,if message.is_some(){value.as_ptr()}else{std::ptr::null()},value.len()))}
}
/// Actual producer's original public errorCode after the caller's type dispatch.
/// # Safety
/// The borrowed exception and its original operations remain retained.
pub unsafe fn code_from_readout(original:BorrowedException)->Option<i32>{
    let mut value=0;
    native_service_specific_exception_sdk_error_code(original,&mut value).then_some(value)
}
