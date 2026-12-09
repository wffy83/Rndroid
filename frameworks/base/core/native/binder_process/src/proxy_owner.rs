// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/BinderProxy.java
//   Copyright (C) 2006 The Android Open Source Project

//! Original Framework BinderProxy/Parcel API implementation, folded only into Frame.
//! APP SDKs retain stateless declarations and reach this owner through existing Android APIs.

#[cfg(not(native_framework_libcore))]
extern crate self as native_binder_proxy_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_parcel_owner;

use binder::binder_impl::{BorrowedParcel, IBinderInternal, Parcel};
use binder::unstable_api::AsNative;
use binder::{SpIBinder, Status, StatusCode};
use native_binder_death::proxy::{self, Reply};
use native_binder_failure_sdk::{BinderReply, BinderTransactResult, BinderTransactionFailure, StatusRef};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

// The C linker does not compare declarations. Keep all three real exports tied
// to the very same complete signatures used by the stateless SDK declarations.
const _: native_binder_failure_sdk::BinderTransactApi = native_binder_sdk_transact;
const _: native_binder_failure_sdk::ParcelReadExceptionApi = native_parcel_sdk_read_exception;
const _: native_binder_failure_sdk::ParcelWriteNoExceptionApi = native_framework_parcel_write_no_exception;

extern "C" {
    fn native_framework_binder_proxy_prepare(target: *mut c_void, descriptor: *const u16,
        length: usize) -> *mut c_void;
    fn native_framework_binder_proxy_transact(target: *mut c_void, code: u32,
        request: *mut c_void, reply: *mut *mut c_void, flags: u32, wants_reply: bool) -> i32;
}

unsafe fn prepare(target: *mut c_void, descriptor: Option<&[u16]>,
    prepared: Option<Parcel>) -> Parcel {
    if let Some(parcel) = prepared { return parcel; }
    match descriptor {
        None => Parcel::new(),
        Some(descriptor) => Parcel::from_raw(native_framework_binder_proxy_prepare(target,
            descriptor.as_ptr(), descriptor.len()).cast()).expect("original Parcel allocation"),
    }
}

/// Original same-build platform entry, without a Rust-owner C round trip.
pub fn transact<F>(target: &SpIBinder, descriptor: Option<&[u16]>, prepared: Option<Parcel>,
    code: u32, flags: u32, wants_reply: bool, write: F) -> binder::Result<Reply>
where F: FnOnce(BorrowedParcel<'_>) -> binder::Result<()> {
    let raw = target.as_native().cast_mut().cast();
    let request = unsafe { prepare(raw, descriptor, prepared) };
    transact_request(raw, code, flags, wants_reply, request, write)
}

fn transact_request<F>(target: *mut c_void, code: u32, flags: u32, wants_reply: bool,
    mut request: Parcel, write: F) -> binder::Result<Reply>
where F: FnOnce(BorrowedParcel<'_>) -> binder::Result<()> {
    write(request.borrowed())?;
    transact_prepared(target, code, flags, wants_reply, request)
}

#[inline(never)]
fn transact_prepared(target: *mut c_void, code: u32, flags: u32, wants_reply: bool,
    mut request: Parcel) -> binder::Result<Reply> {
    let size = request.get_data_size();
    let previous = crate::native_appops_framework_noted::pause_noted_appops_collection()
        .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
    let flags = if flags & binder::binder_impl::FLAG_ONEWAY == 0
        && crate::native_appops_framework_noted::is_listening_for_op_noted() {
        flags | 2 // IBinder.FLAG_COLLECT_NOTED_APP_OPS, independent of reply nullability.
    } else { flags };
    let mut reply = std::ptr::null_mut();
    let status = unsafe { native_framework_binder_proxy_transact(target, code,
        request.as_native_mut().cast(), &mut reply, flags, wants_reply) };
    let parcel = unsafe { Parcel::from_raw(reply.cast()) };
    let result = match status {
        0 => Ok(Reply { handled: true, parcel }),
        code if code == StatusCode::UNKNOWN_TRANSACTION as i32 => Ok(Reply { handled: false, parcel }),
        code => Err(proxy::transaction_failure(code, size)),
    };
    crate::native_appops_framework_noted::resume_noted_appops_collection(previous)
        .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
    result
}

/// Original prepared Binder request, including its interface token.
pub fn transact_parcel<F>(target: &SpIBinder, code: u32, flags: u32, wants_reply: bool,
    write: F) -> binder::Result<Reply>
where F: FnOnce(BorrowedParcel<'_>) -> Result<(), StatusCode> {
    transact_request(target.as_native().cast_mut().cast(), code, flags, wants_reply,
        target.prepare_transact()?, |data| write(data).map_err(Status::from))
}

/// Original Parcel.obtain() request with a scalar writer result.
pub fn transact_plain<F>(target: &SpIBinder, code: u32, flags: u32, wants_reply: bool,
    write: F) -> binder::Result<Reply>
