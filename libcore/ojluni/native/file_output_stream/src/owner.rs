/*
 * Copyright (C) 2014 The Android Open Source Project
 * Copyright (c) 1994, 2013, Oracle and/or its affiliates. All rights reserved.
 * DO NOT ALTER OR REMOVE COPYRIGHT NOTICES OR THIS FILE HEADER.
 *
 * This code is free software; you can redistribute it and/or modify it
 * under the terms of the GNU General Public License version 2 only, as
 * published by the Free Software Foundation.  Oracle designates this
 * particular file as subject to the "Classpath" exception as provided
 * by Oracle in the LICENSE file that accompanied this code.
 *
 * This code is distributed in the hope that it will be useful, but WITHOUT
 * ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or
 * FITNESS FOR A PARTICULAR PURPOSE.  See the GNU General Public License
 * version 2 for more details (a copy is included in the LICENSE file that
 * accompanied this code).
 *
 * You should have received a copy of the GNU General Public License version
 * 2 along with this work; if not, write to the Free Software Foundation,
 * Inc., 51 Franklin St, Fifth Floor, Boston, MA 02110-1301 USA.
 *
 * Please contact Oracle, 500 Oracle Parkway, Redwood Shores, CA 94065 USA
 * or visit www.oracle.com if you need additional information or have any
 * questions.
 */


//! FileOutputStream pathname and borrowed-descriptor paths required by logs and System output.
//! Descriptor, I/O policy, write retries, CloseGuard and monitors remain shared owners.
#![allow(missing_docs)]


#[cfg(native_framework_libcore)]
use crate::native_file_output_stream_abi;
#[cfg(native_core_oj_image)]
use crate::native_core_oj as core_oj_root;
#[cfg(not(native_core_oj_image))]
use crate as core_oj_root;
#[cfg(native_core_oj_image)]
use core_oj_root::native_core_libart;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_core_oj::native_core_libart;
#[cfg(not(native_core_oj_image))]
extern crate self as native_file_output_stream;
#[cfg(not(native_core_oj_image))]
extern crate native_file_path_owner;
#[cfg(native_core_oj_image)]
use native_core_libart::native_io_tracker;

mod typed;
pub use typed::{FileOutputStream, ScopedOutput, Error};
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_file_output_stream_abi::{WriteResult, Failure, OpenResult};
use core_oj_root::native_file_path_owner::{FilePath, PathError};
#[cfg(not(native_framework_libcore))]
use native_file_descriptor_abi as fd;
#[cfg(native_framework_libcore)]
use crate::native_file_descriptor::FileDescriptor;
use native_core_libart::native_close_guard as guard;
#[cfg(native_framework_libcore)]
use native_core_libart::native_io_utils as io;
#[cfg(not(native_framework_libcore))]
use native_io_utils_output_abi as io;
#[cfg(not(native_framework_libcore))]
use native_io_utils_descriptor_abi as descriptor_io;
use native_io_tracker::IoTracker;
mod error_text;
use native_monitor_client::Monitor;
use std::{ffi::c_void, sync::{Arc, atomic::{AtomicBool, Ordering}}};
struct Stream {
    #[cfg(native_framework_libcore)]
    descriptor: FileDescriptor,
    #[cfg(not(native_framework_libcore))]
    descriptor: *const c_void,
    standard: bool, tracker: IoTracker,
    close_lock: Monitor, closed: AtomicBool, guard: guard::CloseGuard,
    _path: Option<FilePath>, is_fd_owner: bool,
}
unsafe impl Send for Stream {}
unsafe impl Sync for Stream {}
impl Stream {
    fn raw_descriptor(&self) -> *const c_void {
        #[cfg(native_framework_libcore)]
        { self.descriptor.as_raw() }
        #[cfg(not(native_framework_libcore))]
        { self.descriptor }
    }

