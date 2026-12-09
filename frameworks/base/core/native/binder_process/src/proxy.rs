// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/BinderProxy.java
//   Copyright (C) 2006 The Android Open Source Project

//! Selected Framework BinderProxy transport and Parcel scalar reads. This does not impose
//! Framework policy on NDK/HAL callers or infer a Java Throwable from pruned status enums.
#![allow(missing_docs)]
use binder::binder_impl::{BorrowedParcel, IBinderInternal, Parcel};
use binder::unstable_api::AsNative;
use binder::{SpIBinder, Status, StatusCode};
use native_handler_failure_client::CallbackFailure;
use std::ffi::c_void;
pub(crate) mod exception;

pub use native_binder_failure_sdk::{into_uncaught_exception, uncaught_exception};
/// Original producer declaration, not wire-status/class-name inference.
pub fn builtin_service_specific_code(status: &Status) -> Option<i32> {
    status.local_exception().and_then(exception::builtin_service_specific_code)
}

extern "C" {
    fn native_framework_binder_proxy_prepare(target: *mut c_void, descriptor: *const u16,
        length: usize) -> *mut c_void;
    #[cfg(not(target_os = "android"))]
    fn native_framework_binder_proxy_transact(target: *mut c_void, code: u32,
        request: *mut c_void, reply: *mut *mut c_void, flags: u32, wants_reply: bool) -> i32;
    fn native_framework_parcel_read_int(parcel: *const c_void) -> i32;
    fn native_framework_parcel_compare_data(left: *const c_void, right: *const c_void) -> i32;
    fn native_framework_parcel_has_file_descriptors(parcel: *const c_void) -> bool;
    fn native_framework_parcel_has_file_descriptors_in_range(parcel: *const c_void,
        offset: i32, length: i32, result: *mut bool) -> i32;
}

/// Original Parcel.compareData over the same retained parcels, including raw Binder/FD
/// object slots. It neither serializes them nor changes either cursor.
pub fn compare_data(left: &BorrowedParcel<'_>, right: &BorrowedParcel<'_>) -> i32 {
    unsafe { native_framework_parcel_compare_data(left.as_native().cast(), right.as_native().cast()) }
}

pub struct Reply {
    /// Original BinderProxy.transact boolean. AIDL version/default-implementation policy
    /// belongs to the generated caller; false does not intrinsically mean RemoteException.
    pub handled: bool,
    /// Original nullable reply argument. Oneway AIDL callbacks do not allocate a reply.
    pub parcel: Option<Parcel>,
}

/// wants_reply models the original nullable Parcel argument independently of flags. The
/// generated caller chooses it; this shared primitive never invents a one-way reply object.
pub fn transact<F>(target: &SpIBinder, code: u32, flags: u32, wants_reply: bool, write: F) -> binder::Result<Reply>
where F: FnOnce(BorrowedParcel<'_>) -> Result<(), StatusCode> {
    transact_request(target, code, flags, wants_reply, target.prepare_transact()?,
        |data| write(data).map_err(Status::from))
}

/// Original plain Binder protocol: Parcel.obtain(), without an interface token. Used by
/// BaseParceledListSlice's retriever; keeps the same BinderProxy exception producer as AIDL.
pub fn transact_plain<F>(target: &SpIBinder, code: u32, flags: u32, wants_reply: bool, write: F) -> binder::Result<Reply>
where F: FnOnce(BorrowedParcel<'_>) -> Result<(), StatusCode> {
    transact_plain_typed(target, code, flags, wants_reply,
        |data| write(data).map_err(Status::from))
}

/// Same no-token Binder protocol, preserving an unchecked Parcel writer's
/// original owned failure before IPC, rather than pruning it to a status code.
pub fn transact_plain_typed<F>(target: &SpIBinder, code: u32, flags: u32,
    wants_reply: bool, write: F) -> binder::Result<Reply>
where F: FnOnce(BorrowedParcel<'_>) -> binder::Result<()> {
    transact_request(target, code, flags, wants_reply, Parcel::new(), write)
}

