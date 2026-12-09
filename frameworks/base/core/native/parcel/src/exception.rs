// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original Parcel exception policy and consumed-data check, resident once in framework.jar.#[allow(unused_imports)] // Some consumers are feature/test gated.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_parcel_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_array_map_sdk_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;
#[cfg(not(native_framework_libcore))]
extern crate native_log_wtf;
#[cfg(not(native_framework_libcore))]
extern crate native_os_exceptions;
#[cfg(not(native_framework_libcore))]
use native_framework::native_parcel_file_descriptor;
#[cfg(not(native_framework_libcore))]
extern crate native_parcelable_exception;
#[cfg(not(native_framework_libcore))]
extern crate native_size_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_sparse_array;

use native_utf16::EncodeUtf16 as _;

/// Original selected Parcel array/value decoding. Parcelable fields and creator facts
/// remain in their declaring value owners; common Parcel wire/control flow stays here.
pub mod value;
/// Original typed Parcelable containers, with declaring Creator and live source operations.
pub mod typed;
/// Real Parcel calls used by LongSparseArray.StringParcelling.
pub mod long_sparse_string;
/// Parcel's original native storage, two object pools and basic value operations.
pub mod parcel;
/// Same original Parcelable declarations, owned once in the existing thin Parcel IO crate.
pub use crate::native_parcel_value_io::parcelable;
/// Original Binder/FD methods, sharing Parcel storage and Core-owned lists.
pub mod binder_fd;
/// Original PooledStringReader, borrowing the same Parcel and its helper.
pub mod pooled_string_reader;
/// Original PooledStringWriter, borrowing the same Parcel and its helper.
pub mod pooled_string_writer;
mod native;
mod reply_error;
use binder::binder_impl::BorrowedParcel;
use native_handler_runtime::CallbackFailure;
use native_throwable_print_abi::BorrowedException;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};

/// Read the original lite/fat transaction reply header. AppOps is handled once before
/// StrictMode; the latter keeps its existing libbinder callback, storage and thread policy.
/// The returned exception code leaves the nullable message/body unread in this same Parcel.
pub fn read_exception_code(reply: &BorrowedParcel<'_>) -> Result<i32, CallbackFailure> {
    use native_binder_death::proxy::read_int;
    let position = reply.get_data_position();
    let code = read_int(reply);
    #[cfg(target_os = "android")]
    let (position, code) = if code == -127 {
        crate::native_appops_framework_noted::read_and_log_noted_appops(reply)?;
        (reply.get_data_position(), read_int(reply))
    } else { (position, code) };
    if code != -128 { return Ok(code); }
    if read_int(reply) == 0 {
        crate::native_log_output::error(crate::native_log_output::MAIN, "Parcel",
            "Unexpected zero-sized Parcel reply header.");
    }
    // Only the StrictMode header is replayed. AppOps callbacks/collection must not repeat.
    // The mature reader invokes the original StrictMode callback and restores its own cursor.
    unsafe { reply.set_data_position(position) }.map_err(binder::Status::from).map_err(status)?;
    let result: binder::Status = reply.read().map_err(binder::Status::from).map_err(status)?;
    if result.is_ok() { Ok(0) } else { Err(status(result)) }
}

/// Original writeNoException: AppOps prefix first, then the existing libbinder StrictMode
/// header. No reply is cleared or rewound, and an error preserves its committed prefix.
pub fn write_no_exception(reply: &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
    #[cfg(target_os = "android")]
    crate::native_appops_framework_noted::prefix_parcel_with_appops_if_needed(reply)?;
    extern "C" {
        // Existing Rust/C++ seam to the original Parcel::writeNoException, not an owner RPC.
        fn native_framework_parcel_write_no_exception_body(parcel: *mut std::ffi::c_void) -> i32;
    }
    use binder::unstable_api::AsNative;
    let result = unsafe { native_framework_parcel_write_no_exception_body(reply.as_native_mut().cast()) };
    if result == 0 { Ok(()) } else {
        Err(status(native_binder_death::proxy::parcel_write_failure(result)))
    }
}

