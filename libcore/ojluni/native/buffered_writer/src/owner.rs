/*
 * Copyright (c) 1996, 2016, Oracle and/or its affiliates. All rights reserved.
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

//! BufferedWriter's selected String path and try-with-resources close.
//! The original OutputStreamWriter monitor is shared with StreamEncoder, not replicated.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_buffered_writer;

use native_stream_encoder_abi::{CloseResult, StreamResult, WriteResult};
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_stream_encoder::StreamEncoder;
#[cfg(native_framework_libcore)]
use native_monitor_client::Guard;
#[cfg(not(native_framework_libcore))]
use native_stream_encoder_abi as encoder;
#[cfg(not(native_framework_libcore))]
use std::ffi::c_void;
use std::{cell::{Cell, UnsafeCell}, sync::Arc};
struct Buffer(UnsafeCell<Box<[u16]>>);
// Private array references are accessed only under the original writer monitor;
// a clone pins storage across callbacks but grants no independent unsynchronized access.
unsafe impl Send for Buffer {}
unsafe impl Sync for Buffer {}
pub(crate) struct BufferedWriter {
    #[cfg(native_framework_libcore)]
    encoder: Arc<StreamEncoder>,
    #[cfg(not(native_framework_libcore))]
    encoder: *const c_void,
    open: Cell<bool>,
    next: Cell<i32>,
    buffer: UnsafeCell<Option<Arc<Buffer>>>,
}
unsafe impl Send for BufferedWriter {}
unsafe impl Sync for BufferedWriter {}
#[cfg(not(native_framework_libcore))]
struct Guard(*mut c_void);
#[cfg(not(native_framework_libcore))]
impl Drop for Guard { fn drop(&mut self) { unsafe { encoder::native_stream_encoder_exit(self.0); } } }
#[cfg(not(native_framework_libcore))]
impl Drop for BufferedWriter { fn drop(&mut self) { unsafe {
    encoder::native_stream_encoder_release(self.encoder);
} } }
impl BufferedWriter {
    #[cfg(native_framework_libcore)]
    pub(crate) fn new(encoder: Arc<StreamEncoder>) -> Self {
        Self { encoder, open: Cell::new(true), next: Cell::new(0),
            buffer: UnsafeCell::new(Some(Arc::new(Buffer(UnsafeCell::new(
                vec![0; 8192].into_boxed_slice()))))) }
    }

    #[cfg(native_framework_libcore)]
    fn lock(&self) -> Guard<'_> { self.encoder.enter() }

    #[cfg(not(native_framework_libcore))]
    unsafe fn lock(&self) -> Guard { Guard(encoder::native_stream_encoder_enter(self.encoder)) }
    fn ensure_open(&self) -> StreamResult {
        StreamResult::output(WriteResult::plain(if self.open.get() { 0 } else { 6 }, 0))
    }
    unsafe fn buffer(&self) -> Option<Arc<Buffer>> {
        // Short metadata borrow only; the cloned array reference survives recursive close.
        (*self.buffer.get()).as_ref().cloned()
    }
    pub(crate) unsafe fn flush_buffer(&self) -> StreamResult {
        let _lock = self.lock();
        let r = self.ensure_open();
        if r.kind != 0 { return r; }
        if self.next.get() == 0 { return StreamResult::success(); }
        let buffer = self.buffer().expect("open BufferedWriter buffer");
        let input = (*buffer.0.get()).as_ptr();
        #[cfg(native_framework_libcore)]
        let r = self.encoder.write_raw(input, 8192, 0, self.next.get());
        #[cfg(not(native_framework_libcore))]
        let r = encoder::native_stream_encoder_write(self.encoder, input, 8192, 0, self.next.get());
        if r.kind != 0 { return r; }
        self.next.set(0);
        r
    }
    pub(crate) unsafe fn write_int(&self, value: i32) -> IntWriteResult {
        let _lock = self.lock();
        let result = self.ensure_open();
        if result.kind != 0 { return IntWriteResult::Stream(result); }
        if self.next.get() >= 8192 {
            let result = self.flush_buffer();
            if result.kind != 0 { return IntWriteResult::Stream(result); }
        }
        // cb is evaluated before nextChar++; the increment precedes the actual
        // array-store null check, including a recursive close during flushBuffer.
        let buffer = self.buffer();
        let index = self.next.get();
        self.next.set(index.wrapping_add(1));
        let Some(buffer) = buffer else { return IntWriteResult::NullArrayStore; };
        // No callback can change nextChar between the preceding bounded check
        // (or completed flushBuffer) and this primitive store.
        (&mut *buffer.0.get())[index as usize] = value as u16;
        IntWriteResult::Stream(StreamResult::success())
    }
    pub(crate) unsafe fn write_string(&self, units: *const u16, length: i32) -> StreamResult {
        let _lock = self.lock();
        let r = self.ensure_open();
        if r.kind != 0 { return r; }
        let mut position = 0;
        while position < length {
            let count = (8192 - self.next.get()).min(length - position);
            let buffer = match self.buffer() {
                Some(buffer) => buffer,
                // A recursive close may have nulled cb during the previous flush.
                // Original String.getChars then sees null, not a new ensureOpen gate.
                None => return StreamResult::output(WriteResult::plain(4, 0)),
            };
            std::ptr::copy_nonoverlapping(units.add(position as usize),
                (*buffer.0.get()).as_mut_ptr().add(self.next.get() as usize), count as usize);
            position += count;
            self.next.set(self.next.get() + count);
            if self.next.get() >= 8192 {
                let r = self.flush_buffer();
                if r.kind != 0 { return r; }
            }
        }
        StreamResult::success()
    }
    pub(crate) unsafe fn close(&self) -> CloseResult {
        let _lock = self.lock();
        if !self.open.get() {
            return CloseResult { primary: StreamResult::success(), suppressed: StreamResult::success() };
        }
        let primary = self.flush_buffer();
        #[cfg(native_framework_libcore)]
        let close = self.encoder.close();
        #[cfg(not(native_framework_libcore))]
        let close = encoder::native_stream_encoder_close(self.encoder);
        // Original finally executes after both flush and close, including failures.
        self.open.set(false);
        drop((*self.buffer.get()).take());
        if primary.kind != 0 {
            CloseResult { primary, suppressed: close }
        } else {
            CloseResult { primary: close, suppressed: StreamResult::success() }
        }
    }
    pub(crate) unsafe fn flush(&self) -> StreamResult {
        let _lock = self.lock();
        let result = self.flush_buffer();
        if result.kind != 0 { return result; }
        #[cfg(native_framework_libcore)]
        return self.encoder.flush();
        #[cfg(not(native_framework_libcore))]
        encoder::native_stream_encoder_flush(self.encoder)
    }
}
/// # Safety
/// encoder is a live borrowed OutputStreamWriter's shared encoder.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_buffered_writer_create(encoder: *const c_void) -> *const c_void {
    encoder::native_stream_encoder_retain(encoder);
    Arc::into_raw(Arc::new(BufferedWriter { encoder, open: Cell::new(true), next: Cell::new(0),
        buffer: UnsafeCell::new(Some(Arc::new(Buffer(UnsafeCell::new(
            vec![0; 8192].into_boxed_slice()))))) })).cast()
}
/// # Safety
/// writer is live borrowed storage.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_buffered_writer_retain(writer: *const c_void) {
    Arc::increment_strong_count(writer.cast::<BufferedWriter>());
}
/// # Safety
/// Consumes one owned writer reference; in-flight operations keep an independent reference.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_buffered_writer_release(writer: *const c_void) {
    drop(Arc::from_raw(writer.cast::<BufferedWriter>()));
}
/// # Safety
/// writer is live and units is a non-null immutable original String of length>=0 units.
/// The selected String path cannot alias this writer's private mutable char buffer.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_buffered_writer_write_string(writer: *const c_void,
    units: *const u16, length: i32) -> StreamResult {
    (*writer.cast::<BufferedWriter>()).write_string(units, length)
}
/// # Safety
/// writer remains live, including through all sink callbacks.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_buffered_writer_flush_buffer(writer: *const c_void) -> StreamResult {
    (*writer.cast::<BufferedWriter>()).flush_buffer()
}
/// Actual write(int) outcome; only the null-array store needs a Runtime
/// exception rather than the existing stream's checked I/O completion.
#[must_use]
pub enum IntWriteResult {
    /// Same owned stream completion/payload, consumed by the original caller.
    Stream(StreamResult),
    /// Original cb[nextChar++] store after recursive close; nextChar is committed.
    NullArrayStore,
}
/// Original BufferedWriter.write(int), on its same buffer and encoder monitor.
/// # Safety
/// writer is the live original owner, pinned through all recursive sink calls.
#[cfg(not(native_framework_libcore))]
pub unsafe fn write_int(writer: *const c_void, value: i32) -> IntWriteResult {
    (*writer.cast::<BufferedWriter>()).write_int(value)
}
/// # Safety
/// Same live BufferedWriter/OutputStreamWriter and output through callbacks.
#[cfg(not(native_framework_libcore))]
pub unsafe fn flush(writer: *const c_void) -> StreamResult {
    (*writer.cast::<BufferedWriter>()).flush()
}
/// # Safety
/// writer and the encoder's borrowed output parent remain live through recursive callbacks.
/// Caller consumes both returned error payloads, keeping the primary/suppressed relationship.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_buffered_writer_close(writer: *const c_void) -> CloseResult {
    (*writer.cast::<BufferedWriter>()).close()
}