/// Original Parcel.writeNoException, including the existing shared StrictMode
/// reply header writer. No NDK Status pruning is inserted at this language seam.
pub fn write_no_exception(parcel: &mut BorrowedParcel<'_>) -> binder::Result<()> {
    #[cfg(target_os = "android")]
    { native_binder_failure_sdk::write_no_exception_status(parcel) }
    #[cfg(not(target_os = "android"))]
    {
        extern "C" { fn native_framework_parcel_write_no_exception_body(parcel: *mut c_void) -> i32; }
        let code = unsafe { native_framework_parcel_write_no_exception_body(parcel.as_native_mut().cast()) };
        if code == 0 { Ok(()) } else { Err(exception::signal_parcel_error(code)) }
    }
}

/// Original Parcel.writeFileDescriptor on the same borrowed FileDescriptor object.
/// # Safety
/// `descriptor` is null or a live CoreOj FileDescriptor reference, retained
/// through this call. Parcel duplicates its fd; the source reference is not consumed.
#[cfg(target_os = "android")]
pub unsafe fn write_raw_file_descriptor(parcel: &mut BorrowedParcel<'_>, descriptor: *const c_void)
    -> binder::Result<()> {
    extern "C" {
        fn native_framework_parcel_write_raw_file_descriptor(parcel: *mut c_void,
            descriptor: *const c_void) -> i32;
    }
    let code = native_framework_parcel_write_raw_file_descriptor(
        parcel.as_native_mut().cast(), descriptor);
    if code == 0 { Ok(()) } else { Err(exception::signal_parcel_error(code)) }
}

/// Original Framework BadParcelableException(String) at a concrete decode failure.
#[cfg(target_os = "android")]
pub fn bad_parcelable_message(message: Option<&[u16]>) -> CallbackFailure {
    let (message, length) = message.map_or((std::ptr::null(), 0), |value| (value.as_ptr(), value.len()));
    unsafe { native_throwable_sdk::constructor_failure(exception::bad_parcelable_message(message, length)) }
}

/// Original Parcel typed-reader rejection, retaining the package-private subtype's
/// actual Throwable declaration and the same BadParcelableException superclass state.
#[cfg(target_os = "android")]
pub fn bad_type_parcelable_message(message: &[u16]) -> CallbackFailure {
    unsafe { native_throwable_sdk::constructor_failure(
        exception::bad_type_parcelable_message(message.as_ptr(), message.len())) }
}

/// Original internal BadParcelableException(String,Throwable), adopting the
/// same actual cause; this typed Rust call is not a new private C ABI.
#[cfg(target_os = "android")]
pub fn bad_parcelable_message_cause(message: Option<&[u16]>, cause: native_throwable_print_abi::Cause)
    -> CallbackFailure {
    unsafe { native_throwable_sdk::constructor_failure(exception::bad_parcelable_message_cause(message, cause)) }
}

/// Original Framework AIDL proxy: Parcel.obtain(target), then the DECLARED interface token.
/// No eager remote descriptor query or class association; NDK/HAL clients keep their own API.
pub fn transact_with_descriptor<F>(target: &SpIBinder, descriptor: &[u16], code: u32,
    flags: u32, wants_reply: bool, write: F) -> binder::Result<Reply>
where F: FnOnce(BorrowedParcel<'_>) -> Result<(), StatusCode> {
    transact_with_descriptor_typed(target, descriptor, code, flags, wants_reply,
        |data| write(data).map_err(Status::from))
}

/// The same original proxy entry with a typed writer failure. Parcel/value operations can
/// throw before transact; preserve that producer's Status and release the partial request,
/// without issuing IPC or flattening the exception into a transport status code.
pub fn transact_with_descriptor_typed<F>(target: &SpIBinder, descriptor: &[u16], code: u32,
    flags: u32, wants_reply: bool, write: F) -> binder::Result<Reply>
where F: FnOnce(BorrowedParcel<'_>) -> binder::Result<()> {
    let request = unsafe { Parcel::from_raw(native_framework_binder_proxy_prepare(
        target.as_native().cast_mut().cast(), descriptor.as_ptr(), descriptor.len()).cast()) }
        .expect("original Parcel allocation");
    transact_request(target, code, flags, wants_reply, request, write)
}

fn transact_request<F>(target: &SpIBinder, code: u32, flags: u32, wants_reply: bool,
    request: Parcel, write: F) -> binder::Result<Reply>
where F: FnOnce(BorrowedParcel<'_>) -> binder::Result<()> {
    #[cfg(target_os = "android")]
    { native_binder_failure_sdk::transact_status(target, None, Some(request), code, flags,
        wants_reply, write).map(|reply| Reply { handled: reply.handled, parcel: reply.parcel }) }
    #[cfg(not(target_os = "android"))]
    { transact_request_raw(target.as_native().cast_mut().cast(), code, flags, wants_reply,
        request, write) }
}

#[cfg(not(target_os = "android"))]
fn transact_request_raw<F>(target: *mut c_void, code: u32, flags: u32, wants_reply: bool,
    mut request: Parcel, write: F) -> binder::Result<Reply>
where F: FnOnce(BorrowedParcel<'_>) -> binder::Result<()> {
    write(request.borrowed())?;
    let size = request.get_data_size();
    let mut reply = std::ptr::null_mut();
    let raw_status = unsafe { native_framework_binder_proxy_transact(
        target, code, request.as_native_mut().cast(), &mut reply, flags, wants_reply) };
    // Adopt before classifying status, including failures. Both parcels stay alive while
    // constructing the failure and are released by their original NDK owner on every exit.
    let parcel = unsafe { Parcel::from_raw(reply.cast()) };
    match raw_status {
        0 => Ok(Reply { handled: true, parcel }),
        code if code == StatusCode::UNKNOWN_TRANSACTION as i32 => Ok(Reply { handled: false, parcel }),
        code => Err(exception::signal_transaction_error(code, size)),
    }
}

/// Same original Framework transaction error producer used by the resident BinderProxy.
/// No Status code or exception object is reconstructed from text at the SDK boundary.
pub fn transaction_failure(code: i32, size: i32) -> Status {
    exception::signal_transaction_error(code, size)
}

/// Parcel.writeStrongBinder with its original unchecked write-error producer.
///
/// # Safety
/// `parcel` is a borrowed mutable AParcel; `value` is null or a retained AIBinder.
/// The caller adopts the returned owned failure, if non-null.
// API: M:android.os.Parcel#writeStrongBinder(android.os.IBinder)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_parcel_sdk_write_strong_binder(
    parcel: *mut c_void, value: *mut c_void,
) -> *mut c_void {
    match write_strong_binder_raw(parcel, value) {
        Ok(()) => std::ptr::null_mut(),
        Err(status) => native_binder_failure_sdk::status_to_callback_failure(status).into_owned_handle(),
    }
}

