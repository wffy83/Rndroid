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

//! java.io.FileInputStream's canonical pathname/read/close owner; Host retains its getChannel path.
//! Thread/descriptor/path/CloseGuard/FileChannel operations remain in their original owners.
#![allow(missing_docs)]


#[cfg(native_framework_libcore)]
use crate::native_io_utils_input_abi;
#[cfg(native_core_oj_image)]
use crate::native_core_oj as core_oj_root;
#[cfg(not(native_core_oj_image))]
use crate as core_oj_root;
#[cfg(native_core_oj_image)]
use core_oj_root::native_core_libart;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_core_oj::native_core_libart;
#[cfg(not(native_core_oj_image))]
extern crate self as native_file_input_stream;
#[cfg(not(native_core_oj_image))]
extern crate native_file_path_owner;
#[cfg(native_core_oj_image)]
use native_core_libart::native_io_tracker;

mod typed;
pub use typed::{file_failure, FileInputStream, ScopedInput};
#[cfg(native_framework_libcore)]
#[path = "client.rs"]
mod error;
#[cfg(native_framework_libcore)]
pub use error::Error;
#[cfg(not(native_framework_libcore))]
pub use native_file_input_stream_client::Error;
#[cfg(native_framework_libcore)]
use error::constructor_description;
#[cfg(not(native_framework_libcore))]
use native_file_input_stream_client::constructor_description;
#[cfg(native_framework_libcore)]
mod results;
#[cfg(native_framework_libcore)]
use results::{OpenResult, SkipResult};
#[cfg(native_framework_libcore)]
use error_text::{
    native_file_input_stream_open_description, native_file_input_stream_read_description,
    native_file_input_stream_skip_description,
};
/// Original read failure facts for same-platform Rust consumers. The first
/// value is this producer's explicit IOException category; a policy failure can
/// independently carry concrete catch membership in its retained readout.
/// The owning io::Error protects the borrowed metadata through synchronous use.
/// This accepts only the actual Read result and performs no stream operation,
/// ABI dispatch, payload reinterpretation, or reclassification of other errors.
pub fn read_failure(error: &std::io::Error)
    -> Option<(bool, Option<native_throwable_print_abi::BorrowedException>)> {
    let original = error.get_ref()?.downcast_ref::<Error>()?;
    match original {
        Error::Read(_) => Some((original.is_io(), original.exception_readout())),
        _ => None,
    }
}
use native_block_guard_abi::Operation;
#[cfg(native_framework_libcore)]
use crate::native_block_guard::thread_operation;
#[cfg(not(native_framework_libcore))]
use native_block_guard_abi::thread_operation;
use native_core_libart::native_close_guard as guard;
#[cfg(not(native_framework_libcore))]
use native_file_descriptor_abi as fd;
#[cfg(native_framework_libcore)]
use crate::native_file_descriptor::FileDescriptor;
#[cfg(native_framework_libcore)]
use std::mem::ManuallyDrop;
use native_thread_abi::Failure;
#[cfg(not(native_framework_libcore))]
use native_file_input_stream_abi::{OpenResult, SkipResult};
use core_oj_root::native_file_path_owner::{FilePath, PathError};
use native_io_tracker::IoTracker;
#[cfg(native_framework_libcore)]
use native_core_libart::native_io_utils as io;
#[cfg(not(native_framework_libcore))]
use native_io_utils_descriptor_abi as io;
#[cfg(not(native_framework_libcore))]
use native_io_utils_input_abi as input;
use native_io_utils_input_abi::ReadResult;
use native_monitor_client::Monitor;
#[cfg(not(native_framework_libcore))]
use std::{cell::UnsafeCell, mem::MaybeUninit};
use std::{
    ffi::c_void,
    sync::{
        atomic::{AtomicBool, AtomicPtr, Ordering},
        Arc,
    },
};

