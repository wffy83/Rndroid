// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Process priority's original native exception producer, with shared Throwable storage.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_process_priority;
#[cfg(not(native_framework_libcore))]
extern crate native_process_priority_error;

use native_throwable_print_abi::leaf;
use native_throwable_text_abi::{CatchMembership, Description};
use std::{ffi::{c_char, c_void, CStr}, ptr::NonNull};
pub use crate::native_process_priority_error::PriorityError;
extern "C" {
    fn native_process_set_thread_group_impl(tid: i32, group: i32, cpuset: bool,
        context: *mut c_void, report: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char));
    fn native_process_set_can_self_background_impl(background_ok: bool);
    fn native_process_set_thread_scheduler_impl(tid: i32, policy: i32, priority: i32,
        context: *mut c_void, report: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char));
    fn native_process_set_current_thread_priority_impl(priority: i32, context: *mut c_void,
        report: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char));
    fn native_process_set_thread_priority_impl(tid: i32, priority: i32, context: *mut c_void,
        report: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char));
    fn native_process_get_thread_priority_impl(tid: i32, output: *mut i32, context: *mut c_void,
        report: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char));
    fn native_process_my_tid_impl() -> i32;
    #[cfg(target_os="android")]
    fn native_process_get_rss_impl(pid: i32, output: *mut i64);
    fn native_stack_trace_capture() -> *mut c_void;
}
/// Direct same-platform Process.getRss native values, in total/file/anon/swap KiB order.
#[cfg(target_os="android")]
pub fn get_rss(pid: i32) -> [i64; 4] {
    let mut values = [0; 4];
    unsafe { native_process_get_rss_impl(pid, values.as_mut_ptr()); }
    values
}
// ABI-INTEROP: android_os_Process_setThreadPriority
unsafe extern "C" fn thrown(context: *mut c_void, class: *const c_char, message: *const c_char) {
    // The C++ owner invokes this at its error site. Capture precedes message allocation,
    // as the original Throwable constructor does; an unavailable trace is not an empty stack.
    let trace = native_stack_trace_capture();
    // class is an immutable literal in this same resident Process DSO, not a borrowed message.
    let class: &'static str = CStr::from_ptr(class).to_str().expect("Process class literal");
    let message = CStr::from_ptr(message).to_str().expect("original ASCII Process message");
    // These are the original C++ throw producer's literal classes, not a guess
    // from diagnostic text. Preserve the constructor's Binder/catch facts.
    let (membership, parcel_code) = match class {
        "java.lang.SecurityException" => (CatchMembership::Security, -1),
        "java.lang.IllegalArgumentException" => (CatchMembership::IllegalArgument, -3),
        "java.lang.RuntimeException" => (CatchMembership::Other, 0),
        _ => unreachable!("original Process priority throw class"),
    };
    let description = Description::utf8(class, Some(message))
        .with_catch_membership(membership).with_parcel_exception_code(parcel_code);
    *context.cast::<*mut c_void>() = leaf::native_throwable_leaf_create(description, trace);
}
/// Original Process.setThreadScheduler, including the same throw-site error leaf.
/// Same-platform consumers receive its typed result directly, with no handle transfer.
pub fn set_thread_scheduler(tid: i32, policy: i32, priority: i32) -> Result<(), PriorityError> {
    let mut error = std::ptr::null_mut::<c_void>();
    unsafe { native_process_set_thread_scheduler_impl(tid, policy, priority,
        (&mut error as *mut *mut c_void).cast(), thrown); }
    result(error)
}
/// Same-owner Process.setThreadGroupAndCpuset operation and concrete error result.
pub fn set_thread_group_and_cpuset(tid: i32, group: i32) -> Result<(), PriorityError> {
    let mut error = std::ptr::null_mut::<c_void>();
    unsafe { native_process_set_thread_group_impl(tid, group, true,
        (&mut error as *mut *mut c_void).cast(), thrown); }
    result(error)
}