unsafe fn write_strong_binder_raw(parcel: *mut c_void, value: *mut c_void) -> binder::Result<()> {
    extern "C" { fn AParcel_writeStrongBinder(parcel: *mut c_void, value: *mut c_void) -> i32; }
    let code = AParcel_writeStrongBinder(parcel, value);
    if code == 0 { Ok(()) } else { Err(exception::signal_parcel_error(code)) }
}

/// Framework Parcel.writeStrongBinder on the same request, preserving null and its original
/// unchecked write failure. The typed proxy retains this Status before any IPC is issued.
pub fn write_strong_binder(parcel: &mut BorrowedParcel<'_>, value: Option<&SpIBinder>)
    -> binder::Result<()> {
    let value = value.map_or(std::ptr::null_mut(), |value| value.as_native().cast_mut().cast());
    unsafe { write_strong_binder_raw(parcel.as_native_mut().cast(), value) }
}

/// Parcel.writeInt on the same borrowed request and original unchecked error producer.
///
/// # Safety
/// `parcel` is a live exclusively borrowed mutable AParcel for this synchronous call.
/// The caller adopts the returned owned failure, if non-null; no Parcel is consumed.
// API: M:android.os.Parcel#writeInt(int)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_parcel_sdk_write_int(
    parcel: *mut c_void, value: i32,
) -> *mut c_void {
    let mut parcel = BorrowedParcel::from_raw(parcel.cast()).expect("original request Parcel");
    match write_int(&mut parcel, value) {
        Ok(()) => std::ptr::null_mut(),
        Err(status) => native_binder_failure_sdk::status_to_callback_failure(status).into_owned_handle(),
    }
}

