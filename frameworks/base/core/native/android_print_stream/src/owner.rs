/*
 * Copyright (C) 2008 The Android Open Source Project
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *      http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

//! Original LoggingPrintStream text accumulator and AndroidPrintStream Log.println consumer.
//! No byte decoder/Formatter surface is expanded without a real caller of those paths.
#![allow(missing_docs)]
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod abi;
mod dispatch;
use abi::{Format, Result, Text};
use native_monitor_client::Monitor;
use std::{cell::UnsafeCell, ffi::c_void, sync::Arc};
use native_handler_runtime::CallbackFailure;
use native_print_stream_abi::WriteResult;
#[cfg(target_os = "android")]
use native_core_oj::native_charset_decoder as charset_decoder;
#[cfg(not(target_os = "android"))]
use crate::native_charset_decoder as charset_decoder;
struct ByteDecoder {
    encoded: [u8; 80],
    encoded_position: usize,
    decoded: [u16; 80],
    decoder: Option<charset_decoder::Decoder>,
}
struct Stream {
    monitor: Monitor,
    builder: UnsafeCell<Vec<u16>>,
    priority: i32,
    tag: Vec<u16>,
    byte_decoder: UnsafeCell<Option<Box<ByteDecoder>>>,
}
unsafe impl Send for Stream {}
unsafe impl Sync for Stream {}
struct Lease(Text);
impl Drop for Lease {
    fn drop(&mut self) {
        if let Some(release) = self.0.release {
            unsafe {
                release(self.0.context);
            }
        }
    }
}
impl Stream {
    unsafe fn bytes(&self, input: *const u8, length: usize, start: i32, count: i32)
        -> WriteResult {
        let _lock = self.monitor.enter();
        // Original first byte write initializes both buffers before constructing
        // the REPLACE decoder, even for an empty count. These fields belong to
        // this same LoggingPrintStream, not System or its PrintWriter consumer.
        if (*self.byte_decoder.get()).as_ref().map_or(true, |state| state.decoder.is_none()) {
            // Preserve encoded -> decoded -> decoder partial commits. After a
            // real decoder construction failure, the buffers remain assigned;
            // the next first-write attempt replaces them as Java's null-decoder
            // branch does. There is no successful decoding fallback.
            *self.byte_decoder.get() = Some(Box::new(ByteDecoder {
                encoded: [0; 80], encoded_position: 0, decoded: [0; 80], decoder: None }));
            let decoder = match charset_decoder::Decoder::new_replace(
                b"UTF-8\0".as_ptr().cast()) {
                Ok(decoder) => decoder,
                Err(code) => return original_write(CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Other, format!(
                        "NativeBoundary: selected original CharsetDecoder construction failed ({code})")))),
            };
            (*self.byte_decoder.get()).as_mut().expect("assigned buffers").decoder = Some(decoder);
        }
        let mut start = start;
        let end = start.wrapping_add(count);
        while start < end {
            let state = (*self.byte_decoder.get()).as_mut().expect("initialized decoder");
            let n = (80 - state.encoded_position).min((end - start) as usize);
            // ByteBuffer.put checks the source only where the original loop
            // reaches it; count<=0 does not create a new null/bounds rejection.
            if input.is_null() { return original_write(native_throwable_sdk::null_pointer_failure()); }
            if start < 0 || (start as usize).checked_add(n).map_or(true, |end| end > length) {
                return original_write(native_throwable_sdk::index_out_of_bounds_failure());
            }
            std::ptr::copy_nonoverlapping(input.add(start as usize),
                state.encoded.as_mut_ptr().add(state.encoded_position), n);
            state.encoded_position += n;
            start = start.wrapping_add(n as i32);
            let limit = state.encoded_position as i32;
            let mut position = 0;
            loop {
                let result = state.decoder.as_mut().expect("assigned decoder")
                    .decode(state.encoded.as_ptr(), limit, position,
                    state.decoded.as_mut_ptr(), 80, 0, false);
                position = result.input;
                // Original flip -> builder.append(CharBuffer) -> clear, even
                // when decode produced OVERFLOW. No stream callback spans this
                // short decoder/array borrow.
                (*self.builder.get()).extend_from_slice(&state.decoded[..result.output as usize]);
                if result.kind == 1 { continue; }
                if result.kind >= 4 {
                    return original_write(CallbackFailure::new(std::io::Error::new(
                        std::io::ErrorKind::Other, format!(
                            "NativeBoundary: LoggingPrintStream CharsetDecoder result {}/{}",
                            result.kind, result.detail))));
                }
                break;
            }
            // Original compact retains partial UTF-8 across separate write calls.
            let remaining = limit as usize - position as usize;
            state.encoded.copy_within(position as usize..limit as usize, 0);
            state.encoded_position = remaining;
        }
        completed_write(self.flush(false))
    }
    unsafe fn append(&self, units: *const u16, length: usize) {
        if units.is_null() {
            (*self.builder.get()).extend_from_slice(&[110, 117, 108, 108]);
        } else {
            (*self.builder.get()).extend_from_slice(std::slice::from_raw_parts(units, length));
        }
    }
    fn log(&self, line: &[u16]) {
        let _ = native_log_println::println(self.priority, &self.tag, line);
    }
    unsafe fn substring(&self, start: usize, end: usize) -> Option<Vec<u16>> {
        (&*self.builder.get()).get(start..end).map(|s| s.to_vec())
    }
    unsafe fn flush(&self, completely: bool) -> Result {
        let length = (*self.builder.get()).len();
        let mut start = 0;
        while start < length {
            // Original indexOf searches the CURRENT builder, not a frozen-length slice.
            let next = (&*self.builder.get())
                .get(start..)
                .and_then(|s| s.iter().position(|c| *c == 10))
                .map(|n| start + n);
            let next = match next {
                Some(n) => n,
                None => break,
            };
            let line = match self.substring(start, next) {
                Some(s) => s,
                None => return Result::bounds(start, next, (*self.builder.get()).len()),
            };
            self.log(&line); // No borrow of the mutable builder spans this reentrant call.
            start = next + 1;
        }
        if completely {
            if start < length {
                let line = match self.substring(start, (*self.builder.get()).len()) {
                    Some(s) => s,
                    None => {
                        return Result::bounds(
                            start,
                            (*self.builder.get()).len(),
                            (*self.builder.get()).len(),
                        )
                    }
                };
                self.log(&line);
            }
            (*self.builder.get()).clear();
        } else {
            let end = start.min((*self.builder.get()).len()); // StringBuilder.delete clamps end.
            (*self.builder.get()).drain(..end);
        }
        Result::plain(0)
    }
    unsafe fn text(&self, units: *const u16, length: usize, println: bool) -> Result {
        let _lock = self.monitor.enter();
        if println && !units.is_null() && (*self.builder.get()).is_empty() {
            let input = std::slice::from_raw_parts(units, length);
            let mut start = 0;
            while start < length {
                match input[start..].iter().position(|c| *c == 10) {
                    Some(n) => {
                        self.log(&input[start..start + n]);
                        start += n + 1;
                    }
                    None => break,
                }
            }
            if start < length {
                self.log(&input[start..]);
            }
            // Original optimized println(String) does not clear reentrant builder writes.
            return Result::plain(0);
        }
        self.append(units, length);
        self.flush(println)
    }
    unsafe fn object(&self, context: *const c_void, format: Format, println: bool) -> Result {
        let _lock = self.monitor.enter();
        let formatted = format(context);
        let text = Lease(formatted.text);
        if !formatted.failure.payload.is_null() {
            return Result {
                kind: 2,
                format_code: abi::FormatCode::Complete,
                start: 0,
                end: 0,
                length: 0,
                failure: formatted.failure,
            };
        }
        if formatted.code != abi::FormatCode::Complete {
            let mut result = Result::plain(3);
            result.format_code = formatted.code;
            return result;
        }
        self.append(text.0.units, text.0.length);
        drop(text);
        self.flush(println)
    }
}
/// Creates the original AndroidPrintStream for RuntimeInit's System.out or System.err.
pub(crate) fn output(priority: i32, tag: Vec<u16>) -> native_print_stream_dispatch_abi::Output {
    dispatch::output(Arc::new(Stream {
        monitor: Monitor::new(),
        builder: UnsafeCell::new(Vec::new()),
        priority,
        tag,
        byte_decoder: UnsafeCell::new(None),
    }))
}

// Keep the same actual exception/capability result through StreamEncoder's
// original unchecked catch. The borrowed readout points into this owned capsule.
struct OriginalWriteFailure { _original: CallbackFailure,
    readout: native_throwable_print_abi::BorrowedException }
// API: M:java.io.PrintStream#write(byte[],int,int)
unsafe extern "C" fn release_write_failure(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<OriginalWriteFailure>()));
}
fn original_write(original: CallbackFailure) -> WriteResult {
    let readout = native_throwable_sdk::borrowed_readout(&original)
        .unwrap_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE);
    let mut failure = Box::new(OriginalWriteFailure { _original: original, readout });
    let metadata = (&mut failure.readout as *mut native_throwable_print_abi::BorrowedException).cast();
    let runtime_exception = if failure.readout.context.is_null() { 0 }
        else if failure.readout.operations.runtime_exception { 1 } else { 2 };
    WriteResult { kind: 3, errno: 0, failure: abi::Failure {
        payload: Box::into_raw(failure).cast(), destroy: Some(release_write_failure),
        describe: None, runtime_exception, readout: metadata } }
}
fn completed_write(result: Result) -> WriteResult {
    match result.kind {
        0 => WriteResult::plain(0, 0),
        1 => original_write(native_throwable_sdk::string_index_out_of_bounds_message(Some(
            &format!("start {}, end {}, length {}", result.start, result.end, result.length)
                .to_utf16_vec()))),
        // Byte and flush do not evaluate format callbacks; retaining an actual
        // future formatter payload is preferable to guessing a Throwable class.
        _ => original_write(CallbackFailure::new(StreamCompletion(result))),
    }
}
struct StreamCompletion(Result);
unsafe impl Send for StreamCompletion {}
unsafe impl Sync for StreamCompletion {}
impl std::fmt::Debug for StreamCompletion {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "LoggingPrintStream completion {}", self.0.kind)
    }
}
impl std::fmt::Display for StreamCompletion {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { std::fmt::Debug::fmt(self, out) }
}
impl std::error::Error for StreamCompletion {}
impl Drop for StreamCompletion {
    fn drop(&mut self) { if !self.0.failure.payload.is_null() { unsafe {
        self.0.failure.destroy.expect("same original formatter release")(self.0.failure.payload);
    } } }
}