    #[cfg(native_framework_libcore)]
    fn borrowed(descriptor: FileDescriptor) -> Arc<Self> {
        let standard = descriptor.same_object(&FileDescriptor::standard(1))
            || descriptor.same_object(&FileDescriptor::standard(2));
        Arc::new(Self {
            descriptor, standard, tracker: IoTracker::default(), _path: None, is_fd_owner: false,
            close_lock: Monitor::new(), closed: AtomicBool::new(false),
            guard: guard::CloseGuard::get(),
        })
    }

    fn close(&self) -> WriteResult {
        {
            let _lock = self.close_lock.enter();
            if self.closed.load(Ordering::SeqCst) { return WriteResult::plain(0, 0); }
            self.closed.store(true, Ordering::SeqCst);
        }
        self.guard.close();
        // No getChannel caller is admitted by these logs/System streams. A pathname stream
        // owns its fd; the existing borrowed constructor still never closes fd 1/2.
        if self.is_fd_owner {
            #[cfg(native_framework_libcore)]
            let failure = io::close_file(&self.descriptor);
            #[cfg(not(native_framework_libcore))]
            let failure = unsafe {
                let close = descriptor_io::native_io_bridge_close_and_signal(self.descriptor);
                Failure {
                    runtime_exception: 2, // IoBridge.close's IOException.
                    payload: close.payload, destroy: close.destroy, describe: close.describe,
                    readout: descriptor_io::native_io_bridge_close_exception_readout(close.payload),
                }
            };
            if !failure.payload.is_null() {
                return WriteResult { kind: 7, errno: 0, failure };
            }
        }
        WriteResult::plain(0, 0)
    }
}
extern "C" {
    fn __android_log_write(priority: i32, tag: *const std::ffi::c_char, message: *const std::ffi::c_char) -> i32;
}
unsafe fn report(message: &mut Vec<u8>) {
    message.push(0);
    __android_log_write(6, b"System\0".as_ptr().cast(), message.as_ptr().cast());
}
unsafe extern "C" fn append_message(context: *mut c_void, bytes: *const u8, length: usize) {
    (*context.cast::<Vec<u8>>()).extend_from_slice(std::slice::from_raw_parts(bytes, length));
}
impl Drop for Stream {
    fn drop(&mut self) { unsafe {
        let failure = self.guard.warn_if_open().err()
            .map_or_else(guard::Failure::success, guard::ReportFailure::into_abi);
        if failure.payload.is_null() {
            // stdout/err finalize calls the inherited no-op flush instead of close.
            if !self.standard {
                let closed = self.close();
                if !closed.failure.payload.is_null() {
                    let mut message = b"Uncaught exception thrown by finalizer: ".to_vec();
                    if let Some(describe) = closed.failure.describe {
                        describe(closed.failure.payload, (&mut message as *mut Vec<u8>).cast(), append_message);
                    }
                    report(&mut message);
                    closed.failure.destroy.expect("IoBridge IOException owner")(closed.failure.payload);
                }
            }
        } else {
            // Original warnIfOpen failure leaves the method before close, not a new finally.
            let mut message = b"Uncaught exception thrown by finalizer: ".to_vec();
            if let Some(describe) = failure.describe {
                let length = describe(failure.payload, std::ptr::null_mut(), 0);
                let start = message.len();
                message.resize(start + length, 0);
                describe(failure.payload, message.as_mut_ptr().add(start), length);
            }
            report(&mut message);
            failure.destroy.expect("CloseGuard reporter failure owner")(failure.payload);
        }
        #[cfg(not(native_framework_libcore))]
        fd::native_file_descriptor_release_reference(self.descriptor);
    } }
}
/// # Safety
/// descriptor is null or borrowed live shared FileDescriptor storage. The returned stream
/// acquires its own metadata reference but never owns the underlying operating-system fd.
#[no_mangle]
pub unsafe extern "C" fn native_file_output_stream_borrowed(descriptor: *const c_void) -> *const c_void {
    if descriptor.is_null() { return std::ptr::null(); }
    #[cfg(native_framework_libcore)]
    { Arc::into_raw(Stream::borrowed(FileDescriptor::from_borrowed_raw(descriptor))).cast() }
    #[cfg(not(native_framework_libcore))]
    {
        let out = fd::native_file_descriptor_standard_acquire(1);
        let err = fd::native_file_descriptor_standard_acquire(2);
        let standard = descriptor == out || descriptor == err;
        fd::native_file_descriptor_release_reference(out);
        fd::native_file_descriptor_release_reference(err);
        fd::native_file_descriptor_retain(descriptor);
        Arc::into_raw(Arc::new(Stream { descriptor, standard, tracker: IoTracker::default(),
            _path: None, is_fd_owner: false,
            close_lock: Monitor::new(), closed: AtomicBool::new(false),
            guard: guard::CloseGuard::get() })).cast()
    }
}
fn open_failed(code: i32, io_error: *mut c_void) -> OpenResult {
    let original = match code {
        1 => Some(native_throwable_reference_sdk::null_pointer()),
        2 => Some(native_throwable_reference_sdk::file_not_found_message(Some(
            &"Invalid file path".to_utf16_vec()))),
        3 => Some(native_throwable_reference_sdk::out_of_memory()),
        _ => None,
    }.map_or_else(Failure::success, |result| result.map_or_else(
        |failure| failure.into_original(), |throwable| throwable.into_original()));
    OpenResult { stream: std::ptr::null(), code, io_error,
        initialization: Default::default(), original }
}
/// # Safety
/// path is null or readable UTF-16 for length. Success transfers one owned FOS reference;
/// failure transfers its IoBridge error when non-null, to be released through that owner.
#[no_mangle]
pub unsafe extern "C" fn native_file_output_stream_open(path: *const u16, length: usize,
    append: bool) -> OpenResult {
    if path.is_null() { return open_failed(1, std::ptr::null_mut()); }
    match open_stream(std::slice::from_raw_parts(path, length), append) {
        Ok(stream) => OpenResult { stream: Arc::into_raw(stream).cast(), code: 0,
            io_error: std::ptr::null_mut(), initialization: Default::default(), original: Failure::success() },
        Err(error) => error,
    }
}