/// Original Parcel.writeLong and its same partial-write failure.
///
/// # Safety
/// parcel is the synchronous caller's borrowed mutable AParcel. A non-null
/// result transfers exactly one original canonical Runtime failure handle.
// API: M:android.os.Parcel#writeLong(long)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_parcel_sdk_write_long(
    parcel: *mut c_void, value: i64,
) -> *mut c_void {
    let mut parcel = BorrowedParcel::from_raw(parcel.cast()).expect("original request Parcel");
    match write_long(&mut parcel, value) {
        Ok(()) => std::ptr::null_mut(),
        Err(status) => native_binder_failure_sdk::status_to_callback_failure(status).into_owned_handle(),
    }
}

/// Parcel.writeString preserving nullable UTF-16 and the same partial-write failure.
///
/// # Safety
/// `parcel` is a borrowed mutable AParcel and non-null `value` spans `length` units.
/// The caller adopts the returned owned failure, if non-null.
// API: M:android.os.Parcel#writeString(String)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_parcel_sdk_write_string(
    parcel: *mut c_void, value: *const u16, length: usize,
) -> *mut c_void {
    extern "C" {
        fn native_framework_parcel_write_string16(parcel: *mut c_void, value: *const u16,
            length: usize) -> i32;
    }
    let code = native_framework_parcel_write_string16(parcel, value, length);
    if code == 0 { std::ptr::null_mut() } else {
        native_binder_failure_sdk::status_to_callback_failure(exception::signal_parcel_error(code))
            .into_owned_handle()
    }
}

/// The reached BadParcelableException(String) constructor in its original Framework owner.
///
/// # Safety
/// Non-null `message` spans `length` UTF-16 units. One original Throwable lease is returned.
// API: C:android.os.BadParcelableException#<init>(String)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_bad_parcelable_exception_sdk_new_message(
    message: *const u16, length: usize,
) -> native_throwable_sdk::ConstructorResult {
    exception::bad_parcelable_message(message, length)
}

/// Original Parcel.readInt, including native short-read semantics. No guessed default based
/// on an error code: the mature Parcel performs the read and owns its position/error state.
pub fn read_int(parcel: &BorrowedParcel<'_>) -> i32 {
    unsafe { native_framework_parcel_read_int(parcel.as_native().cast()) }
}