/// Original writeException path for actual scalar and ParcelableException producers.
/// The same error is kept through every callback; code zero commits its header before the
/// original error escapes. Parcelable error bodies remain in their separate declaring owners.
pub fn write_scalar_exception(reply: &mut BorrowedParcel<'_>,
    original: &CallbackFailure) -> Result<(), CallbackFailure> {
    #[cfg(target_os = "android")]
    crate::native_appops_framework_noted::prefix_parcel_with_appops_if_needed(reply)?;
    let readout = native_throwable_sdk::borrowed_readout(original);
    let root = readout.and_then(|value| unsafe { value.root() });
    let description = root.and_then(|root| unsafe { root.description.as_ref() });
    let code = description.and_then(|description| description.parcel_exception_code()).unwrap_or(0);
    // No actual scalar producer owns a Parcelable body. Do not issue its header without
    // the declaring owner's positive data/creator capability or relabel its error as scalar.
    let parcelable = crate::native_parcelable_exception::ParcelableException::from_failure(original);
    if !(-8..=0).contains(&code) && !(code == -9 && parcelable.is_some()) {
        return Err(original.clone());
    }
    native_binder_death::proxy::write_int(reply, i32::from(code)).map_err(status)?;
    #[cfg(native_framework_libcore)]
    crate::native_strictmode_runtime::clear_gathered_violations();
    #[cfg(not(native_framework_libcore))]
    {
        extern "C" { fn native_strictmode_callback_clear_gathered_violations(); }
        unsafe { native_strictmode_callback_clear_gathered_violations(); }
    }
    if code == 0 {
        if let Some(readout) = readout {
            if native_binder_death::is_remote_callback_failure(original)
                || (!readout.operations.runtime_exception && unsafe { readout.is_exception() }) {
                let cause = native_throwable_sdk::retained_cause(original)
                    .ok_or_else(|| original.clone())?;
                return Err(native_throwable_sdk::runtime_exception_cause(cause));
            }
        }
        // Runtime failures are rethrown unchanged. Unknown Native failures likewise escape
        // owned to the actual caller; they are not guessed to be checked or successful.
        return Err(original.clone());
    }
    let readout = readout.expect("scalar producer supplied its own error fields");
    let description = description.expect("scalar code came from these retained fields");
    native_binder_death::proxy::write_string16(reply, description.message()).map_err(status)?;
    unsafe { write_exception_stack_trace(reply, readout) }?;
    if code == -9 {
        use crate::native_parcel_value_io::Write;
        let size_position = reply.get_data_position();
        native_binder_death::proxy::write_int(reply, 0).map_err(status)?;
        reply.write_string(Some(crate::native_parcelable_exception::CLASS_NAME_UTF16)).map_err(status)?;
        parcelable.expect("actual declaring producer checked before header").write_to_parcel(
            reply, crate::native_parcel_value_io::parcelable::PARCELABLE_WRITE_RETURN_VALUE)?;
        let end = reply.get_data_position();
        unsafe { reply.set_data_position(size_position) }.map_err(binder::Status::from).map_err(status)?;
        native_binder_death::proxy::write_int(reply, end.wrapping_sub(size_position)).map_err(status)?;
        unsafe { reply.set_data_position(end) }.map_err(binder::Status::from).map_err(status)?;
    } else if code == -8 {
        let service = unsafe {
            crate::native_os_exceptions::service_specific_exception::code_from_readout(readout)
        }.ok_or_else(|| original.clone())?;
        native_binder_death::proxy::write_int(reply, service).map_err(status)?;
    }
    Ok(())
}

/// Original Parcel.readException for the ordinary synchronous Framework producer in
/// recover_original_sync_failure. Its scalar writer emits 0 or -1..=-8, a nullable UTF-16
/// message, then the original remote-stack payload. C++ AIDL Status replies keep
/// their separate decoder. A gathered-StrictMode success header uses the same
/// mature Status reader and its installed original StrictMode callback; ordinary
/// exception messages/stacks still use the original Framework reader below.
/// The original AppOps prefix is consumed before either exception representation.
/// ParcelableException uses its declaring CREATOR; other owners keep their existing Status path.
pub fn read_original_sync_exception(reply: &BorrowedParcel<'_>) -> binder::Result<()> {
    use native_binder_death::proxy::read_string16_original;
    let status_error = native_binder_failure_sdk::callback_failure_to_status;
    let code = read_exception_code(reply).map_err(status_error)?;
    if code == 0 { return Ok(()); }
    // The whole nullable message and remote-stack String are read before createException.
    // A String read/copy failure is its own failure, never a null or empty message.
    let exception_start = reply.get_data_position().wrapping_sub(4);
    let message = read_string16_original(reply).map_err(status_error)?;
    read_exception_body(reply, code, message.as_deref(), Some(exception_start))
}

/// Original readException(code,msg) for the scalar family, after its caller has consumed
/// the message. DatabaseUtils delegates only its ordinary fallback here. The same Parcel
/// cursor still points at the remote-stack header; nullable message is borrowed to RETURN.
pub fn read_exception_with_message(reply: &BorrowedParcel<'_>, code: i32,
    message: Option<&[u16]>) -> binder::Result<()> {
    read_exception_body(reply, code, message, None)
}