fn open_stream(input: &[u16], append: bool) -> Result<Arc<Stream>, OpenResult> {
    let path = match FilePath::new(Some(input)) {
        Ok(path) => path,
        Err(PathError::Null) => return Err(open_failed(1, std::ptr::null_mut())),
        Err(PathError::Allocation(_)) => return Err(open_failed(3, std::ptr::null_mut())),
        Err(PathError::Initialization(initialization)) => {
            let mut result = open_failed(6, std::ptr::null_mut());
            result.initialization.code = initialization.code;
            result.initialization.index = initialization.index;
            return Err(result);
        }
    };
    if path.is_invalid() { return Err(open_failed(2, std::ptr::null_mut())); }
    #[cfg(native_framework_libcore)]
    let descriptor = match native_core_libart::native_io_utils::open_stream_descriptor(path.as_utf16(), Some(append)) {
        Ok(descriptor) => descriptor,
        Err(error) => return Err(open_failed(4, error)),
    };
    #[cfg(not(native_framework_libcore))]
    let descriptor = {
        let mut descriptor = std::ptr::null();
        let failure = unsafe { descriptor_io::native_io_bridge_open_output(path.as_utf16().as_ptr(),
            path.as_utf16().len(), append, &mut descriptor) };
        if !failure.is_null() { return Err(open_failed(4, failure)); }
        descriptor
    };
    let stream = Arc::new(Stream { descriptor, standard: false, tracker: IoTracker::default(),
        close_lock: Monitor::new(), closed: AtomicBool::new(false),
        guard: guard::CloseGuard::get(), _path: Some(path), is_fd_owner: true });
    // The original stable per-instance identity is used only by fdsan, not as an OS fd owner.
    let identity = Arc::as_ptr(&stream) as usize as u32;
    #[cfg(native_framework_libcore)]
    assert_eq!(native_core_libart::native_io_utils::set_output_stream_owner(&stream.descriptor, identity), 0);
    #[cfg(not(native_framework_libcore))]
    assert_eq!(unsafe { descriptor_io::native_io_utils_set_file_output_owner(descriptor, identity) }, 0);
    if stream.guard.open_literal(guard::Closer::Close, None).is_err() {
        return Err(open_failed(3, std::ptr::null_mut()));
    }
    Ok(stream)
}
/// # Safety
/// The stream is retained throughout the use of its returned borrowed FileDescriptor.
#[no_mangle]
pub unsafe extern "C" fn native_file_output_stream_descriptor(stream: *const c_void) -> *const c_void {
    (*stream.cast::<Stream>()).raw_descriptor()
}
/// # Safety
/// stream is a borrowed live reference.
#[no_mangle]
pub unsafe extern "C" fn native_file_output_stream_retain(stream: *const c_void) {
    Arc::increment_strong_count(stream.cast::<Stream>());
}
/// # Safety
/// Consumes one owned stream reference.
#[no_mangle]
pub unsafe extern "C" fn native_file_output_stream_release(stream: *const c_void) {
    drop(Arc::from_raw(stream.cast::<Stream>()));
}
/// # Safety
/// stream is borrowed throughout; bytes is null or readable for length (<= i32::MAX).
/// Non-null failures transfer their original policy owner payload for exactly one release.
#[no_mangle]
pub unsafe extern "C" fn native_file_output_stream_write(stream: *const c_void,
    bytes: *const u8, length: usize, offset: i32, count: i32) -> WriteResult {
    write_region(&*stream.cast::<Stream>(), bytes, length, offset, count)
}

