// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
//! Original Throwable/Exception superclass constructors used by platform classes.
//! Concrete class declarations remain in their Framework owner. No class registry,
//! hierarchy emulation or second set of Throwable fields is introduced here.
use native_throwable_print_abi::{BorrowedException,Cause};
use native_throwable_reference_sdk::{ConstructorResult,ThrowableReference};
use native_throwable_text_abi::Description;
use std::ffi::c_void;
extern "C"{fn native_stack_trace_capture()->*mut c_void;fn native_stack_trace_release(trace:*mut c_void);}

// Pure declaration types carry no constructor, capture or resident state.
// Their original public path remains available to same-build platform owners.
pub use native_throwable_text_abi::{ExceptionClass,ExceptionMessage};

/// Builds the shared original fields with independent suppression/stack options.
/// Holding table: cause / member / original exception / constructor failure or
/// final caused object drop. Text and capture are local owned values, never roots
/// for an enclosing component or supplying code image.
/// # Safety
/// Class facts describe the actual caller's concrete class. A supplied Cause
/// transfers one valid resident Throwable reference; None denotes the no-cause
/// constructor, while Some(null) denotes an initialized null cause.
pub unsafe fn exception_fields(class:ExceptionClass,message:ExceptionMessage<'_>,
    cause:Option<Cause>,suppression:bool,writable:bool)->ConstructorResult{
    let trace=if writable{native_stack_trace_capture()}else{std::ptr::null_mut()};
    if writable&&trace.is_null(){release_cause(cause);return oom()}
    let mut formatted=None;
    let message=match message{
        ExceptionMessage::Direct(message)=>message,
        ExceptionMessage::CauseToString=>{
            if let Some(cause)=cause.filter(|cause|!cause.context.is_null()){
                let text=cause.readout.format_to_string();
                if !text.failure.payload.is_null(){
                    let failure=text.failure;release_text(text.text);
                    if !trace.is_null(){native_stack_trace_release(trace)}release_cause(Some(cause));
                    return crate::native_throwable_sdk_owner::constructor_failure(failure);
                }
                if text.code!=native_throwable_print_abi::FormatCode::Complete{
                    let code=text.code;
                    release_text(text.text);if !trace.is_null(){native_stack_trace_release(trace)}
                    release_cause(Some(cause));
                    return if code==native_throwable_print_abi::FormatCode::Allocation{oom()}
                    else{crate::native_throwable_sdk_owner::invalid_constructor_metadata(
                        "Invalid Native Throwable formatter result")};
                }
                formatted=Some(text.text);
                let text=formatted.as_ref().unwrap();
                Some(if text.length==0{&[][..]}else{std::slice::from_raw_parts(text.units,text.length)})
            }else{None}
        }
    };
    let description=Description::utf16(class.name,message)
        .with_catch_membership(class.membership).with_parcel_exception_code(class.parcel_code);
    if let Some(text)=formatted{release_text(text)}
    if description.code()!=0{
        drop(description);if !trace.is_null(){native_stack_trace_release(trace)}
        release_cause(cause);return oom();
    }
    let leaf=super::leaf::create_fields(description,trace,suppression,writable,None);
    let mut operations=super::leaf::readout(leaf).operations;
    operations.runtime_exception=class.runtime;operations.dead_system=class.dead_system;
    let (data,retain,release)=if let Some(cause)=cause{
        let data=super::caused::append_owned_leaf_cause(leaf,cause);
        operations.print_stack=Some(super::caused::native_throwable_caused_print);
        operations.leaf_view=None;operations.root_view=Some(super::caused::native_throwable_caused_root_view);
        operations.get_cause=Some(super::caused::native_throwable_caused_get_cause);
        (data,super::caused::native_throwable_caused_retain as unsafe extern "C" fn(*mut c_void),
            super::caused::native_throwable_caused_release as unsafe extern "C" fn(*mut c_void))
    }else{(leaf,super::leaf::native_throwable_leaf_retain as unsafe extern "C" fn(*mut c_void),
        super::leaf::native_throwable_leaf_release as unsafe extern "C" fn(*mut c_void))};
    ConstructorResult{reference:ThrowableReference{data,retain,release,
        readout:BorrowedException{context:data,operations}},failure:std::ptr::null_mut()}
}
unsafe fn release_cause(cause:Option<Cause>){if let Some(cause)=cause{
    if let Some(release)=cause.release{release(cause.context)}
}}
unsafe fn release_text(text:native_system_output_abi::Text){if let Some(release)=text.release{release(text.context)}}
unsafe fn oom()->ConstructorResult{crate::native_throwable_sdk_owner::adopted_failure(
    crate::native_throwable_sdk_owner::native_out_of_memory_error_sdk_new())}