mod error_text;
// The original getChannel is now consumed by SystemFonts.mmap on this same stream owner.
mod channel;
#[cfg(not(native_framework_libcore))]
pub use channel::native_file_input_stream_channel;
extern "C" {
    fn native_file_input_stream_available_fd(fd: i32, bytes: *mut i64) -> i32;
}
#[cfg(not(native_framework_libcore))]
#[derive(Clone, Copy)]
struct ChannelOperations {
    close: unsafe extern "C" fn(*const c_void) -> Failure,
    release_cache: unsafe extern "C" fn(*const c_void),
    close_readout: unsafe fn(&Failure) -> native_throwable_print_abi::BorrowedException,
}
pub(crate) struct Stream {
    #[cfg(native_framework_libcore)]
    fd: ManuallyDrop<FileDescriptor>,
    #[cfg(not(native_framework_libcore))]
    fd: *const c_void,
    _path: Option<FilePath>,
    is_fd_owner: bool,
    is_standard_input: bool,
    _this_monitor: Monitor,
    close_lock: Monitor,
    closed: AtomicBool,
    tracker: IoTracker,
    // Original non-volatile channel field is published only once under this monitor. Native
    // atomic pointer avoids a Rust data race; close does NOT take the constructor's monitor.
    channel: AtomicPtr<c_void>,
    // Both resident operations are initialized once before channel's Release publication.
    // Non-null Acquire consumers may copy them; neither operation slot is ever overwritten.
    #[cfg(not(native_framework_libcore))]
    channel_operations: UnsafeCell<MaybeUninit<ChannelOperations>>,
    guard: guard::CloseGuard,
}
unsafe impl Send for Stream {}
unsafe impl Sync for Stream {}
// Keep close-result provenance at the producer. A channel failure is not safe to reinterpret
// as an IoBridge payload; the counter path has no channel and retains IoBridge's real readout.
struct CloseFailure {
    original: Failure,
    readout: native_throwable_print_abi::BorrowedException,
}
impl Drop for CloseFailure {
    fn drop(&mut self) {
        if let Some(release) = self.original.destroy { unsafe { release(self.original.payload); } }
    }
}
unsafe extern "C" fn release_close_failure(payload: *mut c_void) {
    drop(Box::from_raw(payload.cast::<CloseFailure>()));
}
unsafe extern "C" fn describe_close_failure(
    payload: *const c_void,
    context: *mut c_void,
    text: native_thread_abi::Text,
) {
    let original = &(*payload.cast::<CloseFailure>()).original;
    if let Some(describe) = original.describe {
        describe(original.payload, context, text);
    }
}
fn retain_close_failure(
    original: Failure,
    readout: native_throwable_print_abi::BorrowedException,
) -> Failure {
    let describe = original.describe.map(|_| describe_close_failure as _);
    Failure {
        payload: Box::into_raw(Box::new(CloseFailure { original, readout })).cast(),
        destroy: Some(release_close_failure),
        describe,
    }
}
/// # Safety
/// failure is a live failed result from this FileInputStream close entry, not another owner.
#[no_mangle]
pub unsafe extern "C" fn native_file_input_stream_close_exception_readout(
    failure: *const Failure,
) -> *const c_void {
    let failure = &*failure;
    if failure.payload.is_null() {
        std::ptr::null()
    } else {
        (&(*failure.payload.cast::<CloseFailure>()).readout
            as *const native_throwable_print_abi::BorrowedException)
            .cast()
    }
}
impl Stream {
    fn raw_descriptor(&self) -> *const c_void {
        #[cfg(native_framework_libcore)]
        { self.fd.as_raw() }
        #[cfg(not(native_framework_libcore))]
        { self.fd }
    }

    fn descriptor_number(&self) -> i32 {
        #[cfg(native_framework_libcore)]
        { self.fd.get_int() }
        #[cfg(not(native_framework_libcore))]
        { unsafe { fd::native_file_descriptor_get(self.fd) } }
    }