unsafe fn write_region(stream: &Stream, bytes: *const u8, length: usize, offset: i32, count: i32)
    -> WriteResult {
    if let Some(failure) = write_prefix(stream, count) { return failure; }
    #[cfg(native_framework_libcore)]
    { io::write_region(stream.raw_descriptor(), bytes, length, offset, count) }
    #[cfg(not(native_framework_libcore))]
    { io::native_io_bridge_write(stream.raw_descriptor(), bytes, length, offset, count) }
}
fn write_prefix(stream: &Stream, count: i32) -> Option<WriteResult> {
    if stream.closed.load(Ordering::SeqCst) && count > 0 {
        // Preserve the original IOException at this FileOutputStream throw point,
        // not a description recaptured later by PrintWriter/FastPrintWriter.
        extern "C" {
            fn native_io_exception_sdk_new_message(message: *const u16, length: usize)
                -> native_throwable_reference_sdk::ConstructorResult;
        }
        const MESSAGE: &[u16] = &[83, 116, 114, 101, 97, 109, 32, 67, 108, 111, 115, 101, 100];
        let result = unsafe { native_throwable_reference_sdk::constructor_result(
            native_io_exception_sdk_new_message(MESSAGE.as_ptr(), MESSAGE.len())) };
        let (kind, failure) = match result {
            Ok(original) => (6, original.into_original()),
            // A failure constructing IOException (e.g. OOME) is not caught as IO.
            Err(error) => (3, error.into_original()),
        };
        return Some(WriteResult { kind, errno: 0, failure });
    }
    // IoTracker runs BEFORE IoBridge's null/bounds/zero-count gates, including failed writes.
    let failure = stream.tracker.track_write(count);
    if !failure.payload.is_null() { return Some(WriteResult { kind: 3, errno: 0, failure }); }
    None
}
/// Same FileOutputStream write with its original policy before a primitive loan.
/// # Safety
/// stream is the same retained FileOutputStream handle.
#[cfg(target_os = "android")]
pub unsafe fn write_array(stream:*const c_void,bytes:Option<&crate::native_byte_array_storage::ByteArray>,
    offset:i32,count:i32)->Result<(),native_handler_runtime::CallbackFailure>{
    let stream=&*stream.cast::<Stream>();
    if let Some(result)=write_prefix(stream,count){
        let error=Error::Write(result);
        return Err(match error.into_uncaught(){Ok(original)=>native_handler_runtime::CallbackFailure::from_uncaught(original),
            Err(original)=>native_handler_runtime::CallbackFailure::new(original)});
    }
    native_core_libart::native_io_utils::write_array(stream.raw_descriptor(),bytes,offset,count)
}
/// # Safety
/// stream is a borrowed live reference. Does not release metadata; closes only owned fds.
#[no_mangle]
pub unsafe extern "C" fn native_file_output_stream_close(stream: *const c_void) -> WriteResult {
    (*stream.cast::<Stream>()).close()
}

