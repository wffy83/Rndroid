// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/AtomicFile.java
//   Copyright (C) 2009 The Android Open Source Project

//! Five reached AtomicFile APIs on the original object and original stream handles.
use super::AtomicFile;
#[cfg(native_framework_libcore)]
use super::{file_stream, native_core_oj::native_file_output_stream as output_stream, FileOutputStream};
use super::transport::{encode_kind, FailureView, ResultReceiver};
use native_application_abi::Reference;
use native_file_path_client::{FilePath, FileReference, OperationError};
use std::{ffi::c_void, io, sync::Arc};

#[cfg(native_framework_libcore)]
unsafe fn retained_stream(stream: *const output_stream::sdk::Reference) -> io::Result<Option<FileOutputStream>> {
    let Some(reference) = (unsafe { stream.as_ref() }) else { return Ok(None); };
    unsafe { output_stream::retain_sdk_reference(reference) }.map(Some).ok_or_else(||
        io::Error::new(io::ErrorKind::InvalidInput, "AtomicFile requires an original FileOutputStream descriptor"))
}

// API: M:android.util.AtomicFile#openRead()
unsafe extern "C" fn retain_error(raw: *const c_void) { Arc::increment_strong_count(raw.cast::<io::Error>()); }
// API: M:android.util.AtomicFile#openRead()
unsafe extern "C" fn release_error(raw: *const c_void) { drop(Arc::from_raw(raw.cast::<io::Error>())); }
// API: M:android.util.AtomicFile#startWrite()
unsafe extern "C" fn release_uncaught_error(raw: *mut c_void) { release_error(raw); }
// API: M:android.util.AtomicFile#openRead()
unsafe extern "C" fn describe_error(raw: *const c_void, out: *mut c_void,
    emit: unsafe extern "C" fn(*mut c_void, *const u8, usize)) {
    let text = (*raw.cast::<io::Error>()).to_string();
    emit(out, text.as_ptr(), text.len());
}
fn complete<T: Default>(value: io::Result<T>, result: ResultReceiver<T>, out: *mut c_void) {
    match value {
        Ok(object) => unsafe { result(out, object, std::ptr::null()); },
        Err(error) => {
            let error = Arc::new(error);
            let readout = super::exception_readout(&error);
            let view = FailureView {
                io: super::is_io_error(&error), file_not_found: super::is_file_not_found(&error),
                runtime: super::is_runtime_exception(&error),
                has_readout: readout.is_some(),
                readout: readout.unwrap_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE),
                kind: encode_kind(error.kind()), describe: describe_error,
                reference: unsafe { Reference::from_raw_parts(Arc::into_raw(error).cast(), retain_error, release_error) },
            };
            unsafe { result(out, T::default(), &view); }
        },
    }
}
pub(super) fn into_uncaught(error: io::Error)
    -> Result<native_thread_abi::UncaughtFailure, io::Error> {
    let Some(readout) = super::exception_readout(&error) else { return Err(error); };
    // Same immutable Arc<io::Error> as the original API completion above. Its actual
    // source protects readout until the last Thread/cause holder releases this lease.
    Ok(native_thread_abi::UncaughtFailure {
        error: native_thread_abi::Failure { payload: Arc::into_raw(Arc::new(error)).cast_mut().cast(),
            destroy: Some(release_uncaught_error), describe: Some(describe_error) },
        thread_death: readout.operations.thread_death, print_stack: None, readout,
    })
}
/// Constructs the same AtomicFile with no I/O and no commit logger.
/// # Safety
/// Input units and synchronous callback outputs are valid for this call.
// API: C:android.util.AtomicFile#<init>(java.io.File)
#[no_mangle]
pub unsafe extern "C" fn native_atomic_file_sdk_new(path: *const u16, length: usize,
    result: ResultReceiver, out: *mut c_void) {
    complete(FilePath::new(Some(std::slice::from_raw_parts(path, length)))
        .map_err(|error| OperationError::from(error).into_io())
        .and_then(|base| AtomicFile::with_logger(base, None))
        .map(|owner| Box::into_raw(Box::new(owner)).cast()), result, out);
}
/// Original base-or-legacy-backup predicate, without openRead, recovery or writes.
/// # Safety
/// owner is live and output is writable for this synchronous API call.
// API: M:android.util.AtomicFile#exists()
#[no_mangle]
pub unsafe extern "C" fn native_atomic_file_sdk_exists(owner: *const c_void,
    output: *mut bool) -> *mut c_void {
    match (*owner.cast::<AtomicFile>()).exists() {
        Ok(value) => { output.write(value); std::ptr::null_mut() },
        Err(error) => {
            let original = super::callback_error(error);
            original.into_owned_handle()
        },
    }
}
/// Constructs the original tagged AtomicFile; no open, recovery or write runs.
/// # Safety
/// Original File reference and valid UTF-8 tag remain borrowed through completion.
/// This selected consumer passes the original nonnull ASCII commit tag.
// API: C:android.util.AtomicFile#<init>(java.io.File,String)
#[no_mangle]
pub unsafe extern "C" fn native_atomic_file_sdk_new_tagged(base: *const FileReference,
    tag: *const u8, tag_length: usize, owner: *mut *mut c_void) -> *mut c_void {
    // Retain the very same File supplied by this actual public constructor.
    // Its path is not reconstructed as a second File(String).
    let base = FilePath::from_borrowed_reference(&*base);
    match AtomicFile::with_commit_tag(base,
        std::str::from_utf8_unchecked(std::slice::from_raw_parts(tag, tag_length)).to_owned()) {
        Ok(value) => {
            owner.write(Box::into_raw(Box::new(value)).cast());
            std::ptr::null_mut()
        },
        Err(error) => {
            // Same original File/path failure and Throwable graph. Do not
            // convert constructor OOM/null into an IOException or a new class.
            let original = super::callback_error(error);
            original.into_owned_handle()
        },
    }
}
/// Releases the object reference; it neither commits nor rolls back any stream.
/// # Safety
/// Owner is one live constructor-owned object, released exactly once.
// API: C:android.util.AtomicFile#<init>(java.io.File)
#[no_mangle]
pub unsafe extern "C" fn native_atomic_file_sdk_release(owner: *mut c_void) {
    drop(Box::from_raw(owner.cast::<AtomicFile>()));
}
/// Transfers the already-open original FIS without dropping the original ScopedInput.
/// # Safety
/// Owner and callback are valid. The callback consumes one SDK stream lease before returning.
// API: M:android.util.AtomicFile#openRead()
#[cfg(native_framework_libcore)]
#[no_mangle]
pub unsafe extern "C" fn native_atomic_file_sdk_open_read(owner: *const c_void,
    result: ResultReceiver<*const file_stream::sdk::Reference>, out: *mut c_void) {
    match (*owner.cast::<AtomicFile>()).open_read() {
        Ok(stream) => {
            let reference = file_stream::into_sdk_reference(stream.into_stream());
            result(out, &reference, std::ptr::null());
        }
        Err(error) => complete(Err(error), result, out),
    }
}
/// Transfers the already-open original FOS without any extra close.
/// # Safety
/// Mutable owner is exclusively borrowed; callback adopts the one original FOS reference.
// API: M:android.util.AtomicFile#startWrite()
#[cfg(native_framework_libcore)]
#[no_mangle]
pub unsafe extern "C" fn native_atomic_file_sdk_start_write(owner: *mut c_void,
    result: ResultReceiver<*const output_stream::sdk::Reference>, out: *mut c_void) {
    match (*owner.cast::<AtomicFile>()).start_write_stream(0) {
        Ok(stream) => {
            let reference = output_stream::into_sdk_reference(stream);
            result(out, &reference, std::ptr::null());
        }
        Err(error) => complete(Err(error), result, out),
    }
}
/// Original finishWrite on the same retained FOS.
/// # Safety
/// Caller holds the original stream reference throughout the call.
// API: M:android.util.AtomicFile#finishWrite(java.io.FileOutputStream)
#[cfg(native_framework_libcore)]
#[no_mangle]
pub unsafe extern "C" fn native_atomic_file_sdk_finish_write(owner: *const c_void,
    stream: *const output_stream::sdk::Reference, result: ResultReceiver, out: *mut c_void) {
    let value = retained_stream(stream)
        .and_then(|borrowed| (*owner.cast::<AtomicFile>()).finish_write_stream(borrowed.as_ref()));
    complete(value.map(|_| std::ptr::null_mut()), result, out);
}
/// Original failWrite on the same borrowed FOS; null remains a no-op.
/// # Safety
/// Same stream lease obligation as finishWrite; no extra close-guard destructor may run.
// API: M:android.util.AtomicFile#failWrite(java.io.FileOutputStream)
#[cfg(native_framework_libcore)]
#[no_mangle]
pub unsafe extern "C" fn native_atomic_file_sdk_fail_write(owner: *const c_void,
    stream: *const output_stream::sdk::Reference, result: ResultReceiver, out: *mut c_void) {
    let value = retained_stream(stream)
        .and_then(|borrowed| (*owner.cast::<AtomicFile>()).fail_write_stream(borrowed.as_ref()));
    complete(value.map(|_| std::ptr::null_mut()), result, out);
}
