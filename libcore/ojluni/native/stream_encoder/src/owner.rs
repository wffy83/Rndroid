/*
 * Copyright (c) 2001, 2005, Oracle and/or its affiliates. All rights reserved.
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
//! Original sun.nio.cs.StreamEncoder / OutputStreamWriter delegation path.
//! Byte buffering and leftover-character state remain separate from CharsetEncoder/ICU.
//! Reentrant sink calls never hold exclusive Rust borrows into this object's mutable state.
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
extern crate self as native_stream_encoder;

#[cfg(any(native_core_xml_io, native_core_oj_image))]
use core_oj_root::native_buffered_output_stream::{ByteArray, OutputStream};
#[cfg(any(native_core_xml_io, native_core_oj_image))]
use crate::native_char_array_storage::CharArray;
use crate::native_charset_encoder::{CoderResult, Encoder, EncodingFailure, Error};
#[cfg(any(native_core_xml_io, native_core_oj_image))]
use native_handler_runtime::CallbackFailure;
use native_monitor_client::{Guard, Monitor};
use native_stream_encoder_abi::{StreamResult, WriteResult};
use std::{
    cell::{Cell, UnsafeCell},
    ffi::{c_char, c_void},
    sync::Arc,
};

// Both entrances use this one encoder/buffer/leftover state machine. The legacy
// ABI sink is kept for existing callers; platform Rust uses the actual stream
// and fixed byte[] directly, without C callbacks or a second encoder.
enum Outcome {
    Legacy(StreamResult),
    #[cfg(any(native_core_xml_io, native_core_oj_image))]
    Original(CallbackFailure),
}
impl Outcome {
    fn legacy(self) -> StreamResult {
        match self {
            Self::Legacy(value) => value,
            #[cfg(any(native_core_xml_io, native_core_oj_image))]
            Self::Original(_) => unreachable!("typed sink has no legacy handle"),
        }
    }
}
trait Sink {
    unsafe fn bytes<T>(&self, body: impl FnOnce(*mut u8) -> T) -> T;
    unsafe fn write(&self, count: i32) -> Outcome;
    unsafe fn flush(&self) -> Outcome;
    unsafe fn close(&self) -> Outcome;
}
/// Primitive character-array loan. The body performs only conversion/data
/// operations; it never invokes the output, error constructors or user code.
trait CharacterSource {
    /// Same physical array length.
    fn length(&self) -> i32;
    /// Borrows the same primitive storage until the conversion body returns.
    fn with_units<T>(&self, body: impl FnOnce(&[u16]) -> T) -> T;
}
#[cfg(any(native_core_xml_io, native_core_oj_image))]
impl CharacterSource for CharArray {
    fn length(&self) -> i32 {
        self.len()
    }
    fn with_units<T>(&self, body: impl FnOnce(&[u16]) -> T) -> T {
        self.with_units(body)
    }
}
struct RawInput {
    pointer: *const u16,
    length: i32,
}
impl CharacterSource for RawInput {
    fn length(&self) -> i32 {
        self.length
    }
    fn with_units<T>(&self, body: impl FnOnce(&[u16]) -> T) -> T {
        let units = if self.length == 0 {
            &[]
        } else {
            // Only the original unsafe ABI entrance constructs this source.
            unsafe { std::slice::from_raw_parts(self.pointer, self.length as usize) }
        };
        body(units)
    }
}
/// Native callbacks to the original borrower-owned OutputStream.
#[cfg(native_framework_libcore)]
pub(crate) struct EncoderOutput {
    pub(crate) context: *const c_void,
    pub(crate) write: unsafe fn(*const c_void, *const u8, i32) -> WriteResult,
    pub(crate) flush: unsafe fn(*const c_void) -> WriteResult,
    pub(crate) close: unsafe fn(*const c_void) -> WriteResult,
}

#[cfg(not(native_framework_libcore))]
use native_stream_encoder_abi::Output as EncoderOutput;

struct BorrowedSink {
    output: EncoderOutput,
    bytes: UnsafeCell<[u8; 8192]>,
}
impl Sink for BorrowedSink {
    unsafe fn bytes<T>(&self, body: impl FnOnce(*mut u8) -> T) -> T {
        body(self.bytes.get().cast())
    }
    unsafe fn write(&self, count: i32) -> Outcome {
        Outcome::Legacy(StreamResult::output((self.output.write)(
            self.output.context,
            self.bytes.get().cast(),
            count,
        )))
    }
    unsafe fn flush(&self) -> Outcome {
        Outcome::Legacy(StreamResult::output((self.output.flush)(
            self.output.context,
        )))
    }
    unsafe fn close(&self) -> Outcome {
        Outcome::Legacy(StreamResult::output((self.output.close)(
            self.output.context,
        )))
    }
}
struct Stream<S: Sink = BorrowedSink> {
    monitor: Monitor,
    output: S,
    encoder: UnsafeCell<Encoder>,
    open: Cell<bool>,
    position: Cell<i32>,
    limit: Cell<i32>,
    have_leftover: Cell<bool>,
    leftover: Cell<u16>,
    lcb: UnsafeCell<[u16; 2]>,
    lcb_position: Cell<i32>,
    lcb_limit: Cell<i32>,
}
unsafe impl Send for Stream<BorrowedSink> {}
unsafe impl Sync for Stream<BorrowedSink> {}
fn success() -> Outcome {
    Outcome::Legacy(StreamResult::success())
}
fn failed(r: &Outcome) -> bool {
    match r {
        Outcome::Legacy(r) => r.kind != 0,
        #[cfg(any(native_core_xml_io, native_core_oj_image))]
        Outcome::Original(_) => true,
    }
}
fn coding(r: CoderResult) -> Outcome {
    Outcome::Legacy(StreamResult {
        kind: 2,
        coder_kind: r.kind,
        detail: r.detail,
        output: WriteResult::plain(0, 0),
    })
}
fn thrown(error: Error) -> Outcome {
    Outcome::Legacy(StreamResult {
        kind: 3,
        coder_kind: 0,
        detail: 0,
        output: WriteResult {
            kind: 3,
            errno: 0,
            failure: error.into_original(),
        },
    })
}
fn is_io(r: &Outcome) -> bool {
    match r {
        Outcome::Legacy(r) => {
            (r.kind == 1 && matches!(r.output.kind, 1 | 2 | 6 | 7))
                || (r.kind == 2 && matches!(r.coder_kind, 2 | 3))
        }
        #[cfg(any(native_core_xml_io, native_core_oj_image))]
        Outcome::Original(error) => native_throwable_sdk::has_catch_membership(
            error,
            native_throwable_sdk::CatchMembership::IOException,
        ),
    }
}
impl<S: Sink> Stream<S> {
    fn new(output: S, encoder: Encoder) -> Self {
        Self {
            monitor: Monitor::new(),
            output,
            encoder: UnsafeCell::new(encoder),
            open: Cell::new(true),
            position: Cell::new(0),
            limit: Cell::new(8192),
            have_leftover: Cell::new(false),
            leftover: Cell::new(0),
            lcb: UnsafeCell::new([0; 2]),
            lcb_position: Cell::new(0),
            lcb_limit: Cell::new(0),
        }
    }
    fn ensure_open(&self) -> Outcome {
        Outcome::Legacy(StreamResult::output(WriteResult::plain(
            if self.open.get() { 0 } else { 6 },
            0,
        )))
    }
    unsafe fn write_bytes(&self) -> Outcome {
        self.limit.set(self.position.get()); // ByteBuffer.flip happens BEFORE the sink call.
        self.position.set(0);
        let size = self.limit.get();
        if size > 0 {
            let r = self.output.write(size);
            if failed(&r) {
                return r;
            } // failed write leaves the buffer flipped, not cleared.
        }
        self.position.set(0);
        self.limit.set(8192);
        success()
    }
    unsafe fn encode(
        &self,
        input: &impl CharacterSource,
        length: i32,
        position: i32,
        end: bool,
    ) -> Result<CoderResult, EncodingFailure> {
        // No user callback occurs until this temporary exclusive encoder borrow has ended.
        let r = input.with_units(|units| {
            self.output.bytes(|bytes| {
                (*self.encoder.get()).encode_data(
                    units.as_ptr(),
                    length,
                    position,
                    bytes,
                    self.limit.get(),
                    self.position.get(),
                    end,
                )
            })
        });
        self.position.set(match &r {
            Ok(value) => value.output,
            Err(error) => error.result.output,
        });
        r.map_err(|failure| failure.finish())
    }
    unsafe fn flush_leftover(
        &self,
        input: &impl CharacterSource,
        end_input: i32,
        input_position: &mut i32,
        end: bool,
    ) -> Outcome {
        if !self.have_leftover.get() && !end {
            return success();
        }
        self.lcb_position.set(0);
        let mut size = 0;
        if self.have_leftover.get() {
            self.lcb.get().cast::<u16>().write(self.leftover.get());
            size = 1;
        }
        if *input_position < end_input {
            let value = input.with_units(|units| units[*input_position as usize]);
            self.lcb.get().cast::<u16>().add(size).write(value);
            *input_position += 1;
            size += 1;
        }
        self.lcb_limit.set(size as i32);
        while self.lcb_position.get() < self.lcb_limit.get() || end {
            let source = RawInput {
                pointer: self.lcb.get().cast(),
                length: self.lcb_limit.get(),
            };
            let r = match self.encode(&source, self.lcb_limit.get(), self.lcb_position.get(), end) {
                Ok(value) => value,
                Err(error) => {
                    self.lcb_position.set(error.result.input);
                    return thrown(error.error);
                }
            };
            self.lcb_position.set(r.input);
            match r.kind {
                0 => {
                    if self.lcb_position.get() < self.lcb_limit.get() {
                        self.leftover.set(
                            self.lcb
                                .get()
                                .cast::<u16>()
                                .add(self.lcb_position.get() as usize)
                                .read(),
                        );
                        self.lcb_position.set(self.lcb_position.get() + 1);
                        if *input_position < end_input {
                            return self.flush_leftover(input, end_input, input_position, end);
                        }
                        return success();
                    }
                    break;
                }
                1 => {
                    let r = self.write_bytes();
                    if failed(&r) {
                        return r;
                    }
                }
                _ => return coding(r),
            }
        }
        self.have_leftover.set(false);
        success()
    }
    unsafe fn write(&self, input: &impl CharacterSource, offset: i32, count: i32) -> Outcome {
        let _lock = self.monitor.enter();
        let r = self.ensure_open();
        if failed(&r) {
            return r;
        }
        let length = input.length();
        if offset < 0
            || offset > length
            || count < 0
            || offset.checked_add(count).map_or(true, |end| end > length)
        {
            return Outcome::Legacy(StreamResult::output(WriteResult::plain(5, 0)));
        }
        if count == 0 {
            return success();
        }
        let end = offset + count;
        let mut position = offset;
        if self.have_leftover.get() {
            let r = self.flush_leftover(input, end, &mut position, false);
            if failed(&r) {
                return r;
            }
        }
        while position < end {
            let r = match self.encode(input, end, position, false) {
                Ok(value) => value,
                Err(error) => return thrown(error.error),
            };
            position = r.input;
            match r.kind {
                0 => {
                    if end - position == 1 {
                        self.have_leftover.set(true);
                        self.leftover
                            .set(input.with_units(|units| units[position as usize]));
                    }
                    break;
                }
                1 => {
                    let r = self.write_bytes();
                    if failed(&r) {
                        return r;
                    }
                }
                _ => return coding(r),
            }
        }
        success()
    }
    unsafe fn flush_buffer(&self) -> Outcome {
        let _lock = self.monitor.enter();
        let r = self.ensure_open();
        if failed(&r) {
            return r;
        }
        self.impl_flush_buffer()
    }
    unsafe fn impl_flush_buffer(&self) -> Outcome {
        if self.position.get() > 0 {
            self.write_bytes()
        } else {
            success()
        }
    }
    unsafe fn flush(&self) -> Outcome {
        let _lock = self.monitor.enter();
        let r = self.ensure_open();
        if failed(&r) {
            return r;
        }
        let r = self.impl_flush_buffer();
        if failed(&r) {
            return r;
        }
        self.output.flush()
    }
    unsafe fn close(&self) -> Outcome {
        let _lock = self.monitor.enter();
        if !self.open.get() {
            return success();
        }
        // Original flushLeftoverChar is OUTSIDE implClose's IOException catch/reset.
        let source = RawInput {
            pointer: std::ptr::null(),
            length: 0,
        };
        let r = self.flush_leftover(&source, 0, &mut 0, true);
        if failed(&r) {
            return r;
        }
        let r = self.finish_close();
        if is_io(&r) {
            (*self.encoder.get()).reset();
        }
        if !failed(&r) {
            self.open.set(false);
        } // a failed close remains open.
        r
    }
    unsafe fn finish_close(&self) -> Outcome {
        loop {
            let converted = self.output.bytes(|bytes| {
                (*self.encoder.get()).flush_data(bytes, self.limit.get(), self.position.get())
            });
            self.position.set(match &converted {
                Ok(result) => result.output,
                Err(failure) => failure.result.output,
            });
            let r = match converted.map_err(|failure| failure.finish()) {
                Ok(value) => value,
                Err(error) => {
                    return thrown(error.error);
                }
            };
            match r.kind {
                0 => break,
                1 => {
                    let r = self.write_bytes();
                    if failed(&r) {
                        return r;
                    }
                }
                _ => return coding(r),
            }
        }
        if self.position.get() > 0 {
            let r = self.write_bytes();
            if failed(&r) {
                return r;
            }
        }
        self.output.close()
    }
}
#[cfg(any(native_core_xml_io, native_core_oj_image))]
struct NativeSink {
    output: Arc<dyn OutputStream>,
    bytes: ByteArray,
}
#[cfg(any(native_core_xml_io, native_core_oj_image))]
impl Sink for NativeSink {
    unsafe fn bytes<T>(&self, body: impl FnOnce(*mut u8) -> T) -> T {
        self.bytes.with_bytes_mut(|bytes| body(bytes.as_mut_ptr()))
    }
    unsafe fn write(&self, count: i32) -> Outcome {
        match self.output.write_array(Some(&self.bytes), 0, count) {
            Ok(()) => success(),
            Err(error) => Outcome::Original(error),
        }
    }
    unsafe fn flush(&self) -> Outcome {
        match self.output.flush() {
            Ok(()) => success(),
            Err(error) => Outcome::Original(error),
        }
    }
    unsafe fn close(&self) -> Outcome {
        match self.output.close() {
            Ok(()) => success(),
            Err(error) => Outcome::Original(error),
        }
    }
}
#[cfg(any(native_core_xml_io, native_core_oj_image))]
fn original(result: Outcome) -> Result<(), CallbackFailure> {
    match result {
        Outcome::Original(error) => Err(error),
        Outcome::Legacy(result) if result.kind == 0 => Ok(()),
        Outcome::Legacy(result) => Err(
            native_throwable_sdk::callback_failure_from_print_completion(
                native_throwable_print_abi::CallResult::Print(
                    native_stream_encoder_abi::CloseResult {
                        primary: result,
                        suppressed: StreamResult::success(),
                    },
                ),
            ),
        ),
    }
}
/// Original OutputStreamWriter's fixed named/default-charset path, folded into
/// the same CoreOj StreamEncoder. This is a typed platform entrance, not a new
/// stream owner, converter, byte buffer, C callback or Java class wrapper.
/// - stream.output / same owned OutputStream / virtual writes, flush and close / replacement or final holder.
/// - stream.output.bytes / same fixed byte[] / ByteBuffer backing and escaped write argument / last array holder.
/// - stream.encoder / owned same CharsetEncoder / encoding/leftover state / last encoder holder.
/// Drop releases these members without flushing or closing the output.
#[cfg(any(native_core_xml_io, native_core_oj_image))]
pub struct OutputStreamEncoder(Stream<NativeSink>);
#[cfg(any(native_core_xml_io, native_core_oj_image))]
impl OutputStreamEncoder {
    /// Original StreamEncoder.forOutputStreamWriter named/default selection.
    /// Illegal and unsupported charset names become UnsupportedEncodingException
    /// with the original name and no cause; other constructor errors propagate.
    pub fn new(
        output: Arc<dyn OutputStream>,
        name: Option<&[u16]>,
    ) -> Result<Self, CallbackFailure> {
        const DEFAULT_NAME: [u16; 5] = [85, 84, 70, 45, 56];
        let name = name.unwrap_or(&DEFAULT_NAME);
        let encoder = match Encoder::for_writer_name(name) {
            Ok(Some(encoder)) => encoder,
            Ok(None) => {
                return Err(unsafe {
                    native_throwable_sdk::constructor_failure(
                        crate::native_throwable_sdk_owner::io_subclass_message(
                            "java.io.UnsupportedEncodingException",
                            Some(name),
                        ),
                    )
                })
            }
            Err(crate::native_charset_encoder::NameError::IllegalName(error))
            | Err(crate::native_charset_encoder::NameError::Unsupported(error)) => {
                drop(error);
                return Err(unsafe {
                    native_throwable_sdk::constructor_failure(
                        crate::native_throwable_sdk_owner::io_subclass_message(
                            "java.io.UnsupportedEncodingException",
                            Some(name),
                        ),
                    )
                });
            }
            Err(crate::native_charset_encoder::NameError::Other(error)) => {
                return Err(original(thrown(error)).unwrap_err())
            }
        };
        let bytes =
            ByteArray::new(8192).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        Ok(Self(Stream::new(NativeSink { output, bytes }, encoder)))
    }
    /// # Safety
    /// The caller serializes the actual output/mapping and all escaped array
    /// aliases through virtual IO; no alias operation may gate IO completion.
    pub unsafe fn write_chars(
        &self,
        chars: &CharArray,
        offset: i32,
        length: i32,
    ) -> Result<(), CallbackFailure> {
        original(self.0.write(chars, offset, length))
    }
    /// # Safety
    /// Same actual output/array conditions as write_chars.
    pub unsafe fn flush(&self) -> Result<(), CallbackFailure> {
        original(self.0.flush())
    }
    /// # Safety
    /// Same conditions through the original final encode/flush/close sequence.
    pub unsafe fn close(&self) -> Result<(), CallbackFailure> {
        original(self.0.close())
    }
}
// The CoreLibart XML owner stores only the same original Writer projection.
// These adapters remain in CoreOj beside its fixed IO implementation, keeping
// the original CoreOj -> CoreLibart metadata/link direction acyclic.
#[cfg(any(native_core_xml_io, native_core_oj_image))]
impl native_core_libart::native_kxml::Writer for OutputStreamEncoder {
    unsafe fn write(&self, chars: &CharArray, count: i32) -> Result<(), CallbackFailure> {
        self.write_chars(chars, 0, count)
    }
    unsafe fn flush(&self) -> Result<(), CallbackFailure> {
        OutputStreamEncoder::flush(self)
    }
}
/// Same original Writer argument projected to KXml, without wrapping its state.
/// writer / owned same Writer / virtual write and flush / projection's final holder.
#[cfg(any(native_core_xml_io, native_core_oj_image))]
pub struct XmlWriter(pub Arc<dyn core_oj_root::native_print_writer::writer::Writer>);
#[cfg(any(native_core_xml_io, native_core_oj_image))]
impl native_core_libart::native_kxml::Writer for XmlWriter {
    unsafe fn write(&self, chars: &CharArray, count: i32) -> Result<(), CallbackFailure> {
        self.0
            .write_chars(Some(chars), 0, count)
            .map_err(|error| error.into_original())
    }
    unsafe fn flush(&self) -> Result<(), CallbackFailure> {
        self.0.flush().map_err(|error| error.into_original())
    }
}
/// The actual OutputStream argument for KXml's fixed OutputStreamWriter call.
/// stream / owned same OutputStream / canonical CoreOj constructor argument / argument's final holder.
#[cfg(any(native_core_xml_io, native_core_oj_image))]
pub struct XmlByteOutput(pub Arc<dyn OutputStream>);
#[cfg(any(native_core_xml_io, native_core_oj_image))]
unsafe impl native_core_libart::native_kxml::ByteOutput for XmlByteOutput {
    fn open_writer(
        &self,
        encoding: Option<&[u16]>,
    ) -> Result<std::rc::Rc<dyn native_core_libart::native_kxml::Writer>, CallbackFailure> {
        Ok(std::rc::Rc::new(OutputStreamEncoder::new(
            self.0.clone(),
            encoding,
        )?))
    }
}
/// An original StreamEncoder with a borrowed, potentially reentrant OutputStream.
pub(crate) struct StreamEncoder(Stream<BorrowedSink>);

impl StreamEncoder {
    /// The output parent and its callbacks must remain live until this encoder's final release.
    pub(crate) unsafe fn new(output: EncoderOutput, name: *const c_char) -> Result<Arc<Self>, StreamResult> {
        let name = if name.is_null() { c"UTF-8" } else { std::ffi::CStr::from_ptr(name) };
        let encoder = Encoder::new(name).map_err(|cause| thrown(cause).legacy())?;
        Ok(Arc::new(Self(Stream::new(
            BorrowedSink { output, bytes: UnsafeCell::new([0; 8192]) },
            encoder,
        ))))
    }

    pub(crate) fn enter(&self) -> Guard<'_> {
        self.0.monitor.enter()
    }

    /// The input must be null or readable for length units. The operation may reenter its owner.
    pub(crate) unsafe fn write_raw(&self, input: *const u16, length: i32,
        offset: i32, count: i32) -> StreamResult {
        if input.is_null() {
            let _lock = self.enter();
            let result = self.0.ensure_open();
            return if failed(&result) { result.legacy() } else {
                StreamResult::output(WriteResult::plain(4, 0))
            };
        }
        self.0.write(&RawInput { pointer: input, length }, offset, count).legacy()
    }

    pub(crate) fn flush_buffer(&self) -> StreamResult {
        // Construction ties the callback targets to the containing stream through each call.
        unsafe { self.0.flush_buffer().legacy() }
    }

    pub(crate) fn flush(&self) -> StreamResult {
        unsafe { self.0.flush().legacy() }
    }

    pub(crate) fn close(&self) -> StreamResult {
        unsafe { self.0.close().legacy() }
    }
}

// The legacy reference provider still needs the old transport. Native Android callers own the
// typed encoder inside Framework and share its original monitor through an ordinary Rust guard.
#[cfg(not(native_framework_libcore))]
mod legacy {
    use super::*;

    /// # Safety
    /// The output parent and name follow the original transport contract. Error is writable.
    #[no_mangle]
    pub unsafe extern "C" fn native_stream_encoder_create(
        output: EncoderOutput, name: *const c_char, error: *mut StreamResult,
    ) -> *const c_void {
        match StreamEncoder::new(output, name) {
            Ok(encoder) => { *error = StreamResult::success(); Arc::into_raw(encoder).cast() }
            Err(cause) => { *error = cause; std::ptr::null() }
        }
    }

    #[no_mangle]
    pub unsafe extern "C" fn native_stream_encoder_retain(stream: *const c_void) {
        Arc::increment_strong_count(stream.cast::<StreamEncoder>());
    }

    #[no_mangle]
    pub unsafe extern "C" fn native_stream_encoder_release(stream: *const c_void) {
        drop(Arc::from_raw(stream.cast::<StreamEncoder>()));
    }

    #[no_mangle]
    pub unsafe extern "C" fn native_stream_encoder_write(
        stream: *const c_void, input: *const u16, length: i32, offset: i32, count: i32,
    ) -> StreamResult {
        (*stream.cast::<StreamEncoder>()).write_raw(input, length, offset, count)
    }

    #[no_mangle]
    pub unsafe extern "C" fn native_stream_encoder_flush_buffer(stream: *const c_void) -> StreamResult {
        (*stream.cast::<StreamEncoder>()).flush_buffer()
    }

    #[no_mangle]
    pub unsafe extern "C" fn native_stream_encoder_flush(stream: *const c_void) -> StreamResult {
        (*stream.cast::<StreamEncoder>()).flush()
    }

    #[no_mangle]
    pub unsafe extern "C" fn native_stream_encoder_close(stream: *const c_void) -> StreamResult {
        (*stream.cast::<StreamEncoder>()).close()
    }

    #[no_mangle]
    pub unsafe extern "C" fn native_stream_encoder_enter(stream: *const c_void) -> *mut c_void {
        Box::into_raw(Box::new((*stream.cast::<StreamEncoder>()).enter())).cast()
    }

    #[no_mangle]
    pub unsafe extern "C" fn native_stream_encoder_exit(guard: *mut c_void) {
        drop(Box::from_raw(guard.cast::<Guard<'_>>()));
    }
}

#[cfg(not(native_framework_libcore))]
pub use legacy::*;