#[cfg(native_framework_libcore)]
#[path = "sdk_records.rs"]
pub(crate) mod sdk;
#[cfg(not(native_framework_libcore))]
use native_file_output_stream_sdk as sdk;
use native_file_path_client::{FailureReference as SdkFailure, FileReference as SdkFile, StreamFailureReference};
use native_file_output_stream_abi::Error as SdkOriginalError;
fn sdk_success() -> SdkFailure {
    SdkFailure { data: std::ptr::null_mut(), release: None, description: sdk_description,
        readout: native_throwable_print_abi::BorrowedException::UNAVAILABLE,
        status: 0, runtime_exception: 0, errno: 0 }
}
// API: C:java.io.FileOutputStream#<init>(java.io.File)
unsafe extern "C" fn sdk_release_error(data: *mut c_void) {
    drop(Box::from_raw(data.cast::<SdkOriginalError>()));
}
// API: M:java.lang.Throwable#getMessage()
unsafe extern "C" fn sdk_description(data: *const c_void) -> native_throwable_text_abi::Description {
    if data.is_null() { native_throwable_text_abi::Description::failed(1) }
    else { (*data.cast::<SdkOriginalError>()).description() }
}
/// Retain the original FileOutputStream error with its SDK classification.
#[cfg(native_framework_libcore)]
pub fn api_failure(error: Error) -> native_file_path_client::Failure {
    // sdk_error publishes this same owned error and its original descriptor.
    unsafe { native_file_path_client::Failure::from_owned(sdk_error(error)) }
}

fn sdk_error(error: SdkOriginalError) -> SdkFailure {
    let readout = error.exception_readout()
        .unwrap_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE);
    let actual = unsafe { readout.root().and_then(|root| root.description.as_ref()) };
    let is_oom = actual.map_or_else(|| matches!(&error, SdkOriginalError::ArrayLength)
        || matches!(&error, SdkOriginalError::Open(result) if result.code == 3),
        |description| description.catch_membership() == Some(native_throwable_text_abi::CatchMembership::OutOfMemory));
    let runtime = if !readout.context.is_null() { readout.operations.runtime_exception } else { match &error {
        SdkOriginalError::Open(result) => result.code == 1,
        SdkOriginalError::Write(result) => matches!(result.kind, 4 | 5)
            || (result.kind == 3 && result.failure.runtime_exception == 1),
        SdkOriginalError::NullDescriptor => true, _ => false,
    } };
    let status = if is_oom { 3 } else if error.is_io() { 4 } else if runtime { 2 } else { 1 };
    SdkFailure { data: Box::into_raw(Box::new(error)).cast(), release: Some(sdk_release_error),
        description: sdk_description, readout, status, runtime_exception: u8::from(runtime), errno: 0 }
}
// API: M:java.io.OutputStream#write(byte[],int,int), M:java.io.OutputStream#close()
unsafe extern "C" fn sdk_into_uncaught(data: *mut c_void) -> native_thread_abi::UncaughtFailure {
    let original = *Box::from_raw(data.cast::<Error>());
    original.into_uncaught().expect("original FileOutputStream error readout")
}
// API: C:java.io.FileOutputStream#<init>(java.io.File)
unsafe extern "C" fn sdk_retain(data: *const c_void) { native_file_output_stream_retain(data); }
// API: C:java.io.FileOutputStream#<init>(java.io.File)
unsafe extern "C" fn sdk_release(data: *const c_void) { native_file_output_stream_release(data); }

