// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/util/AtomicFile.java
// Copyright (C) 2009 The Android Open Source Project

//! Stateless AtomicFile API handles. Paths, recovery and commit state stay in the Framework owner.
#![deny(unsafe_op_in_unsafe_fn)]
use native_file_input_stream_sdk::{FileInputStream, Reference as ReadReference};
use native_file_output_stream_sdk::{FileOutputStream, Reference as WriteReference};
use native_file_path_client::{FilePath, FileReference, OperationError, StreamFailure};
use native_handler_runtime::CallbackFailure;
use native_throwable_print_abi::BorrowedException;
use std::{ffi::c_void, fmt, io, ptr::NonNull};

mod transport;
pub use transport::{encode_kind, FailureView, ResultReceiver};
extern "C" {
    fn native_atomic_file_sdk_new(path: *const u16, length: usize, result: ResultReceiver, out: *mut c_void);
    fn native_atomic_file_sdk_exists(owner: *const c_void, output: *mut bool) -> *mut c_void;
    fn native_atomic_file_sdk_new_tagged(base: *const FileReference,
        tag: *const u8, tag_length: usize, owner: *mut *mut c_void) -> *mut c_void;
    fn native_atomic_file_sdk_release(owner: *mut c_void);
    fn native_atomic_file_sdk_open_read(owner: *const c_void,
        result: ResultReceiver<*const ReadReference>, out: *mut c_void);
    fn native_atomic_file_sdk_start_write(owner: *mut c_void,
        result: ResultReceiver<*const WriteReference>, out: *mut c_void);
    fn native_atomic_file_sdk_finish_write(owner: *const c_void, stream: *const WriteReference,
        result: ResultReceiver, out: *mut c_void);
    fn native_atomic_file_sdk_fail_write(owner: *const c_void, stream: *const WriteReference,
        result: ResultReceiver, out: *mut c_void);
}
#[derive(Clone)]
struct Failure(FailureView);
unsafe impl Send for Failure {}
unsafe impl Sync for Failure {}
impl fmt::Display for Failure {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        // API: M:android.util.AtomicFile#openRead()
        unsafe extern "C" fn receive(out: *mut c_void, text: *const u8, count: usize) {
            let bytes = unsafe { std::slice::from_raw_parts(text, count) };
            unsafe { *out.cast::<String>() = std::str::from_utf8_unchecked(bytes).to_owned(); }
        }
        let mut text = String::new();
        unsafe { (self.0.describe)(self.0.reference.as_ptr(), (&mut text as *mut String).cast(), receive); }
        out.write_str(&text)
    }
}
impl fmt::Debug for Failure {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result { fmt::Display::fmt(self, out) }
}
impl std::error::Error for Failure {}
// API: M:android.util.AtomicFile#openRead()
unsafe extern "C" fn receive(out: *mut c_void, object: *mut c_void, error: *const FailureView) {
    let result = unsafe { receive_result(error, || object) };
    unsafe { *out.cast::<Option<io::Result<*mut c_void>>>() = Some(result); }
}
// API: M:android.util.AtomicFile#openRead()
unsafe extern "C" fn receive_input(out: *mut c_void, stream: *const ReadReference, error: *const FailureView) {
    let result = unsafe { receive_result(error, || FileInputStream::from_owned_reference(*stream)) };
    unsafe { *out.cast::<Option<io::Result<FileInputStream>>>() = Some(result); }
}
// API: M:android.util.AtomicFile#startWrite()
unsafe extern "C" fn receive_output(out: *mut c_void, stream: *const WriteReference, error: *const FailureView) {
    let result = unsafe { receive_result(error, || FileOutputStream::from_owned_reference(*stream)) };
    unsafe { *out.cast::<Option<io::Result<FileOutputStream>>>() = Some(result); }
}
unsafe fn receive_result<T>(error: *const FailureView, success: impl FnOnce() -> T) -> io::Result<T> {
    if let Some(error) = unsafe { error.as_ref() } {
        Err(io::Error::new(decode_kind(error.kind), Failure(error.clone())))
    } else { Ok(success()) }
}
fn call(operation: impl FnOnce(ResultReceiver, *mut c_void)) -> io::Result<*mut c_void> {
    let mut result: Option<io::Result<*mut c_void>> = None;
    operation(receive, (&mut result as *mut Option<io::Result<*mut c_void>>).cast());
    result.expect("AtomicFile synchronous result")
}
/// One original AtomicFile. No client-local recovery, path cache, logger or persistence state.
pub struct AtomicFile(NonNull<c_void>);
unsafe impl Send for AtomicFile {}
unsafe impl Sync for AtomicFile {}
impl AtomicFile {
    /// Original File/AtomicFile constructor ingress for a Native caller's Unicode path.
    /// Only API argument conversion occurs here; fields and state machine stay in Framework.
    pub fn from_native_path(base: &std::path::Path) -> io::Result<Self> {
        Self::new(FilePath::from_native_path(base)?)
    }
    /// The reached AtomicFile(File) constructor, with the original null commit logger.
    pub fn new(base: FilePath) -> io::Result<Self> {
        call(|result, out| unsafe { native_atomic_file_sdk_new(
            base.as_utf16().as_ptr(), base.as_utf16().len(), result, out) })
            .map(|owner| Self(NonNull::new(owner).expect("AtomicFile instance")))
    }
    /// Original @hide predicate over the same constructor-selected base and legacy .bak File.
    /// This never restores .bak, opens .new, creates a stream or changes the selected copy source.
    pub fn exists(&self) -> Result<bool, CallbackFailure> {
        let mut output = false;
        let failure = unsafe { native_atomic_file_sdk_exists(self.0.as_ptr(), &mut output) };
        if failure.is_null() { Ok(output) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Reached AtomicFile(File, String) constructor with the actual nonnull
    /// UTF-8 commit tag, rather than silently choosing the null-logger overload.
    /// Selected Bubble and SettingsState callers supply their original nonnull ASCII tags.
    pub fn with_commit_tag(base: FilePath, tag: &str) -> Result<Self, CallbackFailure> {
        let mut owner = std::ptr::null_mut();
        let failure = unsafe { native_atomic_file_sdk_new_tagged(
            base.as_reference(), tag.as_ptr(), tag.len(), &mut owner) };
        if !failure.is_null() {
            return Err(unsafe { CallbackFailure::from_owned_handle(failure) });
        }
        Ok(Self(NonNull::new(owner).expect("AtomicFile instance")))
    }
    /// Transfers the same opened FileInputStream, with no extra close guard or reopen.
    pub fn open_read(&self) -> io::Result<FileInputStream> {
        let mut result: Option<io::Result<FileInputStream>> = None;
        unsafe { native_atomic_file_sdk_open_read(self.0.as_ptr(), receive_input, std::ptr::from_mut(&mut result).cast()); }
        result.expect("AtomicFile openRead synchronous result")
    }
    /// Original public startWrite(), using the constructor-selected logger's existing timing.
    pub fn start_write(&mut self) -> io::Result<FileOutputStream> {
        let mut result: Option<io::Result<FileOutputStream>> = None;
        unsafe { native_atomic_file_sdk_start_write(self.0.as_ptr(), receive_output, std::ptr::from_mut(&mut result).cast()); }
        result.expect("AtomicFile startWrite synchronous result")
    }
    /// Borrows the same stream through original sync/close/rename; null is the original no-op.
    pub fn finish_write(&self, stream: Option<&FileOutputStream>) -> io::Result<()> {
        call(|result, out| unsafe { native_atomic_file_sdk_finish_write(self.0.as_ptr(),
            stream.map_or(std::ptr::null(), |stream| std::ptr::from_ref(stream.as_reference())), result, out) }).map(|_| ())
    }
    /// Borrows the same stream through original sync/close/delete; null is the original no-op.
    pub fn fail_write(&self, stream: Option<&FileOutputStream>) -> io::Result<()> {
        call(|result, out| unsafe { native_atomic_file_sdk_fail_write(self.0.as_ptr(),
            stream.map_or(std::ptr::null(), |stream| std::ptr::from_ref(stream.as_reference())), result, out) }).map(|_| ())
    }
}
#[derive(Debug)]
struct ExistsFailure(CallbackFailure);
impl fmt::Display for ExistsFailure {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result { fmt::Display::fmt(&self.0, output) }
}
impl std::error::Error for ExistsFailure {}
/// Native caller adaptation of the original AtomicFile(File).exists API pair.
/// This is not a second base/backup selection algorithm. File.exists has no IOException
/// branch; its actual unchecked/opaque failure stays distinct inside the I/O transport.
pub fn atomic_file_exists(base: &std::path::Path) -> io::Result<bool> {
    AtomicFile::from_native_path(base)?.exists()
        .map_err(|original| io::Error::new(io::ErrorKind::Other, ExistsFailure(original)))
}
/// Transfers the actual AtomicFile SDK error and its original Throwable lease to a callback.
/// Opaque producer failures remain opaque; this does not construct or infer an exception class.
pub fn into_callback_failure(error: io::Error) -> CallbackFailure {
    if let Some(original) = error.get_ref().and_then(|error| error.downcast_ref::<ExistsFailure>()) {
        return original.0.clone();
    }
    let Some(readout) = exception_readout(&error) else { return CallbackFailure::new(error); };
    // API: C:android.util.AtomicFile#<init>(java.io.File)
    unsafe extern "C" fn release(data: *mut c_void) { drop(unsafe { Box::from_raw(data.cast::<io::Error>()) }); }
    unsafe { CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
        error: native_thread_abi::Failure { payload: Box::into_raw(Box::new(error)).cast(),
            destroy: Some(release), describe: None },
        thread_death: readout.operations.thread_death, print_stack: None, readout,
    }) }
}
impl Drop for AtomicFile {
    fn drop(&mut self) { unsafe { native_atomic_file_sdk_release(self.0.as_ptr()); } }
}
/// Original classification, including local stream errors from this same canonical SDK.
/// The Rust I/O carrier alone does not prove an Android IOException catch category.
pub fn is_io_error(error: &io::Error) -> bool {
    let Some(source) = error.get_ref() else { return false; };
    if source.is::<ExistsFailure>() { return false; }
    if let Some(error) = source.downcast_ref::<Failure>() { return error.0.io; }
    if let Some(error) = source.downcast_ref::<OperationError>() { return error.is_io(); }
    if let Some(error) = source.downcast_ref::<StreamFailure>() { return error.is_io(); }
    false
}
/// Original FileNotFoundException category, not merely a missing POSIX pathname.
pub fn is_file_not_found(error: &io::Error) -> bool {
    let Some(source) = error.get_ref() else { return false; };
    source.downcast_ref::<Failure>().is_some_and(|error| error.0.file_not_found)
}
/// Borrows the original Throwable graph until its enclosing error is released.
pub fn exception_readout(error: &io::Error) -> Option<BorrowedException> {
    let source = error.get_ref()?;
    if let Some(error) = source.downcast_ref::<ExistsFailure>() {
        // The owning CF remains retained; release only this temporary Runtime read lease.
        let original = error.0.uncaught()?;
        let readout = original.readout;
        if let Some(release) = original.error.destroy { unsafe { release(original.error.payload) }; }
        return Some(readout);
    }
    if let Some(error) = source.downcast_ref::<Failure>() {
        return if error.0.has_readout { Some(error.0.readout) } else { None };
    }
    if let Some(error) = source.downcast_ref::<StreamFailure>() { return error.exception_readout(); }
    source.downcast_ref::<OperationError>().and_then(OperationError::exception_readout)
}
fn decode_kind(kind: u32) -> io::ErrorKind {
    use io::ErrorKind::*;
    match kind { 1=>NotFound,2=>PermissionDenied,3=>ConnectionRefused,4=>ConnectionReset,
        5=>ConnectionAborted,6=>NotConnected,7=>AddrInUse,8=>AddrNotAvailable,9=>BrokenPipe,
        10=>AlreadyExists,11=>WouldBlock,12=>InvalidInput,13=>InvalidData,14=>TimedOut,
        15=>WriteZero,16=>Interrupted,17=>UnexpectedEof,18=>Unsupported,19=>OutOfMemory,_=>Other }
}
