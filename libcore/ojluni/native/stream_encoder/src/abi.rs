// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! OutputStreamWriter delegates these operations to its original StreamEncoder owner.
#![allow(missing_docs)]
use std::ffi::{c_char, c_void};
pub use native_io_utils_output_abi::WriteResult;
#[repr(C)]
pub struct StreamResult {
    // 0 success, 1 original output failure, 2 coder result,
    // 3 original unchecked codec Throwable, owned by output.failure.
    pub kind: i32,
    pub coder_kind: i32,
    pub detail: i32,
    pub output: WriteResult,
}
impl StreamResult {
    pub fn success() -> Self { Self { kind: 0, coder_kind: 0, detail: 0,
        output: WriteResult::plain(0, 0) } }
    pub fn output(output: WriteResult) -> Self { Self { kind: if output.kind == 0 { 0 } else { 1 },
        coder_kind: 0, detail: 0, output } }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Output {
    // Borrowed containing stream; it outlives this encoder and every callback. In PrintStream
    // this is the original back-reference to itself, NOT a second reference-counted owner cycle.
    pub context: *const c_void,
    pub write: unsafe extern "C" fn(*const c_void, *const u8, i32) -> WriteResult,
    pub flush: unsafe extern "C" fn(*const c_void) -> WriteResult,
    pub close: unsafe extern "C" fn(*const c_void) -> WriteResult,
}
extern "C" {
    // name is ICU-canonical; null selects Android's invariant Charset.defaultCharset=UTF-8.
    pub fn native_stream_encoder_create(output: Output, name: *const c_char,
        error: *mut StreamResult) -> *const c_void;
    pub fn native_stream_encoder_retain(stream: *const c_void);
    pub fn native_stream_encoder_release(stream: *const c_void);
    pub fn native_stream_encoder_write(stream: *const c_void, input: *const u16,
        length: i32, offset: i32, count: i32) -> StreamResult;
    pub fn native_stream_encoder_flush_buffer(stream: *const c_void) -> StreamResult;
    pub fn native_stream_encoder_flush(stream: *const c_void) -> StreamResult;
    pub fn native_stream_encoder_close(stream: *const c_void) -> StreamResult;
    // BufferedWriter's lock is the same OutputStreamWriter monitor used by StreamEncoder.
    // Acquisition must be paired on the same thread; stream remains borrowed until exit.
    pub fn native_stream_encoder_enter(stream: *const c_void) -> *mut c_void;
    pub fn native_stream_encoder_exit(guard: *mut c_void);
}

#[repr(C)]
pub struct CloseResult {
    pub primary: StreamResult,
    // Original try-with-resources keeps the flush failure primary and attaches a distinct
    // close failure as suppressed. Each returned original payload is owned exactly once.
    pub suppressed: StreamResult,
}
/// Legacy BufferedWriter transport for the reference provider.
pub mod buffered_writer {
    use super::{CloseResult, StreamResult};
    use std::ffi::c_void;
    extern "C" {
        // Borrows the shared StreamEncoder of the original OutputStreamWriter, retaining its
        // monitor identity even after BufferedWriter.out becomes null (Writer.lock still holds it).
        pub fn native_buffered_writer_create(encoder: *const c_void) -> *const c_void;
        pub fn native_buffered_writer_retain(writer: *const c_void);
        pub fn native_buffered_writer_release(writer: *const c_void);
        // A complete non-null original String, borrowed UTF-16, not the char[] bypass overload.
        pub fn native_buffered_writer_write_string(writer: *const c_void,
            units: *const u16, length: i32) -> StreamResult;
        pub fn native_buffered_writer_flush_buffer(writer: *const c_void) -> StreamResult;
        pub fn native_buffered_writer_close(writer: *const c_void) -> CloseResult;
    }
}