// API: M:java.io.OutputStream#write(byte[],int,int)
unsafe extern "C" fn sdk_write(data: *const c_void, bytes: *const u8, length: usize, count: i32) -> StreamFailureReference {
    sdk_written(native_file_output_stream_write(data, bytes, length, 0, count))
}
fn sdk_written(result: WriteResult) -> StreamFailureReference {
    if result.kind == 0 {
        return StreamFailureReference { failure: sdk_success(), into_uncaught: None };
    }
    let error = SdkOriginalError::Write(result);
    let into_uncaught = error.exception_readout().is_some().then_some(sdk_into_uncaught as _);
    StreamFailureReference { failure: sdk_error(error), into_uncaught }
}
// API: M:java.io.FileOutputStream#write(int)
unsafe extern "C" fn sdk_write_byte(data: *const c_void, byte: i32) -> StreamFailureReference {
    let bytes = [byte as u8];
    sdk_written(native_file_output_stream_write(data, bytes.as_ptr(), bytes.len(), 0, 1))
}
// API: M:java.io.OutputStream#close()
unsafe extern "C" fn sdk_close(data: *const c_void) -> StreamFailureReference { sdk_written(native_file_output_stream_close(data)) }
// API: M:java.io.FileOutputStream#getFD()
unsafe extern "C" fn sdk_descriptor(data: *const c_void) -> native_file_descriptor_sdk::Reference {
    let descriptor = native_file_output_stream_descriptor(data);
    #[cfg(target_os = "android")]
    { crate::native_file_descriptor::sdk_reference(descriptor) }
    #[cfg(not(target_os = "android"))]
    { fd::native_file_descriptor_retain(descriptor);
      native_file_descriptor_sdk::Reference::from_owned_parts(descriptor,
        fd::native_file_descriptor_retain, fd::native_file_descriptor_release_reference,
        fd::native_file_descriptor_sync) }
}
static SDK_OPERATIONS: sdk::Operations = sdk::Operations { write: sdk_write,
    write_byte: sdk_write_byte, close: sdk_close, descriptor: sdk_descriptor };

/// Original FileOutputStream(File) on the same retained File path.
/// # Safety
/// source is null or a live original File API reference. Null is handled, never a Safety escape.
// API: C:java.io.FileOutputStream#<init>(java.io.File)
#[no_mangle]
pub unsafe extern "C" fn native_file_output_stream_sdk_new(source: *const SdkFile) -> sdk::ConstructorResult {
    let result = open_file_reference(source);
    if result.code == 0 {
        sdk::ConstructorResult { stream: describe_sdk_stream(result.stream), error: sdk_success() }
    } else {
        sdk::ConstructorResult {
            stream: describe_sdk_stream(std::ptr::null()),
            error: sdk_error(SdkOriginalError::Open(result)),
        }
    }
}

unsafe fn open_file_reference(source: *const SdkFile) -> OpenResult {
    let path = if source.is_null() || (*source).data.is_null() { native_file_path_client::Text {
        units: std::ptr::null(), length: 0 } }
        else { ((*(*source).operations).path)((*source).data) };
    native_file_output_stream_open(path.units, path.length, false)
}

fn describe_sdk_stream(data: *const c_void) -> sdk::Reference {
    sdk::Reference { data, retain: sdk_retain, release: sdk_release, operations: &SDK_OPERATIONS }
}

/// Transfers the original FileOutputStream to its SDK caller.
#[cfg(native_framework_libcore)]
pub(crate) fn into_sdk_reference(stream: FileOutputStream) -> sdk::Reference {
    describe_sdk_stream(stream.into_owned_handle())
}

/// # Safety
/// The descriptor and referenced stream remain live throughout this admission.
#[cfg(native_framework_libcore)]
pub(crate) unsafe fn retain_sdk_reference(reference: &sdk::Reference) -> Option<FileOutputStream> {
    if reference.data.is_null() || !std::ptr::eq(reference.operations, &SDK_OPERATIONS) {
        return None;
    }
    Some(unsafe { FileOutputStream::from_borrowed_handle(reference.data) })
}
