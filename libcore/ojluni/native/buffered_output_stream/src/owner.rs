/*
 * Copyright (c) 1994, 2019, Oracle and/or its affiliates. All rights reserved.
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

//! BufferedOutputStream's original buffer/monitor and inherited FilterOutputStream close gate.
//! Pathname/borrowed FileOutputStream inputs only, not an arbitrary sink facade.
#![allow(missing_docs)]
// File-stream Host carriers already use this shared provider; retain its native link.

#[cfg(not(native_core_oj_image))]
extern crate self as native_buffered_output_stream;

#[cfg(not(target_os = "android"))]
extern crate native_unix_file_system;

#[cfg(target_os="android")]
mod output;
#[cfg(native_framework_libcore)]
use crate::native_file_output_stream_abi;
#[cfg(target_os="android")]
pub use output::{OutputStream,ByteArray};
#[cfg(native_framework_libcore)]
mod abi;
#[cfg(native_framework_libcore)]
pub(crate) use abi::{CloseResult, Failure, WriteResult};
#[cfg(not(native_framework_libcore))]
use native_buffered_output_stream_abi::{WriteResult, CloseResult};
#[cfg(not(native_framework_libcore))]
use native_file_output_stream_abi as fos;
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_file_output_stream::FileOutputStream;
use native_monitor_client::Monitor;
use std::{cell::{Cell, UnsafeCell}, ffi::c_void,
    sync::{Arc, atomic::{AtomicBool, Ordering}}};
struct Stream {
    #[cfg(native_framework_libcore)]
    output: FileOutputStream,
    #[cfg(not(native_framework_libcore))]
    output: *const c_void,
    monitor: Monitor, close_lock: Monitor,
    closed: AtomicBool, bytes: UnsafeCell<Box<[u8]>>, capacity: i32, count: Cell<i32>,
}
unsafe impl Send for Stream {}
unsafe impl Sync for Stream {}
#[cfg(not(native_framework_libcore))]
impl Drop for Stream {
    fn drop(&mut self) { unsafe {
        // BufferedOutputStream has no finalizer. Releasing references does not flush it;
        // FileOutputStream remains responsible for its own finalization/descriptor contract.
        fos::native_file_output_stream_release(self.output);
    } }
}
impl Stream {
    unsafe fn new(output: *const c_void, size: i32) -> Arc<Self> {
        #[cfg(native_framework_libcore)]
        let output = FileOutputStream::from_borrowed_handle(output);
        #[cfg(not(native_framework_libcore))]
        fos::native_file_output_stream_retain(output);
        Self::with_output(output, size)
    }

    fn with_output(
        #[cfg(native_framework_libcore)] output: FileOutputStream,
        #[cfg(not(native_framework_libcore))] output: *const c_void,
        size: i32,
    ) -> Arc<Self> {
        Arc::new(Self { output, monitor: Monitor::new(), close_lock: Monitor::new(),
            closed: AtomicBool::new(false), bytes: UnsafeCell::new(vec![0; size as usize].into_boxed_slice()),
            capacity: size, count: Cell::new(0) })
    }

    unsafe fn write_output(&self, bytes: *const u8, length: usize, offset: i32, count: i32) -> WriteResult {
        #[cfg(native_framework_libcore)]
        { self.output.write_raw(bytes, length, offset, count) }
        #[cfg(not(native_framework_libcore))]
        { fos::native_file_output_stream_write(self.output, bytes, length, offset, count) }
    }

    fn close_output(&self) -> WriteResult {
        #[cfg(native_framework_libcore)]
        { self.output.close_raw() }
        #[cfg(not(native_framework_libcore))]
        { unsafe { fos::native_file_output_stream_close(self.output) } }
    }

    unsafe fn bytes(&self) -> *mut u8 { (*self.bytes.get()).as_mut_ptr() }
    unsafe fn flush_buffer(&self) -> WriteResult {
        if self.count.get() > 0 {
            let result = self.write_output(self.bytes(), self.capacity as usize, 0, self.count.get());
            if result.kind != 0 { return result; }
            // Reset only AFTER a successful write, including reentrant policy callbacks.
            self.count.set(0);
        }
        WriteResult::plain(0, 0)
    }
    unsafe fn write(&self, bytes: *const u8, length: usize,
        offset: i32, count: i32) -> WriteResult {
        let _lock = self.monitor.enter();
        if count >= self.capacity {
            let result = self.flush_buffer();
            if result.kind != 0 { return result; }
            // Original large-write path delegates argument checks to FOS AFTER flushing.
            return self.write_output(bytes, length, offset, count);
        }
        if count > self.capacity - self.count.get() {
            let result = self.flush_buffer();
            if result.kind != 0 { return result; }
        }
        // System.arraycopy checks follow the possible flush, not a universal entry gate.
        if bytes.is_null() { return WriteResult::plain(4, 0); }
        if offset < 0 || count < 0 ||
            offset.checked_add(count).map_or(true, |end| end as usize > length) ||
            self.count.get() < 0 || count > self.capacity - self.count.get() {
            return WriteResult::plain(5, 0);
        }
        std::ptr::copy(bytes.add(offset as usize),
            self.bytes().add(self.count.get() as usize), count as usize);
        self.count.set(self.count.get() + count);
        WriteResult::plain(0, 0)
    }
    unsafe fn write_byte(&self, byte: i32) -> WriteResult {
        let _lock = self.monitor.enter();
        if self.count.get() >= self.capacity {
            let result = self.flush_buffer();
            if result.kind != 0 { return result; }
        }
        self.bytes().add(self.count.get() as usize).write(byte as u8);
        self.count.set(self.count.get() + 1);
        WriteResult::plain(0, 0)
    }
    unsafe fn flush(&self) -> WriteResult {
        let _lock = self.monitor.enter();
        // The selected FOS inherits OutputStream.flush (no-op); no extra syscall/policy.
        self.flush_buffer()
    }
    unsafe fn close(&self) -> CloseResult {
        fn success() -> CloseResult { CloseResult {
            primary: WriteResult::plain(0, 0), suppressed: WriteResult::plain(0, 0) } }
        if self.closed.load(Ordering::SeqCst) { return success(); }
        {
            let _lock = self.close_lock.enter();
            if self.closed.load(Ordering::SeqCst) { return success(); }
            self.closed.store(true, Ordering::SeqCst);
        }
        // Original FilterOutputStream finally always closes FOS. For these actual producers,
        // a close IOException wins over flush failure; the latter must not be dropped.
        let flushed = self.flush();
        let closed = self.close_output();
        if closed.kind == 0 {
            CloseResult { primary: flushed, suppressed: closed }
        } else {
            CloseResult { primary: closed, suppressed: flushed }
        }
    }
}
/// # Safety
/// output is a borrowed live FOS reference, never an arbitrary OutputStream implementation.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_buffered_output_stream_create(output: *const c_void,
    size: i32) -> *const c_void {
    if size <= 0 { return std::ptr::null(); }
    Arc::into_raw(Stream::new(output, size)).cast()
}
/// # Safety
/// stream is borrowed live storage.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_buffered_output_stream_retain(stream: *const c_void) {
    Arc::increment_strong_count(stream.cast::<Stream>());
}
/// # Safety
/// Consumes one owned reference; in-flight operations keep a reference independently.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_buffered_output_stream_release(stream: *const c_void) {
    drop(Arc::from_raw(stream.cast::<Stream>()));
}
/// # Safety
/// stream remains live throughout; bytes is null or readable through length<=i32::MAX.
/// No immutable Rust borrow of mutable buffer storage spans a reentrant policy callback.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_buffered_output_stream_write(stream: *const c_void,
    bytes: *const u8, length: usize, offset: i32, count: i32) -> WriteResult {
    (*stream.cast::<Stream>()).write(bytes, length, offset, count)
}
/// # Safety
/// stream remains live throughout the operation and policy callbacks.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_buffered_output_stream_flush(stream: *const c_void) -> WriteResult {
    (*stream.cast::<Stream>()).flush()
}
/// # Safety
/// stream remains live throughout the operation and policy callbacks.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_buffered_output_stream_close(stream: *const c_void) -> CloseResult {
    (*stream.cast::<Stream>()).close()
}

#[cfg(native_framework_libcore)]
mod sdk;
#[cfg(not(native_framework_libcore))]
use native_buffered_output_stream_sdk as sdk;
use native_file_path_client::FailureReference as SdkFailure;
use native_file_output_stream_abi::Error as SdkOriginalError;
fn sdk_success() -> SdkFailure {
    SdkFailure { data: std::ptr::null_mut(), release: None, description: sdk_description,
        readout: native_throwable_print_abi::BorrowedException::UNAVAILABLE,
        status: 0, runtime_exception: 0, errno: 0 }
}

// API: M:java.io.OutputStream#write(byte[],int,int)
unsafe extern "C" fn sdk_release_error(data: *mut c_void) { drop(Box::from_raw(data.cast::<SdkOriginalError>())); }
// API: M:java.lang.Throwable#getMessage()
unsafe extern "C" fn sdk_description(data: *const c_void) -> native_throwable_text_abi::Description {
    if data.is_null() { native_throwable_text_abi::Description::failed(1) }
    else { (*data.cast::<SdkOriginalError>()).description() }
}
fn sdk_error(error: SdkOriginalError) -> SdkFailure {
    let oom = matches!(&error, SdkOriginalError::ArrayLength)
        || matches!(&error, SdkOriginalError::Open(error) if error.code == 3);
    let runtime = match &error {
        SdkOriginalError::Write(error) => matches!(error.kind, 4 | 5)
            || (error.kind == 3 && error.failure.runtime_exception == 1),
        _ => false,
    };
    let readout = error.exception_readout()
        .unwrap_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE);
    let io = error.is_io();
    SdkFailure { data: Box::into_raw(Box::new(error)).cast(), release: Some(sdk_release_error),
        description: sdk_description, readout, status: if oom { 3 } else if io { 4 } else if runtime { 2 } else { 1 },
        runtime_exception: u8::from(runtime), errno: 0 }
}
fn sdk_written(result: WriteResult) -> SdkFailure {
    if result.kind == 0 { sdk_success() } else { sdk_error(SdkOriginalError::Write(result)) }
}
// API: M:java.io.OutputStream#write(byte[],int,int)
unsafe extern "C" fn sdk_write(data: *const c_void, bytes: *const u8, length: usize, count: i32) -> SdkFailure {
    sdk_written((*data.cast::<Stream>()).write(bytes, length, 0, count))
}
// API: M:java.io.FilterOutputStream#write(int)
unsafe extern "C" fn sdk_write_byte(data: *const c_void, byte: i32) -> SdkFailure {
    sdk_written((*data.cast::<Stream>()).write_byte(byte))
}
// API: M:java.io.OutputStream#flush()
unsafe extern "C" fn sdk_flush(data: *const c_void) -> SdkFailure { sdk_written((*data.cast::<Stream>()).flush()) }
// API: M:java.io.OutputStream#close()
unsafe extern "C" fn sdk_close(data: *const c_void) -> sdk::CloseResult {
    let result = (*data.cast::<Stream>()).close();
    sdk::CloseResult { primary: sdk_written(result.primary), suppressed: sdk_written(result.suppressed) }
}
static SDK_OPERATIONS: sdk::Operations = sdk::Operations { write: sdk_write,
    write_byte: sdk_write_byte, flush: sdk_flush, close: sdk_close };

// API: C:java.io.BufferedOutputStream#<init>(java.io.OutputStream)
unsafe extern "C" fn sdk_retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<Stream>()); }
// API: C:java.io.BufferedOutputStream#<init>(java.io.OutputStream)
unsafe extern "C" fn sdk_release(data: *const c_void) { drop(Arc::from_raw(data.cast::<Stream>())); }
// API: C:java.io.BufferedOutputStream#<init>(java.io.OutputStream)
unsafe extern "C" fn sdk_release_nullable_diagnostic(data: *mut c_void) {
    drop(Box::from_raw(data.cast::<std::io::Error>()));
}
// API: C:java.io.BufferedOutputStream#<init>(java.io.OutputStream)
unsafe extern "C" fn sdk_nullable_description(_: *const c_void) -> native_throwable_text_abi::Description {
    // Native unsupported state is not an original NullPointerException or empty Throwable.
    native_throwable_text_abi::Description::failed(1)
}
/// Original default-sized BufferedOutputStream constructor over the actual selected output stream.
/// The current owner does not represent the legal null OutputStream; that uncovered input
/// returns an owned Native diagnostic, not a fabricated early NullPointerException.
/// # Safety
/// Non-null source is a live canonical unbuffered stream reference, borrowed for this call.
// API: C:java.io.BufferedOutputStream#<init>(java.io.OutputStream)
#[no_mangle]
pub unsafe extern "C" fn native_buffered_output_stream_sdk_new(
    source: *const FileOutputReference) -> sdk::ConstructorResult {
    let raw = if source.is_null() { std::ptr::null() } else { (*source).data };
    if raw.is_null() {
        let mut error = sdk_success();
        error.status = 1;
        error.data = Box::into_raw(Box::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "Native BufferedOutputStream nullable output owner is not implemented"))).cast();
        error.release = Some(sdk_release_nullable_diagnostic);
        error.description = sdk_nullable_description;
        return sdk::ConstructorResult { stream: sdk::Reference { data: std::ptr::null(),
            retain: sdk_retain, release: sdk_release, operations: &SDK_OPERATIONS }, error };
    }
    let stream = Arc::into_raw(Stream::new(raw, 8192)).cast();
    let error = sdk_success();
    sdk::ConstructorResult { stream: sdk::Reference { data: stream,
        retain: sdk_retain, release: sdk_release, operations: &SDK_OPERATIONS }, error }
}

#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_file_output_stream::sdk::Reference as FileOutputReference;
#[cfg(not(native_framework_libcore))]
use native_file_output_stream_sdk::Reference as FileOutputReference;

/// Original sized BufferedOutputStream constructor with the actual FileOutputStream.
#[cfg(native_framework_libcore)]
pub fn for_file(source: &FileOutputStream, size: i32)
    -> Result<BufferedOutputStream, native_handler_runtime::CallbackFailure> {
    if size <= 0 {
        return Err(native_throwable_sdk::illegal_argument_message(Some(
            &"Buffer size <= 0".encode_utf16().collect::<Vec<_>>() )));
    }
    Ok(BufferedOutputStream::from_file_sized(source, size))
}

#[cfg(native_framework_libcore)]
pub use sdk::CloseFailure;
#[cfg(not(native_framework_libcore))]
pub use sdk::BufferedOutputStream;

/// One owner allocation with the same monitor, byte buffer and close gate.
#[cfg(native_framework_libcore)]
#[derive(Clone)]
pub struct BufferedOutputStream(Arc<Stream>);

#[cfg(native_framework_libcore)]
impl BufferedOutputStream {
    /// Original default constructor on the owner's typed FileOutputStream.
    pub fn from_file(source: &FileOutputStream) -> Self {
        Self::from_file_sized(source, 8192)
    }

    pub(crate) fn from_file_sized(source: &FileOutputStream, size: i32) -> Self {
        Self(Stream::with_output(source.clone(), size))
    }

    /// Original internal Java array loan at the PrintStream boundary.
    pub(crate) unsafe fn write_raw(&self, bytes: *const u8, length: usize, offset: i32, count: i32) -> WriteResult {
        self.0.write(bytes, length, offset, count)
    }

    pub(crate) fn flush_raw(&self) -> WriteResult {
        // Stream owns the monitored buffer for this independent lease.
        unsafe { self.0.flush() }
    }

    pub(crate) fn close_raw(&self) -> CloseResult {
        unsafe { self.0.close() }
    }

    pub fn write(&self, bytes: &[u8]) -> Result<(), native_file_path_client::Failure> {
        let count = i32::try_from(bytes.len()).map_err(|_| native_file_path_client::Failure::array_length())?;
        typed_failure(unsafe { self.write_raw(bytes.as_ptr(), bytes.len(), 0, count) })
    }

    pub fn write_byte(&self, byte: u8) -> Result<(), native_file_path_client::Failure> {
        typed_failure(unsafe { self.0.write_byte(i32::from(byte)) })
    }

    pub fn flush(&self) -> Result<(), native_file_path_client::Failure> {
        typed_failure(self.flush_raw())
    }

    pub fn close(&self) -> Result<(), CloseFailure> {
        let result = self.close_raw();
        let suppressed = typed_failure(result.suppressed).err();
        typed_failure(result.primary).map_err(|primary| CloseFailure { primary, suppressed })
    }
}

#[cfg(native_framework_libcore)]
fn typed_failure(result: WriteResult) -> Result<(), native_file_path_client::Failure> {
    if result.kind == 0 {
        Ok(())
    } else {
        // The owner creates the same retained policy/IOException payload as the SDK.
        Err(unsafe { native_file_path_client::Failure::from_owned(sdk_error(SdkOriginalError::Write(result))) })
    }
}

#[cfg(native_framework_libcore)]
impl std::io::Write for BufferedOutputStream {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let count = i32::try_from(bytes.len()).map_err(|_|
            std::io::Error::new(std::io::ErrorKind::OutOfMemory, "output array length"))?;
        SdkOriginalError::written(unsafe { self.write_raw(bytes.as_ptr(), bytes.len(), 0, count) })
            .map(|()| bytes.len()).map_err(SdkOriginalError::into_io)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        SdkOriginalError::written(self.flush_raw()).map_err(SdkOriginalError::into_io)
    }
}