/// Original Process.setThreadPriority(int): same current OS TID and error producer.
pub fn set_current_thread_priority(priority: i32) -> Result<(), PriorityError> {
    let mut error = std::ptr::null_mut::<c_void>();
    unsafe { native_process_set_current_thread_priority_impl(priority,
        (&mut error as *mut *mut c_void).cast(), thrown); }
    result(error)
}
/// Original Process.setThreadPriority(int tid, int priority).
pub fn set_thread_priority(tid: i32, priority: i32) -> Result<(), PriorityError> {
    let mut error = std::ptr::null_mut::<c_void>();
    unsafe { native_process_set_thread_priority_impl(tid, priority,
        (&mut error as *mut *mut c_void).cast(), thrown); }
    result(error)
}
/// Original getpriority scalar and exception remain separate until successful completion.
pub fn get_thread_priority(tid: i32) -> Result<i32, PriorityError> {
    let mut error = std::ptr::null_mut::<c_void>();
    let mut output = 0;
    unsafe { native_process_get_thread_priority_impl(tid, &mut output,
        (&mut error as *mut *mut c_void).cast(), thrown); }
    result(error)?;
    Ok(output)
}
/// Shared Process.myTid syscall; Rust consumers call this crate directly.
pub fn my_tid() -> i32 { unsafe { native_process_my_tid_impl() } }
/// The original API-34 GUARD_THREAD_PRIORITY=0 setting has no TLS side effect.
pub fn set_can_self_background(background_ok: bool) {
    unsafe { native_process_set_can_self_background_impl(background_ok); }
}
fn result(error: *mut c_void) -> Result<(), PriorityError> {
    match NonNull::new(error) { None => Ok(()), Some(error) => Err(unsafe { PriorityError::from_owned_handle(error.as_ptr()) }) }
}
#[cfg(target_os="android")]
mod platform {
    use super::*;
    extern "C" {
        fn native_process_get_thread_scheduler_impl(tid: i32, context: *mut c_void,
            report: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char)) -> i32;
        fn native_process_set_process_group_impl(pid: i32, group: i32, context: *mut c_void,
            report: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char));
        fn native_process_get_process_group_impl(pid: i32, context: *mut c_void,
            report: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char)) -> i32;
        fn native_process_set_process_frozen_impl(pid: i32, uid: i32, freeze: bool, context: *mut c_void,
            report: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char));
        fn native_process_get_exclusive_cores_impl(context: *mut c_void,
            report: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char),
            receive: unsafe extern "C" fn(*mut c_void, *const i32, usize));
    }
    pub fn get_thread_scheduler(tid: i32) -> Result<i32, PriorityError> {
        let mut error = std::ptr::null_mut::<c_void>();
        let value = unsafe { native_process_get_thread_scheduler_impl(tid,
            (&mut error as *mut *mut c_void).cast(), thrown) };
        result(error)?; Ok(value)
    }
    pub fn set_thread_group(tid: i32, group: i32) -> Result<(), PriorityError> {
        let mut error = std::ptr::null_mut::<c_void>();
        unsafe { native_process_set_thread_group_impl(tid, group, false,
            (&mut error as *mut *mut c_void).cast(), thrown); }
        result(error)
    }
    pub fn set_process_group(pid: i32, group: i32) -> Result<(), PriorityError> {
        let mut error = std::ptr::null_mut::<c_void>();
        unsafe { native_process_set_process_group_impl(pid, group,
            (&mut error as *mut *mut c_void).cast(), thrown); }
        result(error)
    }
    pub fn get_process_group(pid: i32) -> Result<i32, PriorityError> {
        let mut error = std::ptr::null_mut::<c_void>();
        let value = unsafe { native_process_get_process_group_impl(pid,
            (&mut error as *mut *mut c_void).cast(), thrown) };
        result(error)?; Ok(value)
    }
    pub fn set_process_frozen(pid: i32, uid: i32, freeze: bool) -> Result<(), PriorityError> {
        let mut error = std::ptr::null_mut::<c_void>();
        unsafe { native_process_set_process_frozen_impl(pid, uid, freeze,
            (&mut error as *mut *mut c_void).cast(), thrown); }
        result(error)
    }
    /// Holding table: values / member / one result array / transferred to caller;
    /// original_error / member / unchanged throw-site leaf / returned or dropped.
    struct Cores { values: Vec<i32>, original_error: *mut c_void, allocation_failed: bool }
    // ABI-INTEROP: android_os_Process_getExclusiveCores
    unsafe extern "C" fn core_error(context: *mut c_void, class: *const c_char, message: *const c_char) {
        let output = &mut *context.cast::<Cores>();
        thrown((&mut output.original_error as *mut *mut c_void).cast(), class, message);
    }
    // ABI-INTEROP: android_os_Process_getExclusiveCores
    unsafe extern "C" fn cores(context: *mut c_void, values: *const i32, count: usize) {
        let output = &mut *context.cast::<Cores>();
        output.allocation_failed = output.values.try_reserve_exact(count).is_err();
        if !output.allocation_failed { output.values.extend_from_slice(std::slice::from_raw_parts(values, count)); }
    }
    /// Original policy failure and result-array OOM stay distinct.
    pub fn get_exclusive_cores() -> Result<Vec<i32>, native_handler_runtime::CallbackFailure> {
        let mut output = Cores { values: Vec::new(), original_error: std::ptr::null_mut(), allocation_failed: false };
        unsafe { native_process_get_exclusive_cores_impl((&mut output as *mut Cores).cast(), core_error, cores); }
        if let Err(error) = result(output.original_error) {
            return Err(unsafe { native_handler_runtime::CallbackFailure::from_uncaught(error.into_uncaught()) });
        }
        if output.allocation_failed { return Err(native_throwable_sdk::out_of_memory_failure()); }
        Ok(output.values)
    }
}
#[cfg(target_os="android")]
pub use platform::*;

// These four public SDK entries serve actual APP images. Platform Rust consumers
// use this crate's typed methods above; neither the producer nor C++ helper enters APPs.
/// # Safety
/// output borrows one writable i32 for this synchronous public SDK result.
// API: M:android.os.Process#getThreadPriority(int)
#[no_mangle]
pub unsafe extern "C" fn native_process_get_thread_priority(tid: i32, output: *mut i32) -> *mut c_void {
    match get_thread_priority(tid) {
        Ok(value) => { *output = value; std::ptr::null_mut() },
        Err(error) => error.into_owned_handle(),
    }
}
// API: M:android.os.Process#setThreadPriority(int)
#[no_mangle]
pub extern "C" fn native_process_set_current_thread_priority(priority: i32) -> *mut c_void {
    match set_current_thread_priority(priority) { Ok(()) => std::ptr::null_mut(), Err(error) => error.into_owned_handle() }
}
// API: M:android.os.Process#setThreadPriority(int,int)
#[no_mangle]
pub extern "C" fn native_process_set_thread_priority(tid: i32, priority: i32) -> *mut c_void {
    match set_thread_priority(tid, priority) { Ok(()) => std::ptr::null_mut(), Err(error) => error.into_owned_handle() }
}
// API: M:android.os.Process#myTid()
#[no_mangle]
pub extern "C" fn native_process_my_tid() -> i32 { my_tid() }