where F: FnOnce(BorrowedParcel<'_>) -> Result<(), StatusCode> {
    transact_plain_typed(target, code, flags, wants_reply,
        |data| write(data).map_err(Status::from))
}

/// Original Parcel.obtain() request retaining the writer's Status.
pub fn transact_plain_typed<F>(target: &SpIBinder, code: u32, flags: u32, wants_reply: bool,
    write: F) -> binder::Result<Reply>
where F: FnOnce(BorrowedParcel<'_>) -> binder::Result<()> {
    transact(target, None, None, code, flags, wants_reply, write)
}

/// Original BinderProxy request using the selected interface descriptor.
pub fn transact_with_descriptor<F>(target: &SpIBinder, descriptor: &[u16], code: u32,
    flags: u32, wants_reply: bool, write: F) -> binder::Result<Reply>
where F: FnOnce(BorrowedParcel<'_>) -> Result<(), StatusCode> {
    transact_with_descriptor_typed(target, descriptor, code, flags, wants_reply,
        |data| write(data).map_err(Status::from))
}

/// Original BinderProxy request with the exact typed writer failure.
pub fn transact_with_descriptor_typed<F>(target: &SpIBinder, descriptor: &[u16], code: u32,
    flags: u32, wants_reply: bool, write: F) -> binder::Result<Reply>
where F: FnOnce(BorrowedParcel<'_>) -> binder::Result<()> {
    transact(target, Some(descriptor), None, code, flags, wants_reply, write)
}

/// The SDK reply shape for platform consumers with a writer returning Status.
pub fn transact_status<F>(target: &SpIBinder, descriptor: Option<&[u16]>, prepared: Option<Parcel>,
    code: u32, flags: u32, wants_reply: bool, write: F) -> binder::Result<BinderReply>
where F: FnOnce(BorrowedParcel<'_>) -> binder::Result<()> {
    transact(target, descriptor, prepared, code, flags, wants_reply, write)
        .map(|reply| BinderReply { handled: reply.handled, parcel: reply.parcel })
}

/// The original callback writer, retaining its unchecked failure before any IPC begins.
pub fn transact_with_callback<F>(target: &SpIBinder, descriptor: &[u16], code: u32, flags: u32,
    wants_reply: bool, write: F) -> Result<BinderReply, BinderTransactionFailure>
where F: FnOnce(BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
    let raw = target.as_native().cast_mut().cast();
    let mut request = unsafe { prepare(raw, Some(descriptor), None) };
    write(request.borrowed()).map_err(|failure| BinderTransactionFailure {
        failure, remote_exception: false,
    })?;
    transact_prepared(raw, code, flags, wants_reply, request)
        .map(|reply| BinderReply { handled: reply.handled, parcel: reply.parcel })
        .map_err(transaction_failure)
}

fn transaction_failure(status: Status) -> BinderTransactionFailure {
    BinderTransactionFailure {
        remote_exception: native_binder_death::is_remote_aidl_exception_status(&status),
        failure: native_binder_failure_sdk::status_to_callback_failure(status),
    }
}

/// Actual writeNoException producer: live AppOps prefix precedes the existing StrictMode body.
pub fn write_no_exception(parcel: &mut BorrowedParcel<'_>) -> binder::Result<()> {
    crate::native_parcel_owner::write_no_exception(parcel)
        .map_err(native_binder_failure_sdk::callback_failure_to_status)
}

/// Shared Parcel exception/header reader. Native AIDL transport summaries retain their
/// original Status, while scalar Framework error data is decoded once in its Parcel owner.
pub fn read_exception(parcel: &BorrowedParcel<'_>) -> binder::Result<()> {
    crate::native_parcel_owner::read_original_sync_exception(parcel)
}

/// Reads the original reply once and applies the Native AIDL exception projection.
pub fn read_exception_status(parcel: &BorrowedParcel<'_>) -> binder::Result<()> {
    read_exception(parcel).map_err(proxy::project_native_aidl_status)
}

/// The same reply read with its original throwable and checked exception membership.
pub fn read_exception_classified(parcel: &BorrowedParcel<'_>) -> Result<(), BinderTransactionFailure> {
    read_exception_status(parcel).map_err(transaction_failure)
}

/// Original unchecked Parcel.writeInt result used by callback writers.
pub fn write_int(parcel: &mut BorrowedParcel<'_>, value: i32) -> Result<(), CallbackFailure> {
    proxy::write_int(parcel, value).map_err(native_binder_failure_sdk::status_to_callback_failure)
}

/// Original unchecked Parcel.writeLong result used by callback writers.
pub fn write_long(parcel: &mut BorrowedParcel<'_>, value: i64) -> Result<(), CallbackFailure> {
    proxy::write_long(parcel, value).map_err(native_binder_failure_sdk::status_to_callback_failure)
}

