/*
 * Copyright (C) 2014 The Android Open Source Project
 * Copyright (c) 2000, 2013, Oracle and/or its affiliates. All rights reserved.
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

//! Original readonly FileChannelImpl size/close and concrete object reachability.
//! Descriptor/Thread/CloseGuard state is in its original shared owner; each channel has its
//! original positionLock, operation set, close state and parent. No file-lock acquisition or
//! unrelated read/write/transfer branch is introduced for ICUBinary's mapping path.
#![allow(missing_docs)]


#[cfg(native_core_oj_image)]
use crate::native_core_oj as core_oj_root;
#[cfg(not(native_core_oj_image))]
use crate as core_oj_root;
#[cfg(native_core_oj_image)]
use core_oj_root::native_core_libart;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_core_oj::native_core_libart;
#[cfg(not(native_core_oj_image))]
extern crate self as native_file_channel;

use native_core_libart::native_close_guard as guard;
use crate::native_file_channel_abi::{Failure, SizeResult};
#[cfg(not(native_framework_libcore))]
use crate::native_file_channel_abi::Parent;
#[cfg(native_framework_libcore)]
use crate::{
    native_core_oj::native_file_input_stream::{native_file_input_stream_close_exception_readout, Stream},
    native_file_descriptor::FileDescriptor,
};
use crate::native_file_channel_threads::{
    file_dispatcher, Channel, CloseFailure, EndError, NativeThreadSet,
};
#[cfg(not(native_framework_libcore))]
use native_file_descriptor_abi as fd;
use native_monitor_client::Monitor;
use std::{ffi::c_void, sync::Arc};
#[cfg(not(native_framework_libcore))]
mod error_text;
mod exceptions;
mod mapping;
#[cfg(target_os = "android")]
mod typed;
#[cfg(target_os = "android")]
pub use typed::{close_failure_readout, ChannelError, FileChannel};

struct IoError {
    message: Vec<u8>,
    // IOException("Map failed", original mmap OOME): keep the distinct native cause rather
    // than appending it to getMessage/toString. Cause traversal is not used by ICUBinary.
    #[allow(dead_code)]
    mmap_oom_errno: Option<i32>,
    // Host retains its existing legacy result; only the reached device reader projects this root.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    exception: exceptions::Exception,
}
extern "C" {
    fn strerror(error: i32) -> *const std::ffi::c_char;
}
unsafe extern "C" fn destroy(error: *mut c_void) { drop(Box::from_raw(error.cast::<IoError>())); }
unsafe extern "C" fn describe(
    error: *const c_void,
    context: *mut c_void,
    text: native_thread_abi::Text,
) {
    let error = &*error.cast::<IoError>();
    text(context, error.message.as_ptr(), error.message.len());
}
fn owned_io_error(error: IoError) -> Failure {
    Failure {
        payload: Box::into_raw(Box::new(error)).cast(),
        destroy: Some(destroy),
        describe: Some(describe),
    }
}
fn io_failure(default_detail: &'static str, errno: i32) -> Failure {
    // JNU_ThrowIOExceptionWithLastError uses JVM_GetLastErrorString's 256-byte buffer.
    // Reuse the platform's error strings, copying NOW before finally/other callbacks run.
    // Do not prepend the operation or append Rust's "(os error N)". Even errno=0 has a
    // nonempty platform message; defaultDetail is only the empty/unavailable fallback.
    let pointer = unsafe { strerror(errno) };
    let bytes = if pointer.is_null() {
        &[][..]
    } else {
        unsafe { std::ffi::CStr::from_ptr(pointer).to_bytes() }
    };
    let message = if bytes.is_empty() {
        default_detail.as_bytes().to_vec()
    } else {
        bytes[..bytes.len().min(255)].to_vec()
    };
    let exception = exceptions::Exception::new(
        "java.io.IOException",
        Some(std::str::from_utf8(&message).expect("platform strerror UTF-8")),
        None,
        false,
    );
    owned_io_error(IoError {
        message,
        mmap_oom_errno: None,
        exception,
    })
}
fn mapping_oom_failure(errno: i32) -> Failure {
    let cause =
        exceptions::Exception::new("java.lang.OutOfMemoryError", Some("Map failed"), None, true);
    let exception = exceptions::Exception::new(
        "java.io.IOException",
        Some("Map failed"),
        Some(cause),
        false,
    );
    owned_io_error(IoError {
        message: b"Map failed".to_vec(),
        mmap_oom_errno: Some(errno),
        exception,
    })
}
fn discard(failure: Failure) {
    if !failure.payload.is_null() { unsafe { failure.destroy.expect("failure owner")(failure.payload); } }
}

struct Owner {
    #[cfg(native_framework_libcore)]
    fd: FileDescriptor,
    #[cfg(not(native_framework_libcore))]
    fd: *const c_void,
    #[cfg(native_framework_libcore)]
    parent: *const Stream,
    #[cfg(not(native_framework_libcore))]
    parent: Parent,
    threads: NativeThreadSet,
    guard: guard::CloseGuard,
}
// The parent remains valid through the stream's cache lifetime or any external reference.
// The channel cache's close is also permitted during the parent's own destructor.
// External channel and operation leases hold an independent original parent reference.
unsafe impl Send for Owner {}
unsafe impl Sync for Owner {}
impl Owner {
    fn descriptor_number(&self) -> i32 {
        #[cfg(native_framework_libcore)]
        { self.fd.get_int() }
        #[cfg(not(native_framework_libcore))]
        { unsafe { fd::native_file_descriptor_get(self.fd) } }
    }

    fn close(&self) -> Result<(), CloseFailure> {
        unsafe {
            self.guard.close();
            if let Err(errno) = self.threads.signal_and_wait() {
                return Err(CloseFailure::from_raw(
                    io_failure("Thread signal failed", errno),
                    true,
                ));
            }
            #[cfg(native_framework_libcore)]
            let failure = (*self.parent).close();
            #[cfg(not(native_framework_libcore))]
            let failure = (self.parent.close)(self.parent.object);
            if failure.payload.is_null() {
                Ok(())
            } else {
                #[cfg(native_framework_libcore)]
                let original_readout = native_file_input_stream_close_exception_readout(&failure);
                #[cfg(not(native_framework_libcore))]
                let original_readout = (self.parent.close_readout)(&failure);
                let readout = original_readout
                    .cast::<native_throwable_print_abi::BorrowedException>()
                    .as_ref()
                    .copied()
                    .unwrap_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE);
                Err(CloseFailure::from_raw(
                    exceptions::forward(failure, readout),
                    true,
                ))
            }
        }
    }
}
#[cfg(not(native_framework_libcore))]
impl Drop for Owner {
    fn drop(&mut self) { unsafe {
        fd::native_file_descriptor_release_reference(self.fd);
    } }
}
struct Core {
    owner: Arc<Owner>,
    channel: Arc<Channel>,
    position_lock: Monitor,
}
impl Drop for Core {
    fn drop(&mut self) { unsafe {
        // The stream still exists while dropping its cache. This corresponds to the original
        // FileChannel finalization warning followed by close; guard release alone does neither.
        let failure = self.owner.guard.warn_if_open().err()
            .map_or_else(guard::Failure::success, guard::ReportFailure::into_abi);
        if !failure.payload.is_null() {
            report_finalizer_failure(failure);
            return;
        }
        if let Err(error) = self.channel.close() { report_close_failure(error.into_raw()); }
    } }
}
extern "C" {
    fn __android_log_write(priority: i32, tag: *const std::ffi::c_char, message: *const std::ffi::c_char) -> i32;
}
unsafe extern "C" fn append_text(context: *mut c_void, text: *const u8, length: usize) {
    (*context.cast::<Vec<u8>>()).extend_from_slice(std::slice::from_raw_parts(text, length));
}
unsafe fn report_close_failure(failure: Failure) {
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
    discard(failure);
}
unsafe fn report_finalizer_failure(failure: guard::Failure) {
    // Java FinalizerDaemon's exception catch is folded here, without adding a VM finalizer
    // thread. The original resource finalizer does not continue after a reporting exception.
    let mut message = b"Uncaught exception thrown by finalizer: ".to_vec();
    if let Some(describe) = failure.describe {
        let length = describe(failure.payload, std::ptr::null_mut(), 0);
        let start = message.len(); message.resize(start + length, 0);
        describe(failure.payload, message.as_mut_ptr().add(start), length);
    }
    message.push(0);
    __android_log_write(6, b"System\0".as_ptr().cast(), message.as_ptr().cast());
    failure.destroy.expect("reporting failure owner")(failure.payload);
}

/// # Safety
/// fd and parent are live; the parent owns the returned cache until its destructor finishes.
/// Callbacks support cross-thread retention/release and close, with no unwinding across C.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_file_channel_create_cache(
    descriptor: *const c_void,
    parent: Parent,
    allocation_error: *mut i32,
) -> *const c_void {
    *allocation_error = 0;
    let close_guard = guard::CloseGuard::get();
    if fd::native_file_descriptor_get(descriptor) != -1 {
        if let Err(status) = close_guard.open_literal(guard::Closer::Close, None) {
            *allocation_error = status;
            return std::ptr::null();
        }
    }
    fd::native_file_descriptor_retain(descriptor);
    let owner = Arc::new(Owner {
        fd: descriptor,
        parent,
        threads: NativeThreadSet::new(),
        guard: close_guard,
    });
    make_cache(owner)
}

/// Creates the one cache reference. The cache is released in Stream::drop while
/// the parent's original fields are still live. External loans keep both owners.
#[cfg(native_framework_libcore)]
pub(crate) unsafe fn create_cache(
    descriptor: &FileDescriptor, parent: *const Stream,
) -> Result<*const c_void, i32> {
    let guard = guard::CloseGuard::get();
    if descriptor.get_int() != -1 {
        guard.open_literal(guard::Closer::Close, None)?;
    }
    Ok(make_cache(Arc::new(Owner {
        fd: descriptor.clone(),
        parent,
        threads: NativeThreadSet::new(),
        guard,
    })))
}

fn make_cache(owner: Arc<Owner>) -> *const c_void {
    let close_owner = owner.clone();
    let channel = Channel::new(move || close_owner.close());
    Arc::into_raw(Arc::new(Core {
        owner,
        channel,
        position_lock: Monitor::new(),
    }))
    .cast()
}
/// # Safety
/// Exactly one cache reference is released, inside the owning stream's destruction. It is
/// never removed on close, matching FileInputStream's permanent unique channel cache.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_file_channel_release_cache(channel: *const c_void) {
    release_cache(channel);
}
pub(crate) unsafe fn release_cache(channel: *const c_void) {
    drop(Arc::from_raw(channel.cast::<Core>()));
}
/// # Safety
/// A cache or external reference is borrowed for this acquisition. The returned reference has
/// the SAME pointer identity; it additionally pins the original parent, without a strong cycle.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_file_channel_acquire(channel: *const c_void) {
    acquire(channel);
}
pub(crate) unsafe fn acquire(channel: *const c_void) {
    let core = &*channel.cast::<Core>();
    #[cfg(native_framework_libcore)]
    Arc::increment_strong_count(core.owner.parent);
    #[cfg(not(native_framework_libcore))]
    (core.owner.parent.retain)(core.owner.parent.object);
    Arc::increment_strong_count(channel.cast::<Core>());
}
/// # Safety
/// channel is one owned external reference. Release the core BEFORE the parent: a last parent
/// release may finalize the stream and its cache, whose close callback still needs the stream.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_file_channel_release(channel: *const c_void) {
    release(channel);
}
unsafe fn release(channel: *const c_void) {
    let parent = (&*channel.cast::<Core>()).owner.parent;
    drop(Arc::from_raw(channel.cast::<Core>()));
    #[cfg(native_framework_libcore)]
    Arc::decrement_strong_count(parent);
    #[cfg(not(native_framework_libcore))]
    (parent.release)(parent.object);
}
struct OperationReference(*const c_void);
unsafe impl Send for OperationReference {}
unsafe impl Sync for OperationReference {}
impl Drop for OperationReference {
    fn drop(&mut self) {
        unsafe {
            release(self.0);
        }
    }
}
/// # Safety
/// channel is borrowed from a live stream cache or external reference. Failure transfers to caller.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_file_channel_close(channel: *const c_void) -> Failure {
    close_cache(channel)
}
pub(crate) unsafe fn close_cache(channel: *const c_void) -> Failure {
    match (*channel.cast::<Core>()).channel.close() {
        Ok(()) => Failure::success(),
        Err(e) => e.into_raw(),
    }
}
/// # Safety
/// channel is a borrowed live reference.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_file_channel_is_open(channel: *const c_void) -> bool {
    (*channel.cast::<Core>()).channel.is_open()
}
fn result(code: i32, failure: Failure) -> SizeResult {
    let failure = if failure.payload.is_null() && matches!(code, 2..=4) {
        exceptions::closed(code)
    } else {
        failure
    };
    SizeResult {
        value: -1,
        code,
        failure,
    }
}
/// # Safety
/// channel is a borrowed external reference for the entire call. A non-null failure transfers
/// its original owner payload; it must be released even when the caller catches IOException.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_file_channel_size(channel: *const c_void) -> SizeResult {
    size(channel)
}

unsafe fn size(channel: *const c_void) -> SizeResult {
    let core = &*channel.cast::<Core>();
    if !core.channel.is_open() {
        return result(2, Failure::success());
    }
    let _position = core.position_lock.enter();
    let mut size = -1;
    let outcome = (|| -> Result<(), SizeResult> {
        acquire(channel);
        core.channel
            .begin_with_keep_alive(Some(Box::new(OperationReference(channel))))
            .map_err(|error| result(1, error.into_raw()))?;
        core.owner
            .threads
            .with_registration(|| {
                if !core.channel.is_open() {
                    return Ok(());
                }
                loop {
                    size = match file_dispatcher::size(core.owner.descriptor_number()) {
                        Ok(value) => value,
                        Err(file_dispatcher::SizeError::Io(errno)) => {
                            return Err(result(1, io_failure("Size failed", errno)))
                        }
                        Err(file_dispatcher::SizeError::Policy(policy)) => {
                            return Err(result(6, exceptions::policy(policy.into_raw())));
                        }
                    };
                    if size != -3 || !core.channel.is_open() {
                        return Ok(());
                    }
                }
            })
            .map_err(|_| result(5, Failure::success()))?
    })();
    // Registration has already been removed. Original end overrides a pending operation error.
    if let Err(error) = core.channel.end(size > -1) {
        if let Err(previous) = outcome {
            discard(previous.failure);
        }
        return result(
            match error {
                EndError::ClosedByInterrupt => 3,
                EndError::AsynchronousClose => 4,
            },
            Failure::success(),
        );
    }
    match outcome {
        Err(error) => error,
        Ok(()) => SizeResult {
            value: if size == -2 { 0 } else { size },
            code: 0,
            failure: Failure::success(),
        },
    }
}
