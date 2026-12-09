// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original Framework exception class units. Throwable fields remain in CoreOj;
//! each class supplies only its own declaration, constructors and overrides.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_os_exceptions;

pub mod android_exception;
pub mod android_runtime_exception;
pub mod bad_parcelable_exception;
pub mod bad_type_parcelable_exception;
pub mod parcel_format_exception;
pub mod remote_exception;
pub mod dead_object_exception;
pub mod dead_system_exception;
pub mod dead_system_runtime_exception;
pub mod transaction_too_large_exception;
pub mod service_specific_exception;
pub mod network_on_main_thread_exception;
pub mod file_uri_exposed_exception;
pub mod operation_canceled_exception;
/// Device-policy safety error data and its declaring Parcelable body.
pub mod unsafe_state;

use native_handler_runtime::CallbackFailure;
use native_throwable_print_abi::{Cause,BorrowedException};
use native_throwable_text_abi::CatchMembership;
use native_core_oj::native_throwable_text::platform_constructors::{ExceptionClass,ExceptionMessage,exception_fields};
fn declaration(name:&'static str,runtime:bool,parcel_code:i8,dead_system:bool)->ExceptionClass{
    ExceptionClass{name,runtime,parcel_code,dead_system,
        membership:if runtime{CatchMembership::Other}else{CatchMembership::Exception}}
}
fn construct(class:ExceptionClass,message:ExceptionMessage<'_>,cause:Option<Cause>,
    suppression:bool,writable:bool)->CallbackFailure{
    unsafe{native_throwable_sdk::constructor_failure(exception_fields(class,message,cause,suppression,writable))}
}
fn construct_checked(class:ExceptionClass,message:ExceptionMessage<'_>,cause:Option<Cause>,
    suppression:bool,writable:bool)->Result<CallbackFailure,CallbackFailure>{
    let original=unsafe{native_throwable_sdk::from_constructor(exception_fields(
        class,message,cause,suppression,writable))}?;
    Ok(original.into_callback_failure())
}
fn cause(value:Option<&CallbackFailure>)->Result<Cause,CallbackFailure>{
    match value{
        None=>Ok(Cause{context:std::ptr::null_mut(),release:None,describe:None,
            print_stack:None,readout:BorrowedException::UNAVAILABLE}),
        Some(value)=>native_throwable_sdk::retained_cause(value).ok_or_else(||value.clone()),
    }
}
fn message(value:&CallbackFailure)->Result<Option<&[u16]>,CallbackFailure>{
    let readout=native_throwable_sdk::borrowed_readout(value).ok_or_else(||value.clone())?;
    let root=unsafe{readout.root()}.ok_or_else(||value.clone())?;
    // The borrowed producer's immutable description remains owned by value.
    Ok(unsafe{(&*root.description).message()})
}

pub mod limit_exceeded_exception;
pub mod remote_mail_exception;
pub mod base64_data_exception;
pub mod malformed_json_exception;
pub mod time_format_exception;

pub mod zygote_security_exception;
pub mod super_not_called_exception;
