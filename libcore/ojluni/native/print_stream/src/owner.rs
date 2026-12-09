/*
 * Copyright (C) 2014 The Android Open Source Project
 * Copyright (c) 1996, 2021, Oracle and/or its affiliates. All rights reserved.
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

//! Ordinary PrintStream: this monitor, lazy textOut/charOut, original byte reentry and close.
//! LoggingPrintStream/System publication are separate original owners, not handled here.
#![allow(missing_docs)]

#[cfg(native_core_oj_image)]
use crate::native_core_oj as core_oj_root;
#[cfg(all(not(native_core_oj_image), native_core_print_stream))]
use crate as core_oj_root;
#[cfg(not(native_core_oj_image))]
extern crate self as native_print_stream;

mod dispatch;
#[cfg(any(native_core_print_stream, native_core_oj_image))]
mod receiver;
#[cfg(any(native_core_print_stream, native_core_oj_image))]
pub use receiver::{PrintStream, PrintStreamReceiver, SystemPrintStream};
#[cfg(any(native_core_print_stream, native_core_oj_image))]
pub use dispatch::native_print_stream_dispatch;
#[cfg(native_framework_libcore)]
use core_oj_root::native_buffered_output_stream as bos;
#[cfg(not(native_framework_libcore))]
use native_buffered_output_stream_abi as bos;
use native_monitor_client::Monitor;
use native_print_stream_abi::{CheckResult, PrintResult, StreamResult, WriteResult};
use native_thread_client::Thread;
use std::{
    cell::{Cell, UnsafeCell},
    ffi::{c_char, c_void},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
// Native calls stay within the original CoreOj artifact; Host/reference retain their
// original C providers. No owner implementation is copied into Framework or an APP.
#[cfg(all(not(native_framework_libcore), any(native_core_print_stream, native_core_oj_image)))]
use core_oj_root::native_buffered_output_stream as bos_calls;
#[cfg(not(any(native_framework_libcore, native_core_print_stream, native_core_oj_image)))]
use native_buffered_output_stream_abi as bos_calls;
#[cfg(native_framework_libcore)]
use crate::native_buffered_writer::BufferedWriter;
#[cfg(native_framework_libcore)]
use core_oj_root::native_stream_encoder::{EncoderOutput, StreamEncoder};
#[cfg(not(native_framework_libcore))]
use native_stream_encoder_abi::buffered_writer as bw_calls;
#[cfg(not(native_framework_libcore))]
use native_stream_encoder_abi::{self as se_calls, Output as EncoderOutput};

#[cfg(native_framework_libcore)]
use core_oj_root::native_file_output_stream::FileOutputStream;
#[cfg(all(not(native_framework_libcore), any(native_core_print_stream, native_core_oj_image)))]
use native_file_output_stream_client::FileOutputStream;

/// Actual original out field, either System's BufferedOutputStream or the supplied
/// FileOutputStream. Cloning pins the SAME receiver through synchronous callbacks.
/// - Buffered / original member / System output's original byte buffer / close or final drop.
/// - File / original member / direct PrintStream(File)'s output / close or final drop.
enum Output {
    #[cfg(native_framework_libcore)]
    Buffered(bos::BufferedOutputStream),
    #[cfg(not(native_framework_libcore))]
    Buffered(*const c_void),
    #[cfg(any(native_core_print_stream, native_core_oj_image))]
    File(FileOutputStream),
}
impl Clone for Output {
    fn clone(&self) -> Self {
        match self {
            #[cfg(native_framework_libcore)]
            Self::Buffered(stream) => Self::Buffered(stream.clone()),
            #[cfg(not(native_framework_libcore))]
            Self::Buffered(pointer) => unsafe {
                bos_calls::native_buffered_output_stream_retain(*pointer);
                Self::Buffered(*pointer)
            },
            #[cfg(any(native_core_print_stream, native_core_oj_image))]
            Self::File(stream) => Self::File(stream.clone()),
        }
    }
}
#[cfg(not(native_framework_libcore))]
impl Drop for Output {
    fn drop(&mut self) {
        match self {
            Self::Buffered(pointer) => unsafe {
                bos_calls::native_buffered_output_stream_release(*pointer);
            },
            #[cfg(any(native_core_print_stream, native_core_oj_image))]
            Self::File(_) => {},
        }
    }
}
impl Output {
    unsafe fn write(&self, bytes: *const u8, length: usize, offset: i32, count: i32) -> WriteResult {
        match self {
            #[cfg(native_framework_libcore)]
            Self::Buffered(stream) => stream.write_raw(bytes, length, offset, count),
            #[cfg(not(native_framework_libcore))]
            Self::Buffered(pointer) => bos_calls::native_buffered_output_stream_write(
                *pointer, bytes, length, offset, count),
            #[cfg(native_framework_libcore)]
            Self::File(stream) => stream.write_raw(bytes, length, offset, count),
            #[cfg(all(not(native_framework_libcore), any(native_core_print_stream, native_core_oj_image)))]
            Self::File(stream) => core_oj_root::native_file_output_stream::native_file_output_stream_write(
                stream.as_raw(), bytes, length, offset, count),
        }
    }
    unsafe fn flush(&self) -> WriteResult {
        match self {
            #[cfg(native_framework_libcore)]
            Self::Buffered(stream) => stream.flush_raw(),
            #[cfg(not(native_framework_libcore))]
            Self::Buffered(pointer) => bos_calls::native_buffered_output_stream_flush(*pointer),
            // Original FileOutputStream inherits OutputStream.flush, with no fsync/policy call.
            #[cfg(any(native_core_print_stream, native_core_oj_image))]
            Self::File(_) => WriteResult::plain(0, 0),
        }
    }
    unsafe fn close(&self) -> bos::CloseResult {
        match self {
            #[cfg(native_framework_libcore)]
            Self::Buffered(stream) => stream.close_raw(),
            #[cfg(not(native_framework_libcore))]
            Self::Buffered(pointer) => bos_calls::native_buffered_output_stream_close(*pointer),
            #[cfg(any(native_core_print_stream, native_core_oj_image))]
            Self::File(stream) => bos::CloseResult {
                #[cfg(native_framework_libcore)]
                primary: stream.close_raw(),
                #[cfg(not(native_framework_libcore))]
                primary: core_oj_root::native_file_output_stream::native_file_output_stream_close(stream.as_raw()),
                suppressed: WriteResult::plain(0, 0),
            },
        }
    }
}

/// Original java.io.PrintStream state, shared once in CoreOj.
/// - output / original nullable member / same actual byte destination / successful close or final drop.
/// - text / original member / BufferedWriter, with encoder as its retained owner / close or final drop.
/// - encoder / original member / StreamEncoder retaining no strong back-reference / close or final drop.
/// - encoder callbacks → self / synchronous borrow / original virtual byte reentry / stream operation return.
/// The original monitor protects output/text/encoder and closing. A short clone pins the
/// destination across reentry; no reference into the mutable out field crosses a callback.
struct Stream {
    monitor: Monitor,
    output: UnsafeCell<Option<Output>>,
    // checkError observes out outside the original monitor; do not race on UnsafeCell.
    output_open: AtomicBool,
    auto_flush: bool,
    trouble: AtomicBool,
    closing: Cell<bool>,
    #[cfg(native_framework_libcore)]
    text: UnsafeCell<Option<Arc<BufferedWriter>>>,
    #[cfg(native_framework_libcore)]
    encoder: UnsafeCell<Option<Arc<StreamEncoder>>>,
    #[cfg(not(native_framework_libcore))]
    text: Cell<*const c_void>,
    #[cfg(not(native_framework_libcore))]
    encoder: Cell<*const c_void>,
}
unsafe impl Send for Stream {}
unsafe impl Sync for Stream {}
#[cfg(native_framework_libcore)]
type TextPin = Arc<BufferedWriter>;
#[cfg(native_framework_libcore)]
type EncoderPin = Arc<StreamEncoder>;

#[cfg(not(native_framework_libcore))]
struct TextPin(*const c_void);
#[cfg(not(native_framework_libcore))]
impl Drop for TextPin {
    fn drop(&mut self) { unsafe { bw_calls::native_buffered_writer_release(self.0); } }
}
#[cfg(not(native_framework_libcore))]
impl TextPin {
    unsafe fn write_string(&self, units: *const u16, length: i32) -> StreamResult {
        bw_calls::native_buffered_writer_write_string(self.0, units, length)
    }
    unsafe fn flush_buffer(&self) -> StreamResult {
        bw_calls::native_buffered_writer_flush_buffer(self.0)
    }
    unsafe fn close(&self) -> PrintResult { bw_calls::native_buffered_writer_close(self.0) }
}
#[cfg(not(native_framework_libcore))]
struct EncoderPin(*const c_void);
#[cfg(not(native_framework_libcore))]
impl Drop for EncoderPin {
    fn drop(&mut self) { unsafe { se_calls::native_stream_encoder_release(self.0); } }
}
#[cfg(not(native_framework_libcore))]
impl EncoderPin {
    unsafe fn flush_buffer(&self) -> StreamResult {
        se_calls::native_stream_encoder_flush_buffer(self.0)
    }
}

fn result(primary: StreamResult) -> PrintResult {
    PrintResult {
        primary,
        suppressed: StreamResult::success(),
    }
}
fn success() -> PrintResult {
    result(StreamResult::success())
}
unsafe fn discard(r: StreamResult) {
    if !r.output.failure.payload.is_null() {
        r.output.failure.destroy.expect("original error destructor")(r.output.failure.payload);
    }
}
fn is_io(r: &StreamResult) -> bool {
    (r.kind == 1 && matches!(r.output.kind, 1 | 2 | 6 | 7))
        || (r.kind == 2 && matches!(r.coder_kind, 2 | 3))
}
impl Drop for Stream {
    fn drop(&mut self) {
        unsafe {
            self.clear();
        }
    }
}
impl Stream {
    fn new(output: Output, auto_flush: bool) -> Self {
        Self { monitor: Monitor::new(), output: UnsafeCell::new(Some(output)),
            output_open: AtomicBool::new(true), auto_flush,
            trouble: AtomicBool::new(false), closing: Cell::new(false),
            #[cfg(native_framework_libcore)]
            text: UnsafeCell::new(None),
            #[cfg(native_framework_libcore)]
            encoder: UnsafeCell::new(None),
            #[cfg(not(native_framework_libcore))]
            text: Cell::new(std::ptr::null()),
            #[cfg(not(native_framework_libcore))]
            encoder: Cell::new(std::ptr::null()) }
    }
    // Call only under this owner's original monitor (or during exclusive final Drop).
    fn output_is_closed(&self) -> bool { !self.output_open.load(Ordering::Relaxed) }
    unsafe fn pin_output(&self) -> Option<Output> { (*self.output.get()).clone() }
    unsafe fn pin_text(&self) -> Option<TextPin> {
        #[cfg(native_framework_libcore)]
        { (*self.text.get()).clone() }
        #[cfg(not(native_framework_libcore))]
        {
            let pointer = self.text.get();
            if pointer.is_null() { return None; }
            bw_calls::native_buffered_writer_retain(pointer);
            Some(TextPin(pointer))
        }
    }

    unsafe fn pin_encoder(&self) -> Option<EncoderPin> {
        #[cfg(native_framework_libcore)]
        { (*self.encoder.get()).clone() }
        #[cfg(not(native_framework_libcore))]
        {
            let pointer = self.encoder.get();
            if pointer.is_null() { return None; }
            se_calls::native_stream_encoder_retain(pointer);
            Some(EncoderPin(pointer))
        }
    }

    unsafe fn initialize_text(&self, name: *const c_char) -> StreamResult {
        let output = EncoderOutput {
            context: (self as *const Self).cast(),
            #[cfg(native_framework_libcore)]
            write: write_to_stream,
            #[cfg(native_framework_libcore)]
            flush: flush_to_stream,
            #[cfg(native_framework_libcore)]
            close: close_to_stream,
            #[cfg(not(native_framework_libcore))]
            write: write_callback,
            #[cfg(not(native_framework_libcore))]
            flush: flush_callback,
            #[cfg(not(native_framework_libcore))]
            close: close_callback,
        };
        #[cfg(native_framework_libcore)]
        {
            let encoder = match StreamEncoder::new(output, name) {
                Ok(encoder) => encoder,
                Err(error) => return error,
            };
            *self.encoder.get() = Some(encoder.clone());
            *self.text.get() = Some(Arc::new(BufferedWriter::new(encoder)));
        }
        #[cfg(not(native_framework_libcore))]
        {
            let mut error = StreamResult::success();
            let pointer = se_calls::native_stream_encoder_create(output, name, &mut error);
            if pointer.is_null() { return error; }
            self.encoder.set(pointer);
            self.text.set(bw_calls::native_buffered_writer_create(pointer));
        }
        StreamResult::success()
    }
    unsafe fn flush_raw(&self, entry: bool) -> WriteResult {
        match self.pin_output() {
            Some(output) => output.flush(),
            // ensureOpen at method entry differs from dereferencing out after a callback.
            None => WriteResult::plain(if entry { 6 } else { 4 }, 0),
        }
    }
    unsafe fn absorb_write(&self, r: WriteResult) -> WriteResult {
        match r.kind {
            2 => {
                // The caught InterruptedIOException is no longer referenced; retire its
                // actual producer payload even if Thread.interrupt itself fails.
                discard(StreamResult::output(r));
                let failure = Thread::current().interrupt();
                if !failure.payload.is_null() {
                    return WriteResult {
                        kind: 3,
                        errno: 0,
                        failure: bos::Failure {
                            runtime_exception: 0, // Thread interrupt failure lacks Throwable classification.
                            payload: failure.payload,
                            destroy: failure.destroy,
                            describe: failure.describe,
                            ..bos::Failure::success()
                        },
                    };
                }
                WriteResult::plain(0, 0)
            }
            1 | 6 => {
                self.trouble.store(true, Ordering::Relaxed);
                discard(StreamResult::output(r));
                WriteResult::plain(0, 0)
            }
            _ => r,
        }
    }
    unsafe fn write(
        &self,
        bytes: *const u8,
        length: usize,
        offset: i32,
        count: i32,
    ) -> WriteResult {
        let r = {
            let _lock = self.monitor.enter();
            match self.pin_output() {
                None => WriteResult::plain(6, 0),
                Some(p) => {
                    let r = p.write(bytes, length, offset, count);
                    if r.kind == 0 && self.auto_flush {
                        self.flush_raw(false)
                    } else {
                        r
                    }
                }
            }
        };
        // Original byte write catches outside its synchronized block. The caller may
        // still hold an outer recursive PrintStream acquisition from a text operation.
        self.absorb_write(r)
    }
    unsafe fn flush(&self) -> WriteResult {
        let _lock = self.monitor.enter();
        let r = self.flush_raw(true);
        if matches!(r.kind, 1 | 2 | 6) {
            // Unlike write/text, flush catches all IOException, including interrupted IO.
            self.trouble.store(true, Ordering::Relaxed);
            discard(StreamResult::output(r));
            WriteResult::plain(0, 0)
        } else {
            r
        }
    }
    unsafe fn text_locked(&self, units: *const u16, length: i32, newline: bool) -> StreamResult {
        if self.output_is_closed() {
            return StreamResult::output(WriteResult::plain(6, 0));
        }
        let text = match self.pin_text() {
            Some(text) => text,
            None => {
                let result = self.initialize_text(std::ptr::null());
                if result.kind != 0 { return result; }
                self.pin_text().expect("initialized textOut")
            }
        };
        // print(Object) calls write(String.valueOf(obj)) without a second null conversion.
        // Writer.write(String) evaluates str.length() here, AFTER ensureOpen/getTextOut.
        // println(Object) and print(String) perform their own second String.valueOf.
        if units.is_null() {
            return StreamResult::output(WriteResult::plain(4, 0));
        }
        let r = text.write_string(units, length);
        if r.kind != 0 {
            return r;
        }
        if newline {
            // BufferedWriter.newLine reads the original startup-captured System value
            // here, after the preceding write, retaining it through the nested callback.
            #[cfg(any(native_core_print_stream, native_core_oj_image))]
            let r = crate::native_system_property_object::with_line_separator(|separator| {
                match separator {
                    Some(units) => text.write_string(units.as_ptr(), units.len() as i32),
                    None => StreamResult::output(WriteResult::plain(4, 0)),
                }
            });
            #[cfg(not(any(native_core_print_stream, native_core_oj_image)))]
            let r = text.write_string([10u16].as_ptr(), 1);
            if r.kind != 0 {
                return r;
            }
        }
        let r = text.flush_buffer();
        if r.kind != 0 {
            return r;
        }
        // Read the field at its original point, after callbacks; don't keep a stale charOut.
        let enc = match self.pin_encoder() {
            Some(p) => p,
            None => return StreamResult::output(WriteResult::plain(4, 0)),
        };
        let r = enc.flush_buffer();
        if r.kind != 0 {
            return r;
        }
        let contains_newline = (0..length).any(|i| units.add(i as usize).read() == 10);
        if self.auto_flush && (newline || contains_newline) {
            return StreamResult::output(self.flush_raw(false));
        }
        StreamResult::success()
    }
    unsafe fn text(&self, units: *const u16, length: i32, newline: bool) -> PrintResult {
        let null = [110u16, 117, 108, 108];
        let (units, length) = if units.is_null() {
            (null.as_ptr(), 4)
        } else {
            (units, length)
        };
        self.write_text(units, length, newline)
    }
    unsafe fn write_text(&self, units: *const u16, length: i32, newline: bool) -> PrintResult {
        let r = {
            let _lock = self.monitor.enter();
            self.text_locked(units, length, newline)
        };
        if r.kind == 1 {
            return result(StreamResult::output(self.absorb_write(r.output)));
        }
        if is_io(&r) {
            self.trouble.store(true, Ordering::Relaxed);
            discard(r);
            return success();
        }
        result(r)
    }
    unsafe fn clear(&self) {
        #[cfg(native_framework_libcore)]
        {
            drop((*self.text.get()).take());
            drop((*self.encoder.get()).take());
        }
        #[cfg(not(native_framework_libcore))]
        {
            let text = self.text.replace(std::ptr::null());
            if !text.is_null() { bw_calls::native_buffered_writer_release(text); }
            let encoder = self.encoder.replace(std::ptr::null());
            if !encoder.is_null() { se_calls::native_stream_encoder_release(encoder); }
        }
        self.output_open.store(false, Ordering::Relaxed);
        let output = (*self.output.get()).take();
        drop(output);
    }
    unsafe fn close(&self) -> PrintResult {
        let _lock = self.monitor.enter();
        if self.closing.get() {
            return success();
        }
        self.closing.set(true);
        if let Some(text) = self.pin_text() {
            let r = text.close();
            if r.primary.kind != 0 {
                if !is_io(&r.primary) {
                    return r;
                } // leave closing=true and original fields.
                self.trouble.store(true, Ordering::Relaxed);
                discard(r.primary);
                discard(r.suppressed);
                self.clear();
                return success(); // IOException skips the subsequent out.close.
            }
        }
        let r = match self.pin_output() {
            Some(output) => output.close(),
            None => bos::CloseResult { primary: WriteResult::plain(4, 0),
                suppressed: WriteResult::plain(0, 0) },
        };
        if r.primary.kind != 0 {
            if !matches!(r.primary.kind, 1 | 2 | 6 | 7) {
                return PrintResult { primary: StreamResult::output(r.primary),
                    suppressed: StreamResult::output(r.suppressed) };
            }
            self.trouble.store(true, Ordering::Relaxed);
        }
        discard(StreamResult::output(r.primary));
        discard(StreamResult::output(r.suppressed));
        self.clear();
        success()
    }
}
unsafe fn write_to_stream(p: *const c_void, bytes: *const u8, count: i32) -> WriteResult {
    (*p.cast::<Stream>()).write(bytes, count as usize, 0, count)
}
unsafe fn flush_to_stream(p: *const c_void) -> WriteResult {
    (*p.cast::<Stream>()).flush()
}
unsafe fn close_to_stream(p: *const c_void) -> WriteResult {
    // This private encoder is only closed by textOut.close from PrintStream.close,
    // AFTER closing=true. Neither writer nor encoder is exposed from this owner.
    // Reenter the original close method so the same monitor and recursion gate apply.
    let r = (*p.cast::<Stream>()).close();
    assert_eq!(
        r.primary.kind, 0,
        "private PrintStream recursive close contract"
    );
    assert_eq!(
        r.suppressed.kind, 0,
        "private PrintStream recursive close contract"
    );
    WriteResult::plain(0, 0)
}
#[cfg(not(native_framework_libcore))]
unsafe extern "C" fn write_callback(p: *const c_void, bytes: *const u8, count: i32) -> WriteResult {
    write_to_stream(p, bytes, count)
}
#[cfg(not(native_framework_libcore))]
unsafe extern "C" fn flush_callback(p: *const c_void) -> WriteResult {
    flush_to_stream(p)
}
#[cfg(not(native_framework_libcore))]
unsafe extern "C" fn close_callback(p: *const c_void) -> WriteResult {
    close_to_stream(p)
}
/// System's default buffered stream with the original lazy default charset.
#[cfg(native_framework_libcore)]
pub(crate) fn create_buffered_default(output: bos::BufferedOutputStream, auto_flush: bool) -> *const c_void {
    Arc::into_raw(Arc::new(Stream::new(Output::Buffered(output), auto_flush))).cast()
}

/// # Safety
/// output is borrowed live BufferedOutputStream; name is null or ICU-canonical; error writable.
#[cfg(not(native_framework_libcore))]
#[cfg_attr(not(any(native_core_print_stream, native_core_oj_image)), no_mangle)]
pub unsafe extern "C" fn native_print_stream_create(
    output: *const c_void,
    auto_flush: bool,
    name: *const c_char,
    error: *mut StreamResult,
) -> *const c_void {
    if output.is_null() {
        *error = StreamResult::output(WriteResult::plain(4, 0));
        return std::ptr::null();
    }
    bos_calls::native_buffered_output_stream_retain(output);
    let stream = Arc::new(Stream::new(Output::Buffered(output), auto_flush));
    if !name.is_null() {
        let r = stream.initialize_text(name);
        if r.kind != 0 {
            *error = r;
            return std::ptr::null();
        }
    }
    *error = StreamResult::success();
    Arc::into_raw(stream).cast()
}
/// # Safety
/// stream is live borrowed storage.
#[cfg_attr(not(any(native_core_print_stream, native_core_oj_image)), no_mangle)]
pub unsafe extern "C" fn native_print_stream_retain(stream: *const c_void) {
    Arc::increment_strong_count(stream.cast::<Stream>());
}
/// # Safety
/// Consumes one owned reference; in-flight operations keep an independent reference.
#[cfg_attr(not(any(native_core_print_stream, native_core_oj_image)), no_mangle)]
pub unsafe extern "C" fn native_print_stream_release(stream: *const c_void) {
    drop(Arc::from_raw(stream.cast::<Stream>()));
}
/// # Safety
/// stream stays live through callbacks; units is null or an immutable String of length>=0.
#[cfg_attr(not(any(native_core_print_stream, native_core_oj_image)), no_mangle)]
pub unsafe extern "C" fn native_print_stream_text(
    stream: *const c_void,
    units: *const u16,
    length: i32,
    newline: bool,
) -> PrintResult {
    (*stream.cast::<Stream>()).text(units, length, newline)
}
/// # Safety
/// stream stays live; bytes is null or readable for length<=i32::MAX through callbacks.
#[cfg_attr(not(any(native_core_print_stream, native_core_oj_image)), no_mangle)]
pub unsafe extern "C" fn native_print_stream_write(
    stream: *const c_void,
    bytes: *const u8,
    length: usize,
    offset: i32,
    count: i32,
) -> WriteResult {
    (*stream.cast::<Stream>()).write(bytes, length, offset, count)
}
/// # Safety
/// stream stays live through callbacks.
#[cfg_attr(not(any(native_core_print_stream, native_core_oj_image)), no_mangle)]
pub unsafe extern "C" fn native_print_stream_flush(stream: *const c_void) -> WriteResult {
    (*stream.cast::<Stream>()).flush()
}
/// # Safety
/// stream stays live through callbacks; both returned error payloads transfer to caller.
#[cfg_attr(not(any(native_core_print_stream, native_core_oj_image)), no_mangle)]
pub unsafe extern "C" fn native_print_stream_close(stream: *const c_void) -> PrintResult {
    (*stream.cast::<Stream>()).close()
}
/// # Safety
/// stream is borrowed live storage throughout the operation.
#[cfg_attr(not(any(native_core_print_stream, native_core_oj_image)), no_mangle)]
pub unsafe extern "C" fn native_print_stream_check_error(stream: *const c_void) -> CheckResult {
    let stream = &*stream.cast::<Stream>();
    let r = if stream.output_is_closed() {
        WriteResult::plain(0, 0)
    } else {
        stream.flush()
    };
    CheckResult {
        result: result(StreamResult::output(r)),
        trouble: stream.trouble.load(Ordering::Relaxed),
    }
}