/// Original nullable UTF-16 String write and its unchecked failure.
pub fn write_string(parcel: &mut BorrowedParcel<'_>, value: Option<&[u16]>)
    -> Result<(), CallbackFailure> {
    proxy::write_string16(parcel, value).map_err(native_binder_failure_sdk::status_to_callback_failure)
}

/// Original nullable Binder write and its unchecked failure.
pub fn write_strong_binder(parcel: &mut BorrowedParcel<'_>, value: Option<&SpIBinder>)
    -> Result<(), CallbackFailure> {
    proxy::write_strong_binder(parcel, value).map_err(native_binder_failure_sdk::status_to_callback_failure)
}

/// Existing IBinder.transact API; prepared transfers its SAME Parcel when present.
/// A null descriptor otherwise selects the original plain Parcel, not an empty token.
/// # Safety
/// The Binder/descriptor/writer/context are borrowed for this synchronous call; prepared
/// transfers one owned Parcel. Completion borrows the live original Status only during call.
// API: M:android.os.IBinder#transact(int,android.os.Parcel,android.os.Parcel,int)
#[no_mangle]
#[allow(clippy::too_many_arguments)] // Original API request and C-safe synchronous completion.
pub unsafe extern "C" fn native_binder_sdk_transact(
    target: *mut c_void, descriptor: *const u16, length: usize, code: u32,
    flags: u32, wants_reply: bool, prepared: *mut c_void, context: *mut c_void,
    write: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void,
    complete: unsafe extern "C" fn(*mut c_void, StatusRef),
) -> BinderTransactResult {
    let prepared = Parcel::from_raw(prepared.cast());
    let descriptor = (!descriptor.is_null()).then(|| std::slice::from_raw_parts(descriptor, length));
    let mut request = prepare(target, descriptor, prepared);
    let failure = write(context, request.as_native_mut().cast());
    if !failure.is_null() {
        return BinderTransactResult { handled: false, reply: std::ptr::null_mut(),
            failure, remote_exception: false };
    }
    match transact_prepared(target, code, flags, wants_reply, request) {
        Ok(reply) => {
            complete(context, StatusRef::OK);
            let parcel = reply.parcel.map_or(std::ptr::null_mut(), |mut parcel| {
                let raw = parcel.as_native_mut().cast();
                std::mem::forget(parcel);
                raw
            });
            BinderTransactResult { handled: reply.handled, reply: parcel,
                failure: std::ptr::null_mut(), remote_exception: false }
        },
        Err(status) => {
            complete(context, StatusRef::borrow(&status));
            let remote_exception = native_binder_death::is_remote_aidl_exception_status(&status);
            BinderTransactResult { handled: false, reply: std::ptr::null_mut(), remote_exception,
                failure: native_binder_failure_sdk::status_to_callback_failure(status).into_owned_handle() }
        },
    }
}

/// Existing Parcel.writeNoException API, keeping both Status fields and same failure.
/// # Safety
/// Parcel/context live through completion; a non-null result transfers one owned CF.
// API: M:android.os.Parcel#writeNoException()
#[no_mangle]
pub unsafe extern "C" fn native_framework_parcel_write_no_exception(parcel: *mut c_void,
    context: *mut c_void, complete: unsafe extern "C" fn(*mut c_void, StatusRef)) -> *mut c_void {
    let mut parcel = BorrowedParcel::from_raw(parcel.cast()).expect("original reply Parcel");
    complete_parcel_result(write_no_exception(&mut parcel), context, complete)
}

/// Existing Parcel.readException API with the same borrowed original Status completion.
/// # Safety
/// Parcel/context/remote_exception live through completion; non-null result transfers a CF.
// API: M:android.os.Parcel#readException()
#[no_mangle]
pub unsafe extern "C" fn native_parcel_sdk_read_exception(parcel: *mut c_void,
    remote_exception: *mut bool, context: *mut c_void,
    complete: unsafe extern "C" fn(*mut c_void, StatusRef)) -> *mut c_void {
    remote_exception.write(false);
    let parcel = BorrowedParcel::from_raw(parcel.cast()).expect("original reply Parcel");
    let result = read_exception_status(&parcel);
    if let Err(status) = &result {
        remote_exception.write(native_binder_death::is_remote_aidl_exception_status(status));
    }
    complete_parcel_result(result, context, complete)
}

unsafe fn complete_parcel_result(result: binder::Result<()>, context: *mut c_void,
    complete: unsafe extern "C" fn(*mut c_void, StatusRef)) -> *mut c_void {
    match result {
        Ok(()) => { complete(context, StatusRef::OK); std::ptr::null_mut() },
        Err(status) => {
            complete(context, StatusRef::borrow(&status));
            native_binder_failure_sdk::status_to_callback_failure(status).into_owned_handle()
        },
    }
}
