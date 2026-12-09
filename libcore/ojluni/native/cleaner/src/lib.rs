// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original sun.misc.Cleaner.clean Throwable disposition, shared by the reached
//! FileChannel Unmapper and SharedMemory Closer/Unmapper. No GC/reference queue,
//! cleaner thread, object registry or independent state is introduced here.

#[cfg(not(native_framework_libcore))]
extern crate self as native_sun_misc_cleaner;
#[cfg(not(native_framework_libcore))]
extern crate native_throwable_text;

#[cfg(target_os = "android")]
use crate::native_runtime_shutdown as runtime_shutdown;
#[cfg(not(target_os = "android"))]
use native_runtime_shutdown as runtime_shutdown;
use native_throwable_print_abi::Cause;
#[cfg(not(target_os = "android"))]
use native_throwable_print_abi::caused;
use native_throwable_text_abi::Description;
use std::ffi::c_void;
extern "C" {fn native_stack_trace_capture()->*mut c_void;}
/// Consumes the SAME failed Runnable's original Throwable. Cleaner already
/// removed itself before invoking that Runnable, so no failure rolls it back.
/// A returned print failure still belongs to the caller's original completion:
/// an explicit API propagates it, while final retirement must apply its actual
/// outer error disposition after cleanup. This function does not report it.
/// # Safety
/// Cause is owned, resident and valid through its final release RETURN.
pub unsafe fn failed(cause:Cause)->Option<native_thread_abi::UncaughtFailure>{
    #[cfg(native_framework_libcore)]
    let lease = crate::native_system_output::OutputLease::acquire(true);
    #[cfg(native_framework_libcore)]
    let stream = lease.as_raw();
    #[cfg(not(native_framework_libcore))]
    let stream = native_system_output_abi::native_system_output_acquire(true);
    let printing=if stream.is_null(){
        // Original null System.err skips Error construction, never Runtime.exit.
        drop_cause(cause);None
    }else{
        #[cfg(target_os = "android")]
        {
        // The original Error constructor captures before publishing its message/cause.
        // Keep its real capture/Description failures: neither is a successful empty
        // stack. This is one Native diagnostic record, not a Java root/leaf allocation.
        let trace=native_stack_trace_capture();
        let mut description=None;
        let printing=if trace.is_null(){
            native_system_output_abi::CallResult::FormatCode(
                native_system_output_abi::FormatCode::Allocation)
        }else if native_thread_abi::native_stack_trace_info(trace).error!=0{
            native_system_output_abi::CallResult::FormatCode(
                native_system_output_abi::FormatCode::UnsupportedReadout)
        }else{
            description=Some(Description::utf8("java.lang.Error",Some("Cleaner terminated abnormally")));
            let description=description.as_ref().expect("completed primary diagnostic construction");
            if description.code()!=0{
                native_system_output_abi::CallResult::FormatCode(
                    native_system_output_abi::FormatCode::Allocation)
            }else{
                #[cfg(native_framework_libcore)]
                let target = crate::native_throwable_text::native_throwable_print_stream_target(stream);
                #[cfg(not(native_framework_libcore))]
                let target = native_throwable_print_abi::native_throwable_print_stream_target(stream);
                // Opaque callback failures retain their actual data and Display. Only
                // a completed primary reaches the original whole-print lock/virtuals.
                crate::native_throwable_text::print_native_with_cause(
                    description,trace,&cause,&target)
            }
        };
        if !trace.is_null(){native_thread_abi::native_stack_trace_release(trace);}
        drop(description);
        drop_cause(cause);
        Some(printing)
        }
        #[cfg(not(target_os = "android"))]
        {
        // The reference Host DSO keeps its existing producer and ABI. Device
        // owners above call the one shared Native printer directly in Rust.
        let root=caused::native_throwable_caused_create(
            Description::utf8("java.lang.Error",Some("Cleaner terminated abnormally")),
            native_stack_trace_capture(),cause);
        let target=native_throwable_print_abi::native_throwable_print_stream_target(stream);
        let printing=caused::native_throwable_caused_print(root,&target);
        caused::native_throwable_caused_release(root);Some(printing)
        }
    };
    #[cfg(native_framework_libcore)]
    drop(lease);
    #[cfg(not(native_framework_libcore))]
    native_system_output_abi::native_system_output_release(stream);
    if let Some(result)=printing{
        if !matches!(result,native_thread_abi::OutputResult::Complete){
            return Some(native_thread_client::output_failure_to_uncaught(result));
        }
    }
    runtime_shutdown::exit(1)
}
/// Same Cleaner failure disposition for one owned Native operation error.
/// No Java root/readout is required. The original payload becomes the cause
/// once and remains owned through the complete diagnostic and stream release.
/// # Safety
/// failure owns the matching payload/diagnostic functions through RETURN.
pub unsafe fn failed_native(failure:native_thread_abi::UncaughtFailure)
    ->Option<native_thread_abi::UncaughtFailure>{
    failed(Cause{context:failure.error.payload,release:failure.error.destroy,
        describe:failure.error.describe,print_stack:failure.print_stack,readout:failure.readout})
}
unsafe fn drop_cause(cause:Cause){if let Some(release)=cause.release{release(cause.context);}}