    pub(crate) fn close(&self) -> Failure {
        unsafe {
            {
                let _lock = self.close_lock.enter();
                if self.closed.load(Ordering::SeqCst) {
                    return Failure::success();
                }
                self.closed.store(true, Ordering::SeqCst);
            }
            self.guard.close();
            let cached = self.channel.load(Ordering::Acquire);
            if !cached.is_null() {
                #[cfg(native_framework_libcore)]
                let failure = core_oj_root::native_file_channel::close_cache(cached);
                #[cfg(not(native_framework_libcore))]
                let operations = (*self.channel_operations.get()).assume_init();
                #[cfg(not(native_framework_libcore))]
                let failure = (operations.close)(cached);
                if !failure.payload.is_null() {
                    #[cfg(native_framework_libcore)]
                    let readout = core_oj_root::native_file_channel::close_failure_readout(&failure);
                    #[cfg(not(native_framework_libcore))]
                    let readout = (operations.close_readout)(&failure);
                    return retain_close_failure(failure, readout);
                }
            }
            if self.is_fd_owner {
                #[cfg(native_framework_libcore)]
                let (failure, readout) = {
                    let close = io::close_file(&self.fd);
                    (Failure { payload: close.payload, destroy: close.destroy, describe: close.describe }, close.readout)
                };
                #[cfg(not(native_framework_libcore))]
                let (failure, readout) = {
                    let failure = io::native_io_bridge_close_and_signal(self.fd);
                    let readout = io::native_io_bridge_close_exception_readout(failure.payload);
                    (failure, readout)
                };
                if failure.payload.is_null() {
                    failure
                } else {
                    let readout = readout
                        .cast::<native_throwable_print_abi::BorrowedException>()
                        .as_ref()
                        .copied()
                        .unwrap_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE);
                    retain_close_failure(failure, readout)
                }
            } else {
                Failure::success()
            }
        }
    }
}
extern "C" {
    fn __android_log_write(priority: i32, tag: *const std::ffi::c_char, message: *const std::ffi::c_char) -> i32;
}
unsafe extern "C" fn append_text(context: *mut c_void, text: *const u8, length: usize) {
    (*context.cast::<Vec<u8>>()).extend_from_slice(std::slice::from_raw_parts(text, length));
}
unsafe fn report_close_failure(failure: Failure) {
    if failure.payload.is_null() {
        return;
    }
    let mut message = b"Uncaught exception thrown by finalizer: ".to_vec();
    if let Some(describe) = failure.describe {
        describe(
            failure.payload,
            (&mut message as *mut Vec<u8>).cast(),
            append_text,
        );
    }
    message.push(0);
    __android_log_write(6, b"System\0".as_ptr().cast(), message.as_ptr().cast());
    failure.destroy.expect("IOException owner")(failure.payload);
}
impl Drop for Stream {
    fn drop(&mut self) {
        unsafe {
            let failure = self.guard.warn_if_open().err()
                .map_or_else(guard::Failure::success, guard::ReportFailure::into_abi);
            if failure.payload.is_null() {
                if !self.is_standard_input {
                    report_close_failure(self.close());
                }
            } else {
                // Original resource-finalizer exception boundary: report the failure, do not
                // invent a finally around FileInputStream.finalize's warnIfOpen followed by close.
                let mut message = b"Uncaught exception thrown by finalizer: ".to_vec();
                if let Some(describe) = failure.describe {
                    let length = describe(failure.payload, std::ptr::null_mut(), 0);
                    let start = message.len();
                    message.resize(start + length, 0);
                    describe(failure.payload, message.as_mut_ptr().add(start), length);
                }
                message.push(0);
                __android_log_write(6, b"System\0".as_ptr().cast(), message.as_ptr().cast());
                failure.destroy.expect("reporting failure owner")(failure.payload);
            }
            // Keep all parent fields alive until the cached channel's own finalization returns.
            let cached = self.channel.load(Ordering::Acquire);
            if !cached.is_null() {
                #[cfg(native_framework_libcore)]
                core_oj_root::native_file_channel::release_cache(cached);
                #[cfg(not(native_framework_libcore))]
                {
                    let operations = (*self.channel_operations.get()).assume_init();
                    (operations.release_cache)(cached);
                }
            }
            #[cfg(native_framework_libcore)]
            ManuallyDrop::drop(&mut self.fd);
            #[cfg(not(native_framework_libcore))]
            fd::native_file_descriptor_release_reference(self.fd);
        }
    }
}
fn failed(code: i32, io_error: *mut c_void) -> OpenResult {
    // These are FileInputStream's own original constructor throws, rather than
    // an IoBridge result. Capture the actual Throwable at this producer, not
    // when a later catch/print operation asks to inspect it. Code 7 preserves a
    // failure of constructing that Throwable, so OOM cannot become IOException.
    // io_error is a code-tagged owned slot: code 4 retains the original IoUtils
    // object; codes 1/2/3/5/7 own this existing UncaughtFailure transport instead.
    let constructed = match code {
        1 => Some(native_throwable_reference_sdk::null_pointer()),
        2 => Some(native_throwable_reference_sdk::file_not_found_message(
            Some(&(*b"Invalid file path").map(u16::from)),
        )),
        3 => Some(native_throwable_reference_sdk::out_of_memory()),
        5 => Some(native_throwable_reference_sdk::null_pointer_message(Some(
            &(*b"fdObj == null").map(u16::from),
        ))),
        _ => None,
    };
    let (code, io_error) = match constructed {
        Some(result) => {
            let (code, cause) = match result {
                Ok(original) => (code, original.into_cause()),
                Err(original) => (7, original.into_cause()),
            };
            let original = native_thread_abi::UncaughtFailure {
                error: Failure {
                    payload: cause.context,
                    destroy: cause.release,
                    describe: cause.describe,
                },
                thread_death: cause.readout.operations.thread_death,
                print_stack: cause.print_stack,
                readout: cause.readout,
            };
            (code, Box::into_raw(Box::new(original)).cast())
        }
        None => (code, io_error),
    };
    OpenResult {
        stream: std::ptr::null(),
        code,
        io_error,
        initialization: Default::default(),
    }
}
/// # Safety
/// path is null or borrowed readable UTF-16. Success transfers one stream reference; failure
/// transfers only the original IoUtils error when present. No path bytes cross a Rust ABI.
#[no_mangle]
pub unsafe extern "C" fn native_file_input_stream_open(
    path: *const u16,
    length: usize,
) -> OpenResult {
    // Original String overload delegates with null File, without evaluating new File(null).
    if path.is_null() {
        return failed(1, std::ptr::null_mut());
    }
    match open_stream(std::slice::from_raw_parts(path, length)) {
        Ok(stream) => OpenResult {
            stream: Arc::into_raw(stream).cast(),
            code: 0,
            io_error: std::ptr::null_mut(),
            initialization: Default::default(),
        },
        Err(error) => error,
    }
}