fn read_exception_body(reply: &BorrowedParcel<'_>, code: i32,
    message: Option<&[u16]>, replay_start: Option<i32>) -> binder::Result<()> {
    use binder::{ExceptionCode as E, Status, StatusCode};
    use native_binder_death::proxy::{read_int, read_string16_original};
    let status_error = native_binder_failure_sdk::callback_failure_to_status;
    let remote_stack = if read_int(reply) > 0 {
        read_string16_original(reply).map_err(status_error)?
    } else { None };
    let service_code = if code == -8 { read_int(reply) } else { 0 };
    let original = if code == -9 {
        let size_start = reply.get_data_position();
        let size = read_int(reply);
        if size > 0 {
            match read_string16_original(reply).map_err(status_error)? {
                Some(name) if name.iter().copied().eq(crate::native_parcelable_exception::CLASS_NAME.encode_utf16()) => {
                    crate::native_parcelable_exception::CREATOR.create_from_parcel(&mut &*reply)
                        .map(|value| value.into_failure()).map_err(status_error)?
                }
                // readParcelable(null name) returns null. createException then uses
                // its ordinary unknown-code Runtime fallback BEFORE the remote cause.
                None => reply_error::create_scalar(code, message, 0).map_err(status_error)?,
                _ => {
                    // Unrelated Parcelable owners keep the pre-existing mature Status
                    // reader. No new creator, class fallback or successful decode is issued.
                    if let Some(start) = replay_start {
                        unsafe { reply.set_data_position(start)?; }
                        let original: Status = reply.read()?;
                        return Err(original);
                    }
                    // DatabaseUtils has already consumed code/message; retain its native
                    // Status transport without claiming a declaring-owner payload. Apply
                    // the same size validation/cursor as Status::readFromParcel.
                    let end = size_start.checked_add(size).filter(|end| *end <= reply.get_data_size())
                        .ok_or(StatusCode::UNKNOWN_ERROR)?;
                    unsafe { reply.set_data_position(end)?; }
                    return Err(Status::new_exception_str(E::PARCELABLE, message.map(String::from_utf16_lossy)));
                }
            }
        } else {
            let suffix = " [missing Parcelable]";
            let message = message.unwrap_or(&[110, 117, 108, 108]);
            let length = message.len().checked_add(suffix.len()).filter(|length| *length <= i32::MAX as usize)
                .ok_or_else(|| status_error(native_throwable_sdk::out_of_memory_failure()))?;
            let mut text = Vec::new();
            text.try_reserve_exact(length).map_err(|_| status_error(native_throwable_sdk::out_of_memory_failure()))?;
            text.extend_from_slice(message);
            text.extend(suffix.encode_utf16());
            unsafe { native_throwable_sdk::from_constructor(native_core_oj::native_throwable_sdk_owner::
                native_runtime_exception_sdk_new_message(text.as_ptr(), text.len())) }
                .map(|value| value.into_callback_failure()).map_err(status_error)?
        }
    } else { reply_error::create_scalar(code, message, service_code).map_err(status_error)? };
    let original = match remote_stack {
        Some(stack) => reply_error::append_remote_stack(original, &stack).map_err(status_error)?,
        None => original,
    };
    // AStatus is only the transport summary. The same owned error retains the exact nullable
    // UTF16, capture and cause; converting this summary to UTF8 does not replace those fields.
    let scalar = message.map(String::from_utf16_lossy);
    let transport = match code {
        -1 => Status::new_exception_str(E::SECURITY, scalar),
        -2 => Status::new_exception_str(E::BAD_PARCELABLE, scalar),
        -3 => Status::new_exception_str(E::ILLEGAL_ARGUMENT, scalar),
        -4 => Status::new_exception_str(E::NULL_POINTER, scalar),
        -5 => Status::new_exception_str(E::ILLEGAL_STATE, scalar),
        -6 => Status::new_exception_str(E::NETWORK_MAIN_THREAD, None::<String>),
        -7 => Status::new_exception_str(E::UNSUPPORTED_OPERATION, scalar),
        -8 => Status::new_service_specific_error_str(service_code, scalar),
        -9 => Status::new_exception_str(E::PARCELABLE, scalar),
        _ => return Err(status_error(original)),
    };
    Err(native_binder_failure_sdk::callback_failure_with_status(original, transport))
}