/// Original Parcel.writeIntArray: null writes -1; non-null writes length and
/// then each int in order using the same typed writeInt error producer.
pub fn write_int_array(parcel: &mut BorrowedParcel<'_>, value: Option<&[i32]>)
    -> Result<(), CallbackFailure> {
    let Some(value) = value else {
        return write_int(parcel, -1).map_err(native_binder_failure_sdk::status_to_callback_failure);
    };
    // Every originating Android array has an i32 length. No exception class is
    // guessed for a Native-only caller that violates that representational limit.
    let length = i32::try_from(value.len()).map_err(|_| CallbackFailure::new(
        std::io::Error::new(std::io::ErrorKind::Other,
            "Native int[] length exceeds its Android representation")))?;
    write_int(parcel, length).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
    for item in value {
        write_int(parcel, *item).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
    }
    Ok(())
}

/// Original Parcel.readLong, retaining the mature Parcel's short-read value and cursor.
pub fn read_long(parcel: &BorrowedParcel<'_>) -> i64 {
    extern "C" { fn native_framework_parcel_read_long(parcel: *const c_void) -> i64; }
    unsafe { native_framework_parcel_read_long(parcel.as_native().cast()) }
}

/// Original unchecked failure for a nonzero status from Framework Parcel's mature writer.
/// Internal Bundle writers use the same owner declaration, not an NDK RemoteException guess.
pub fn parcel_write_failure(code: i32) -> Status {
    exception::signal_parcel_error(code)
}

/// Framework Parcel.writeInt with the original unchecked signalExceptionForError boundary.
pub fn write_int(parcel: &mut BorrowedParcel<'_>, value: i32) -> binder::Result<()> {
    extern "C" { fn native_framework_parcel_write_int(parcel: *mut c_void, value: i32) -> i32; }
    let code = unsafe { native_framework_parcel_write_int(parcel.as_native_mut().cast(), value) };
    if code == 0 { Ok(()) } else { Err(exception::signal_parcel_error(code)) }
}

/// Framework Parcel.writeLong; no NDK status pruning or checked RemoteException conversion.
pub fn write_long(parcel: &mut BorrowedParcel<'_>, value: i64) -> binder::Result<()> {
    extern "C" { fn native_framework_parcel_write_long(parcel: *mut c_void, value: i64) -> i32; }
    let code = unsafe { native_framework_parcel_write_long(parcel.as_native_mut().cast(), value) };
    if code == 0 { Ok(()) } else { Err(exception::signal_parcel_error(code)) }
}

/// Original `Parcel.hasFileDescriptors` on this same libbinder Parcel and its object table.
/// Framework Bundle uses this on its preserved lazy Parcel; no value decoding is involved.
pub fn has_file_descriptors(parcel: &BorrowedParcel<'_>) -> bool {
    unsafe { native_framework_parcel_has_file_descriptors(parcel.as_native().cast()) }
}

/// Original range query on the SAME source Parcel; no copy/FD scan/creator.
/// Errors use the same signalExceptionForError path as the original JNI.
pub fn has_file_descriptors_in_range(parcel: &BorrowedParcel<'_>, offset: i32, length: i32)
    -> Result<bool, CallbackFailure> {
    let mut result = false;
    let status = unsafe { native_framework_parcel_has_file_descriptors_in_range(
        parcel.as_native().cast(), offset, length, &mut result) };
    if status == 0 { Ok(result) } else {
        Err(super::failure::status_to_callback_failure(exception::signal_parcel_error(status)))
    }
}

/// Original Parcel.pushAllowFds; a nested writer cannot widen its caller's FD policy.
pub fn push_allow_fds(parcel: &mut BorrowedParcel<'_>, allow: bool) -> bool {
    extern "C" { fn native_framework_parcel_push_allow_fds(parcel: *mut c_void, allow: bool) -> bool; }
    unsafe { native_framework_parcel_push_allow_fds(parcel.as_native_mut().cast(), allow) }
}

/// Original Parcel.restoreAllowFds in the Bundle writer's finally path, including failure.
pub fn restore_allow_fds(parcel: &mut BorrowedParcel<'_>, previous: bool) {
    extern "C" { fn native_framework_parcel_restore_allow_fds(parcel: *mut c_void, previous: bool); }
    unsafe { native_framework_parcel_restore_allow_fds(parcel.as_native_mut().cast(), previous); }
}

/// Framework Parcel.readFloat, retaining the original primitive's short-read/cursor behavior.
pub fn read_float(parcel: &BorrowedParcel<'_>) -> f32 {
    extern "C" { fn native_framework_parcel_read_float(parcel: *const c_void) -> f32; }
    unsafe { native_framework_parcel_read_float(parcel.as_native().cast()) }
}

/// Original Parcel.writeFloat and unchecked signalExceptionForError, on this same Parcel.
pub fn write_float(parcel: &mut BorrowedParcel<'_>, value: f32) -> binder::Result<()> {
    extern "C" { fn native_framework_parcel_write_float(parcel: *mut c_void, value: f32) -> i32; }
    let code = unsafe { native_framework_parcel_write_float(parcel.as_native_mut().cast(), value) };
    if code == 0 { Ok(()) } else { Err(exception::signal_parcel_error(code)) }
}

/// Original Parcel.writeByteArray over the complete nullable array. Native writeInplace
/// owns wire alignment; a length-write failure stops before allocating/copying payload.
pub fn write_byte_array(parcel: &mut BorrowedParcel<'_>, value: Option<&[u8]>) -> binder::Result<()> {
    extern "C" {
        fn native_framework_parcel_write_byte_array(parcel: *mut c_void,
            value: *const u8, length: usize) -> i32;
    }
    let (value, length) = value.map_or((std::ptr::null(), 0), |value| (value.as_ptr(), value.len()));
    let code = unsafe { native_framework_parcel_write_byte_array(
        parcel.as_native_mut().cast(), value, length) };
    if code == 0 { Ok(()) } else { Err(exception::signal_parcel_error(code)) }
}

/// Original Parcel.createByteArray, including null/invalid lengths, allocation
/// failure before readInplace, and the same native cursor on every return.
pub fn create_byte_array(parcel: &BorrowedParcel<'_>)
    -> Result<Option<Vec<u8>>, CallbackFailure> {
    extern "C" {
        fn native_framework_parcel_create_byte_array(parcel: *const c_void,
            context: *mut c_void, allocate: unsafe extern "C" fn(*mut c_void, usize) -> *mut u8) -> bool;
    }
    struct Array { value: Option<Vec<u8>>, failure: Option<CallbackFailure> }
    // API: M:android.os.Parcel#createByteArray()
    unsafe extern "C" fn allocate(context: *mut c_void, length: usize) -> *mut u8 {
        let array = &mut *context.cast::<Array>();
        let mut value = Vec::new();
        if value.try_reserve_exact(length).is_err() {
            array.failure = Some(native_throwable_sdk::out_of_memory_failure());
            return std::ptr::null_mut();
        }
        value.resize(length, 0);
        let data = value.as_mut_ptr();
        array.value = Some(value);
        data
    }
    let mut array = Array { value: None, failure: None };
    let present = unsafe { native_framework_parcel_create_byte_array(parcel.as_native().cast(),
        (&mut array as *mut Array).cast(), allocate) };
    if let Some(original) = array.failure { return Err(original); }
    if present { Ok(Some(array.value.expect("native payload follows successful original array allocation"))) }
    else { Ok(None) }
}

/// Framework Parcel.readString16, preserving null versus empty and the original cursor.
pub fn read_string16(parcel: &BorrowedParcel<'_>) -> Option<Vec<u16>> {
    extern "C" {
        fn native_framework_parcel_read_string16(parcel: *const c_void, context: *mut c_void,
            receive: unsafe extern "C" fn(*mut c_void, *const u16, usize));
    }
    unsafe extern "C" fn receive(context: *mut c_void, value: *const u16, length: usize) {
        *context.cast::<Option<Vec<u16>>>() = if value.is_null() { None }
            else { Some(std::slice::from_raw_parts(value, length).to_vec()) };
    }
    let mut value = None;
    unsafe { native_framework_parcel_read_string16(parcel.as_native().cast(),
        (&mut value as *mut Option<Vec<u16>>).cast(), receive); }
    value
}

/// Same readString16/cursor with original managed String allocation failure
/// returned to a real Result-capable caller, instead of aborting a Rust copy.
pub fn read_string16_original(parcel:&BorrowedParcel<'_>)
    -> Result<Option<Vec<u16>>,CallbackFailure> {
    extern "C" {
        fn native_framework_parcel_read_string16(parcel:*const c_void,context:*mut c_void,
            receive:unsafe extern "C" fn(*mut c_void,*const u16,usize));
    }
    unsafe extern "C" fn receive(context:*mut c_void,value:*const u16,length:usize) {
        let output=&mut *context.cast::<Result<Option<Vec<u16>>,CallbackFailure>>();
        if value.is_null() { *output=Ok(None); return; }
        let mut copied=Vec::new();
        if copied.try_reserve_exact(length).is_err() { *output=Err(native_throwable_sdk::out_of_memory_failure()); return; }
        copied.extend_from_slice(std::slice::from_raw_parts(value,length));
        *output=Ok(Some(copied));
    }
    let mut result=Ok(None);
    unsafe { native_framework_parcel_read_string16(parcel.as_native().cast(),
        (&mut result as *mut Result<Option<Vec<u16>>,CallbackFailure>).cast(),receive); }
    result
}

/// Framework Parcel.writeString16: preserves null, empty strings and all UTF-16 code units.
/// Failures use the original non-RemoteException Parcel write boundary.
pub fn write_string16(parcel: &mut BorrowedParcel<'_>, value: Option<&[u16]>) -> binder::Result<()> {
    extern "C" {
        fn native_framework_parcel_write_string16(parcel: *mut c_void, value: *const u16,
            length: usize) -> i32;
    }
    let (value, length) = value.map_or((std::ptr::null(), 0), |value| (value.as_ptr(), value.len()));
    let code = unsafe { native_framework_parcel_write_string16(parcel.as_native_mut().cast(), value, length) };
    if code == 0 { Ok(()) } else { Err(exception::signal_parcel_error(code)) }
}

/// Original Parcel.createStringArray with limits for a Binder-supplied array.
/// The null array and individual null/empty Strings retain their distinct meanings.
pub fn create_string16_array_classified(parcel: &BorrowedParcel<'_>)
    -> Result<Option<Vec<Option<Vec<u16>>>>, CallbackFailure> {
    let count = read_int(parcel);
    if count < 0 { return Ok(None); }
    let remaining = parcel.get_data_size().saturating_sub(parcel.get_data_position());
    if count > remaining / 4 {
        return Err(bad_parcelable_message(Some(
            &"String array exceeds Parcel data".encode_utf16().collect::<Vec<_>>())));
    }
    let mut result = Vec::new();
    result.try_reserve_exact(count as usize)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    for _ in 0..count { result.push(read_string16_original(parcel)?); }
    Ok(Some(result))
}

/// Original Parcel.writeStringArray with the framework String16 writer.
pub fn write_string16_array(parcel: &mut BorrowedParcel<'_>, array: Option<&[Option<Vec<u16>>]>)
    -> Result<(), CallbackFailure> {
    use native_binder_failure_sdk::status_to_callback_failure;
    let Some(array) = array else {
        return write_int(parcel, -1).map_err(status_to_callback_failure);
    };
    let count = i32::try_from(array.len())
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    write_int(parcel, count).map_err(status_to_callback_failure)?;
    for item in array {
        write_string16(parcel, item.as_deref()).map_err(status_to_callback_failure)?;
    }
    Ok(())
}

/// Framework Parcel.writeString8, including Android's modified zero, four-byte pairs and
/// unchanged isolated UTF-16 surrogates. The shared platform codec has no VM dependency.
pub fn write_string8_utf16(parcel: &mut BorrowedParcel<'_>, value: Option<&[u16]>) -> binder::Result<()> {
    extern "C" {
        fn native_framework_parcel_write_string8_utf16(parcel: *mut c_void, value: *const u16,
            length: usize) -> i32;
    }
    let (value, length) = value.map_or((std::ptr::null(), 0), |value| (value.as_ptr(), value.len()));
    let code = unsafe { native_framework_parcel_write_string8_utf16(
        parcel.as_native_mut().cast(), value, length) };
    if code == 0 { Ok(()) } else { Err(exception::signal_parcel_error(code)) }
}

/// Framework Parcel.readString8, retaining its nullable/short-read/cursor behavior and
/// original NewStringUTF decoding, including malformed input replacement and reporting.
pub fn read_string8_utf16(parcel: &BorrowedParcel<'_>) -> Option<Vec<u16>> {
    extern "C" {
        fn native_framework_parcel_read_string8_utf16(parcel: *const c_void, context: *mut c_void,
            receive: unsafe extern "C" fn(*mut c_void, *const u16, usize));
    }
    unsafe extern "C" fn receive(context: *mut c_void, value: *const u16, length: usize) {
        *context.cast::<Option<Vec<u16>>>() = if value.is_null() { None }
            else { Some(std::slice::from_raw_parts(value, length).to_vec()) };
    }
    let mut value = None;
    unsafe { native_framework_parcel_read_string8_utf16(parcel.as_native().cast(),
        (&mut value as *mut Option<Vec<u16>>).cast(), receive); }
    value
}

/// Same original Parcel.readString8 / first-NUL codec, returning actual String
/// allocation failure separately from its legitimate nullable result. This
/// preserves the already-consumed Parcel cursor and does not retry or decode
/// malformed bytes with a second policy/UTF8-lossy Rust conversion.
pub fn read_string8_original(parcel: &BorrowedParcel<'_>)
    -> Result<Option<Vec<u16>>, CallbackFailure> {
    extern "C" {
        // ABI-INTEROP: readString8Inplace
        fn native_framework_parcel_read_string8_classified(parcel: *const c_void, context: *mut c_void,
            receive: unsafe extern "C" fn(*mut c_void, *const u16, usize)) -> bool;
    }
    unsafe extern "C" fn receive(context: *mut c_void, value: *const u16, length: usize) {
        let output = &mut *context.cast::<Result<Option<Vec<u16>>, CallbackFailure>>();
        if value.is_null() { *output = Ok(None); return; }
        let mut text = Vec::new();
        if text.try_reserve_exact(length).is_err() {
            *output = Err(native_throwable_sdk::out_of_memory_failure());
            return;
        }
        text.extend_from_slice(std::slice::from_raw_parts(value, length));
        *output = Ok(Some(text));
    }
    let mut result = Ok(None);
    let allocated = unsafe { native_framework_parcel_read_string8_classified(parcel.as_native().cast(),
        (&mut result as *mut Result<Option<Vec<u16>>, CallbackFailure>).cast(), receive) };
    if !allocated { return Err(native_throwable_sdk::out_of_memory_failure()); }
    result
}

/// Parcel.createIntArray: negative/overlong lengths return null, and a short scalar read
/// retains Parcel.readInt's native behavior. NDK Vec decoding has a different error contract.
pub fn create_int_array(parcel: &BorrowedParcel<'_>) -> Option<Vec<i32>> {
    let length = read_int(parcel);
    let available = parcel.get_data_size() - parcel.get_data_position();
    if length < 0 || length > (available >> 2) { return None; }
    Some((0..length).map(|_| read_int(parcel)).collect())
}

/// Same original Parcel.createIntArray decoder, with its allocation failure
/// returned as the actual Android OutOfMemoryError. Length/data-availability
/// guards still return null, without consuming array elements or making an
/// invalid Parcel a new protocol error.
pub fn create_int_array_classified(parcel: &BorrowedParcel<'_>)
    -> Result<Option<Vec<i32>>, CallbackFailure> {
    let length = read_int(parcel);
    let available = parcel.get_data_size() - parcel.get_data_position();
    if length < 0 || length > (available >> 2) { return Ok(None); }
    let mut output = Vec::new();
    output.try_reserve_exact(length as usize)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    for _ in 0..length { output.push(read_int(parcel)); }
    Ok(Some(output))
}

/// Preserve readException's zero-code path even after an unversioned AIDL transact=false.
/// AppOps' original prefix is consumed before the existing mature NDK Status decoder.
/// Its callback failures propagate with the same object and the current reply cursor.
pub fn read_exception(parcel: &BorrowedParcel<'_>) -> binder::Result<()> {
    #[cfg(target_os = "android")]
    { native_binder_failure_sdk::read_exception_status(parcel) }
    #[cfg(not(target_os = "android"))]
    {
    let position = parcel.get_data_position();
    let code = read_int(parcel);
    if code == 0 { return Ok(()); }
    unsafe { parcel.set_data_position(position)?; }
    let status: Status = parcel.read()?;
    if status.is_ok() { Ok(()) } else { Err(status) }
    }
}

/// Original Parcel.readStrongBinder's value-returning read on this same request.
/// Unlike NDK readNullableStrongBinder(&out), Java deliberately ignores the read
/// status and can return null for malformed/short object data.
pub fn read_strong_binder(parcel: &BorrowedParcel<'_>) -> Option<SpIBinder> {
    extern "C" { fn native_framework_parcel_read_strong_binder(parcel: *const c_void) -> *mut c_void; }
    unsafe { binder::unstable_api::new_spibinder(
        native_framework_parcel_read_strong_binder(parcel.as_native().cast()).cast()) }
}

/// Decodes replies from an original C++ AIDL Status producer, whose exception payload has
/// no remote Java stack or Parcelable object. This is not a general Parcel.readException
/// replacement: callers with Java-produced headers/payloads must retain their own decoder.
pub fn read_native_aidl_exception(parcel: &BorrowedParcel<'_>) -> binder::Result<()> {
    read_exception(parcel).map_err(project_native_aidl_status)
}


/// Materializes Parcel.createException's ordinary exceptions at the Framework ingress of a
/// known Native AIDL Status. Existing original exceptions keep their identity and capture.
/// Transport failures and unsupported Parcelable/header encodings are deliberately untouched;
/// remote transport errors must originate in transact_with_descriptor, with the actual size.
pub fn project_native_aidl_status(status: Status) -> Status {
    exception::project_native_aidl_status(status)
}