fn open_stream(input: &[u16]) -> Result<Arc<Stream>, OpenResult> {
    let path = match FilePath::new(Some(input)) {
        Ok(path) => path,
        Err(PathError::Null) => return Err(failed(1, std::ptr::null_mut())),
        Err(PathError::Allocation(_)) => return Err(failed(3, std::ptr::null_mut())),
        Err(PathError::Initialization(initialization)) => {
            let mut error = failed(6, std::ptr::null_mut());
            error.initialization = initialization;
            return Err(error);
        }
    };
    if path.is_invalid() {
        return Err(failed(2, std::ptr::null_mut()));
    }
    #[cfg(native_framework_libcore)]
    let descriptor = match native_core_libart::native_io_utils::open_stream_descriptor(path.as_utf16(), None) {
        Ok(descriptor) => ManuallyDrop::new(descriptor),
        Err(error) => return Err(failed(4, error)),
    };
    #[cfg(not(native_framework_libcore))]
    let descriptor = {
        let mut descriptor = std::ptr::null();
        let io_error = unsafe { io::native_io_bridge_open_readonly(
            path.as_utf16().as_ptr(), path.as_utf16().len(), &mut descriptor,
        ) };
        if !io_error.is_null() {
            return Err(failed(4, io_error));
        }
        descriptor
    };
    let stream = Arc::new(Stream {
        fd: descriptor,
        _path: Some(path),
        is_fd_owner: true,
        is_standard_input: false,
        _this_monitor: Monitor::new(),
        close_lock: Monitor::new(),
        closed: AtomicBool::new(false),
        tracker: IoTracker::default(),
        channel: AtomicPtr::new(std::ptr::null_mut()),
        #[cfg(not(native_framework_libcore))]
        channel_operations: UnsafeCell::new(MaybeUninit::uninit()),
        guard: guard::CloseGuard::get(),
    });
    let identity = Arc::as_ptr(&stream) as usize as u32;
    #[cfg(native_framework_libcore)]
    assert_eq!(native_core_libart::native_io_utils::set_input_stream_owner(&stream.fd, identity), 0);
    #[cfg(not(native_framework_libcore))]
    assert_eq!(unsafe { io::native_io_utils_set_file_input_owner(descriptor, identity) }, 0);
    if stream.guard.open_literal(guard::Closer::Close, None).is_err()
    {
        return Err(failed(3, std::ptr::null_mut()));
    }
    Ok(stream)
}
/// Original FileInputStream(FileDescriptor), including its default isFdOwner=false.
/// # Safety
/// descriptor is null or a live original FileDescriptor; a reference is retained, not the fd.
#[no_mangle]
pub unsafe extern "C" fn native_file_input_stream_borrowed(descriptor: *const c_void) -> OpenResult {
    if descriptor.is_null() {
        return failed(5, std::ptr::null_mut());
    }
    #[cfg(native_framework_libcore)]
    let stream = borrow_descriptor(FileDescriptor::from_borrowed_raw(descriptor));
    #[cfg(not(native_framework_libcore))]
    let stream = {
        fd::native_file_descriptor_retain(descriptor);
        let stdin = fd::native_file_descriptor_standard_acquire(0);
        let is_standard_input = descriptor == stdin;
        fd::native_file_descriptor_release_reference(stdin);
        borrowed_stream(descriptor, is_standard_input)
    };
    OpenResult {
        stream: Arc::into_raw(stream).cast(),
        code: 0,
        io_error: std::ptr::null_mut(),
        initialization: Default::default(),
    }
}