// Existing Rust/C++ language seam to SystemClock's one libutils-backed provider.
// Reading the clock does not require the SystemClock network-time client or its
// TimeDetector -> BinderProxy -> Parcel graph. No clock algorithm/state is copied.
extern "C" { fn native_system_clock_elapsed_realtime_millis() -> i64; }

static PARCEL_EXCEPTION_STACK_TRACE: AtomicBool = AtomicBool::new(false);
static LAST_WRITE_EXCEPTION_STACK_TRACE: AtomicI64 = AtomicI64::new(0);

/// Original Parcel.setStackTraceParceling process setting; does not reset the last-write time.
pub fn set_stack_trace_parceling(enabled: bool) {
    PARCEL_EXCEPTION_STACK_TRACE.store(enabled, Ordering::Relaxed);
}

fn status(error: binder::Status) -> CallbackFailure {
    native_binder_failure_sdk::status_to_callback_failure(error)
}

fn stack_failure(result: native_throwable_print_abi::CallResult) -> CallbackFailure {
    use native_throwable_print_abi::{CallResult, FormatCode};
    match result {
        CallResult::FormatCode(FormatCode::Allocation) => native_throwable_sdk::out_of_memory_failure(),
        result => crate::native_log_output::LogPrintFailure::into_callback_failure(result),
    }
}

/// Original post-message stack header, including its two toggle reads and strict 1000ms bound.
/// # Safety
/// reply is the original live reply Parcel; original's capture/readout remains retained through
/// this call. Positions saved here belong to this Parcel's already-written data.
pub unsafe fn write_exception_stack_trace(reply: &mut BorrowedParcel<'_>,
    original: BorrowedException) -> Result<(), CallbackFailure> {
    use native_binder_death::proxy::{write_int, write_string16};
    let now = if PARCEL_EXCEPTION_STACK_TRACE.load(Ordering::Relaxed) {
        unsafe { native_system_clock_elapsed_realtime_millis() }
    } else { 0 };
    if !PARCEL_EXCEPTION_STACK_TRACE.load(Ordering::Relaxed)
        || now.wrapping_sub(LAST_WRITE_EXCEPTION_STACK_TRACE.load(Ordering::SeqCst)) <= 1000 {
        return write_int(reply, 0).map_err(status);
    }
    // Java's volatile load/store are not a compare/exchange or serialized rate limiter.
    // Store before getStackTrace/header writing, preserving the original failure prefix.
    LAST_WRITE_EXCEPTION_STACK_TRACE.store(now, Ordering::SeqCst);
    let size_position = reply.get_data_position();
    write_int(reply, 0).map_err(status)?;
    let stack = native_core_oj::native_throwable_text::exception_stack_trace_prefix(original)
        .map_err(stack_failure)?;
    write_string16(reply, Some(&stack)).map_err(status)?;
    let payload_position = reply.get_data_position();
    reply.set_data_position(size_position).map_err(binder::Status::from).map_err(status)?;
    write_int(reply, payload_position.wrapping_sub(size_position)).map_err(status)?;
    reply.set_data_position(payload_position).map_err(binder::Status::from).map_err(status)
}

/// Original Parcel.enforceNoDataAvail, with the actual BadParcelableException(String) producer.
/// The same borrowed Parcel retains its cursor and bytes; this check does not issue Binder IPC
/// or classify unrelated Parcel/decoder failures as BadParcelableException.
pub fn enforce_no_data_avail(parcel: &BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
    let unread = parcel.get_data_size().wrapping_sub(parcel.get_data_position());
    if unread <= 0 { return Ok(()); }
    let message: Vec<u16> = format!("Parcel data not fully consumed, unread size: {unread}")
        .to_utf16_vec();
    Err(unsafe {
        native_throwable_sdk::constructor_failure(
            native_binder_death::proxy::native_bad_parcelable_exception_sdk_new_message(
                message.as_ptr(), message.len(),
            ),
        )
    })
}

/// Original public Parcel.enforceNoDataAvail on this same borrowed native Parcel.
/// # Safety
/// `parcel` is a live NDK Parcel borrowed synchronously by the actual generated Stub.
/// The returned nullable owned failure must be adopted exactly once.
// API: M:android.os.Parcel#enforceNoDataAvail()
#[no_mangle]
pub unsafe extern "C" fn native_parcel_sdk_enforce_no_data_avail(
    parcel: *const std::ffi::c_void,
) -> *mut std::ffi::c_void {
    let parcel = BorrowedParcel::from_raw(parcel.cast_mut().cast())
        .expect("generated Stub borrows its original Parcel");
    enforce_no_data_avail(&parcel).err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