#[cfg(native_framework_libcore)]
fn borrow_descriptor(descriptor: FileDescriptor) -> Arc<Stream> {
    let is_standard_input = descriptor.same_object(&FileDescriptor::standard(0));
    borrowed_stream(ManuallyDrop::new(descriptor), is_standard_input)
}

fn borrowed_stream(
    #[cfg(native_framework_libcore)] descriptor: ManuallyDrop<FileDescriptor>,
    #[cfg(not(native_framework_libcore))] descriptor: *const c_void,
    is_standard_input: bool,
) -> Arc<Stream> {
    // Original descriptor constructor neither opens CloseGuard nor sets the fdsan owner.
    Arc::new(Stream {
        fd: descriptor,
        _path: None,
        is_fd_owner: false,
        is_standard_input,
        _this_monitor: Monitor::new(),
        close_lock: Monitor::new(),
        closed: AtomicBool::new(false),
        tracker: IoTracker::default(),
        channel: AtomicPtr::new(std::ptr::null_mut()),
        #[cfg(not(native_framework_libcore))]
        channel_operations: UnsafeCell::new(MaybeUninit::uninit()),
        guard: guard::CloseGuard::get(),
    })
}
/// # Safety
/// stream is a borrowed live reference. Creates one additional owned reference.
#[no_mangle]
pub unsafe extern "C" fn native_file_input_stream_retain(stream: *const c_void) {
    Arc::increment_strong_count(stream.cast::<Stream>());
}
/// # Safety
/// stream is one owned reference. Last release finalizes this resource owner and then its cache.
#[no_mangle]
pub unsafe extern "C" fn native_file_input_stream_release(stream: *const c_void) {
    drop(Arc::from_raw(stream.cast::<Stream>()));
}
/// # Safety
/// stream is borrowed live storage, including a FileChannel callback during stream destruction.
#[no_mangle]
pub unsafe extern "C" fn native_file_input_stream_close(stream: *const c_void) -> Failure {
    (*stream.cast::<Stream>()).close()
}
/// # Safety
/// stream is borrowed live storage; returned descriptor is borrowed, not an owned reference.
#[no_mangle]
pub unsafe extern "C" fn native_file_input_stream_descriptor(
    stream: *const c_void,
) -> *const c_void {
    (*stream.cast::<Stream>()).raw_descriptor()
}
/// # Safety
/// stream remains borrowed live; bytes is null or writable for length (<=i32::MAX).
/// Read does not take the stream/channel monitor or close-lock. Original policy failures
/// transfer their producer payload; the shared descriptor remains live through callbacks.
#[no_mangle]
pub unsafe extern "C" fn native_file_input_stream_read(
    stream: *const c_void,
    bytes: *mut u8,
    length: usize,
    offset: i32,
    count: i32,
) -> ReadResult {
    read_region(&*stream.cast::<Stream>(), bytes, length, offset, count)
}

unsafe fn read_region(stream: &Stream, bytes: *mut u8, length: usize, offset: i32, count: i32)
    -> ReadResult {
    if let Some(result) = read_prefix(stream, count) { return result; }
    #[cfg(native_framework_libcore)]
    { io::read_region(stream.raw_descriptor(), bytes, length, offset, count) }
    #[cfg(not(native_framework_libcore))]
    { input::native_io_bridge_read(stream.raw_descriptor(), bytes, length, offset, count) }
}
fn read_prefix(stream: &Stream, count: i32) -> Option<ReadResult> {
    if stream.closed.load(Ordering::SeqCst) && count > 0 {
        return Some(ReadResult::plain(6, 0));
    }
    let failure = stream.tracker.track_read(count);
    if !failure.payload.is_null() {
        return Some(ReadResult {
            kind: 3,
            count: 0,
            errno: 0,
            failure,
        });
    }
    None
}
/// FileInputStream.read(): allocate its original byte[1], then invoke this
/// receiver's actual virtual ranged read, including its != -1 zero-read quirk.
/// # Safety
/// The actual receiver's Native read/mapping conditions hold through the call.
#[cfg(target_os="android")]
pub unsafe fn read_single_byte_with(read:impl FnOnce(&crate::native_byte_array_storage::ByteArray)
    ->Result<i32,native_handler_runtime::CallbackFailure>)
    ->Result<i32,native_handler_runtime::CallbackFailure>{
    native_core_libart::native_streams::read_single_byte(read)
}
/// Actual FileInputStream.read(byte[],off,len), retaining the same array through
/// policy and reading its live storage only after the original policy returns.
/// # Safety
/// stream is the same retained FileInputStream handle, not another owner.
#[cfg(target_os = "android")]
pub unsafe fn read_array(stream:*const c_void,bytes:Option<&crate::native_byte_array_storage::ByteArray>,
    offset:i32,count:i32)->Result<i32,native_handler_runtime::CallbackFailure>{
    let stream=&*stream.cast::<Stream>();
    if let Some(result)=read_prefix(stream,count){
        if result.kind==6{return Err(native_throwable_sdk::io_message(Some(
            &"Stream Closed".encode_utf16().collect::<Vec<_>>()))) }
        let error=Error::Read(result);
        return Err(match error.into_uncaught(){Ok(original)=>native_handler_runtime::CallbackFailure::from_uncaught(original),
            Err(original)=>native_handler_runtime::CallbackFailure::new(original)});
    }
    native_core_libart::native_io_utils::read_array(stream.raw_descriptor(),bytes,offset,count)
}
/// # Safety
/// stream is borrowed live. Preserve the Java closed gate, native fd==-1 gate and original
/// ioctl behavior; no close lock, IoTracker or disk policy is introduced.
#[no_mangle]
pub unsafe extern "C" fn native_file_input_stream_available(stream: *const c_void) -> ReadResult {
    available(&*stream.cast::<Stream>())
}

fn available(stream: &Stream) -> ReadResult {
    if stream.closed.load(Ordering::SeqCst) {
        return ReadResult::plain(6, 0);
    }
    let descriptor = stream.descriptor_number();
    if descriptor == -1 {
        return ReadResult::plain(6, 0);
    }
    let mut count = 0;
    match unsafe { native_file_input_stream_available_fd(descriptor, &mut count) } {
        0 => ReadResult::value(count.min(i32::MAX as i64) as i32),
        errno => ReadResult::plain(7, errno),
    }
}
/// Original FileInputStream.skip: the Java closed gate and onReadFromDisk precede skip0.
/// skip0 queries SEEK_CUR(0) before SEEK_CUR(count); only the first ESPIPE requests the
/// InputStream.read/discard fallback. No stream/channel monitor or close lock spans the seek.
/// # Safety
/// stream is a borrowed live FileInputStream; its FileDescriptor owner remains retained.
#[no_mangle]
pub unsafe extern "C" fn native_file_input_stream_skip(
    stream: *const c_void,
    count: i64,
) -> SkipResult {
    skip(&*stream.cast::<Stream>(), count)
}

fn skip(stream: &Stream, count: i64) -> SkipResult {
    if stream.closed.load(Ordering::SeqCst) {
        return SkipResult::plain(2, 0, 0);
    }
    let policy = thread_operation(Operation::Read);
    if !policy.payload.is_null() {
        return SkipResult {
            count: 0,
            kind: 3,
            errno: 0,
            policy,
        };
    }
    let descriptor = stream.descriptor_number();
    if descriptor == -1 {
        return SkipResult::plain(2, 0, 0);
    }
    // This tree's JVM_Lseek delegates directly to lseek64 on Android/Linux and lseek on
    // macOS; it does not retry EINTR or add an exception policy around either call.
    #[cfg(target_os = "macos")]
    unsafe fn seek(descriptor: i32, offset: i64) -> i64 {
        libc::lseek(descriptor, offset, libc::SEEK_CUR)
    }
    #[cfg(not(target_os = "macos"))]
    unsafe fn seek(descriptor: i32, offset: i64) -> i64 {
        libc::lseek64(descriptor, offset, libc::SEEK_CUR)
    }
    let current = unsafe { seek(descriptor, 0) };
    if current == -1 {
        let error = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
        return SkipResult::plain(if error == libc::ESPIPE { 1 } else { 4 }, 0, error);
    }
    let end = unsafe { seek(descriptor, count) };
    if end == -1 {
        let error = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
        return SkipResult::plain(4, 0, error);
    }
    SkipResult::plain(0, end.wrapping_sub(current), 0)
}


#[cfg(native_framework_libcore)]
#[path = "sdk_records.rs"]
pub(crate) mod sdk;
#[cfg(not(native_framework_libcore))]
use native_file_input_stream_sdk as sdk;
use native_file_path_client::{FailureReference as SdkFailure, FileReference as SdkFile};
fn sdk_success() -> SdkFailure {
    SdkFailure {
        data: std::ptr::null_mut(),
        release: None,
        description: sdk_description,
        readout: native_throwable_print_abi::BorrowedException::UNAVAILABLE,
        status: 0,
        runtime_exception: 0,
        errno: 0,
    }
}
// API: C:java.io.FileInputStream#<init>(java.io.File)
unsafe extern "C" fn sdk_release_error(data: *mut c_void) {
    drop(Box::from_raw(data.cast::<Error>()));
}
// API: M:java.lang.Throwable#getMessage()
unsafe extern "C" fn sdk_description(
    data: *const c_void,
) -> native_throwable_text_abi::Description {
    if data.is_null() {
        native_throwable_text_abi::Description::failed(1)
    } else {
        (*data.cast::<Error>()).description()
    }
}
fn sdk_error(error: Error) -> SdkFailure {
    let is_oom = error.is_allocation();
    let runtime = error.is_runtime_exception();
    let status = if is_oom {
        3
    } else if error.is_io() {
        4
    } else if runtime {
        2
    } else {
        1
    };
    let readout = error
        .exception_readout()
        .unwrap_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE);
    SdkFailure {
        data: Box::into_raw(Box::new(error)).cast(),
        release: Some(sdk_release_error),
        description: sdk_description,
        readout,
        status,
        runtime_exception: u8::from(runtime),
        errno: 0,
    }
}
// API: M:java.io.InputStream#read(byte[],int,int), M:java.io.InputStream#close()
unsafe extern "C" fn sdk_into_uncaught(data: *mut c_void) -> native_thread_abi::UncaughtFailure {
    let original = *Box::from_raw(data.cast::<Error>());
    original.into_uncaught().expect("original FileInputStream error readout")
}
fn sdk_stream_error(error: Error) -> native_file_path_client::StreamFailureReference {
    let into_uncaught = error.exception_readout().is_some().then_some(sdk_into_uncaught as _);
    native_file_path_client::StreamFailureReference { failure: sdk_error(error), into_uncaught }
}
fn sdk_stream_success() -> native_file_path_client::StreamFailureReference {
    native_file_path_client::StreamFailureReference { failure: sdk_success(), into_uncaught: None }
}
// API: C:java.io.FileInputStream#<init>(java.io.File)
unsafe extern "C" fn sdk_retain(data: *const c_void) { native_file_input_stream_retain(data); }
// API: C:java.io.FileInputStream#<init>(java.io.File)
unsafe extern "C" fn sdk_release(data: *const c_void) { native_file_input_stream_release(data); }

// API: M:java.io.InputStream#read(byte[],int,int)
unsafe extern "C" fn sdk_read(
    data: *const c_void,
    bytes: *mut u8,
    length: usize,
    count: i32,
) -> sdk::ReadResult {
    sdk_count(native_file_input_stream_read(data, bytes, length, 0, count))
}
fn sdk_count(result: ReadResult) -> sdk::ReadResult {
    if result.kind == 0 {
        sdk::ReadResult {
            count: result.count,
            error: sdk_stream_success(),
        }
    } else {
        sdk::ReadResult {
            count: 0,
            error: sdk_stream_error(Error::Read(result)),
        }
    }
}
// API: M:java.io.InputStream#available()
unsafe extern "C" fn sdk_available(data: *const c_void) -> sdk::ReadResult {
    sdk_count(native_file_input_stream_available(data))
}
// API: M:java.io.InputStream#close()
unsafe extern "C" fn sdk_close(data: *const c_void) -> native_file_path_client::StreamFailureReference {
    let result = native_file_input_stream_close(data);
    if result.payload.is_null() { sdk_stream_success() } else { sdk_stream_error(Error::Close(result)) }
}
static SDK_OPERATIONS: sdk::Operations = sdk::Operations {
    read: sdk_read,
    available: sdk_available,
    close: sdk_close,
    descriptor: native_file_input_stream_descriptor,
};

/// Original FileInputStream(File) on the same retained File path.
/// # Safety
/// source is null or a live original File API reference. Null is handled, never a Safety escape.
// API: C:java.io.FileInputStream#<init>(java.io.File)
#[no_mangle]
pub unsafe extern "C" fn native_file_input_stream_sdk_new(source: *const SdkFile) -> sdk::ConstructorResult {
    let result = open_file_reference(source);
    if result.code == 0 {
        sdk::ConstructorResult {
            stream: describe_sdk_stream(result.stream),
            error: sdk_success(),
        }
    } else {
        sdk::ConstructorResult {
            stream: describe_sdk_stream(std::ptr::null()),
            error: sdk_error(Error::Open(result)),
        }
    }
}
fn describe_sdk_stream(data: *const c_void) -> sdk::Reference {
    sdk::Reference { data, retain: sdk_retain, release: sdk_release, operations: &SDK_OPERATIONS }
}
/// Transfers this original FileInputStream through an SDK result, with its own operations.
#[cfg(native_framework_libcore)]
pub(crate) fn into_sdk_reference(stream: FileInputStream) -> sdk::Reference {
    describe_sdk_stream(stream.into_owned_handle())
}
unsafe fn open_file_reference(source: *const SdkFile) -> OpenResult {
    let path = if source.is_null() || (*source).data.is_null() {
        native_file_path_client::Text {
            units: std::ptr::null(),
            length: 0,
        }
    } else {
        ((*(*source).operations).path)((*source).data)
    };
    native_file_input_stream_open(path.units, path.length)
}
