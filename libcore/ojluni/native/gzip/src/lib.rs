// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Selected GZIP streams in their original java.util.zip owner.
//! Inflater/Deflater own their original zStreamRef and mature zlib peers. The
//! consumer retains its own Parcel/cache/catch; no stream state enters Framework.
#![allow(missing_docs)]
#[cfg(native_framework_libcore)]
use crate::native_system;
#[cfg(not(native_framework_libcore))]
use native_system_sdk as native_system;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use crate::native_core_oj::native_buffered_output_stream::BufferedOutputStream;
use crate::native_inflater::{InputBytes, OwnedInflater};
use crate::native_inflater_abi::Query;
use native_throwable_text_abi::CatchMembership;
use std::{ffi::{c_char, c_void, CStr}, os::raw::c_ulong, ptr, sync::{Arc, Mutex}};

extern "C" {
    fn crc32(crc: c_ulong, bytes: *const u8, length: u32) -> c_ulong;
    fn native_stack_trace_capture() -> *mut c_void;
}
fn checked(class: &'static str, message: Option<&str>, java_error: bool,
    membership: CatchMembership) -> CallbackFailure {
    use native_throwable_print_abi::{leaf, BorrowedException, LocalExceptionReadout};
    use native_throwable_sdk::{ConstructorResult, ThrowableReference};
    let data = unsafe { leaf::native_throwable_leaf_create(
        native_throwable_text_abi::Description::utf8(class, message)
            .with_catch_membership(membership), native_stack_trace_capture()) };
    unsafe { native_throwable_sdk::constructor_failure(ConstructorResult {
        reference: ThrowableReference { data, retain: leaf::native_throwable_leaf_retain,
            release: leaf::native_throwable_leaf_release, readout: BorrowedException {
                context: data, operations: LocalExceptionReadout { print_no_args: None,
                    describe: Some(leaf::native_throwable_leaf_describe_utf8),
                    print_stack: Some(leaf::native_throwable_leaf_print),
                    leaf_view: Some(leaf::native_throwable_leaf_view),
                    root_view: None, get_cause: None, unknown_host: false, dead_system: false,
                    thread_death: false, runtime_exception: false, java_error } } },
        failure: ptr::null_mut(),
    }) }
}
fn zip(message: Option<&str>) -> CallbackFailure {
    checked("java.util.zip.ZipException", message, false, CatchMembership::Other)
}
fn internal(message: Option<&str>) -> CallbackFailure {
    checked("java.lang.InternalError", message, true, CatchMembership::Other)
}
fn peer_text(message: *const c_char) -> Option<String> {
    if message.is_null() { None }
    else { Some(unsafe { CStr::from_ptr(message) }.to_string_lossy().into_owned()) }
}
struct ReporterFailure(crate::native_close_guard_abi::Failure);
// The installed reporter contract owns thread-safe resident payload/readout operations.
unsafe impl Send for ReporterFailure {}
unsafe impl Sync for ReporterFailure {}
impl std::fmt::Debug for ReporterFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, f)
    }
}
impl std::fmt::Display for ReporterFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Some(describe) = self.0.describe else {
            return f.write_str("CloseGuard reporter has no original Throwable readout");
        };
        let length = unsafe { describe(self.0.payload, ptr::null_mut(), 0) };
        let mut bytes = vec![0; length];
        unsafe { describe(self.0.payload, bytes.as_mut_ptr(), bytes.len()); }
        f.write_str(&String::from_utf8_lossy(&bytes))
    }
}
impl std::error::Error for ReporterFailure {}
impl Drop for ReporterFailure {
    fn drop(&mut self) {
        if !self.0.payload.is_null() { unsafe {
            self.0.destroy.expect("original CloseGuard failure release")(self.0.payload);
        } }
    }
}
fn reporter_failure(failure: crate::native_close_guard_abi::Failure) -> CallbackFailure {
    let owner = ReporterFailure(failure);
    if owner.0.callback_failure.is_null() {
        // Opaque legacy producer stays owned and opaque, never guessed to be a Throwable.
        return CallbackFailure::new(owner);
    }
    // Retain the SAME reporter error before retiring its original returned payload.
    let original = unsafe { CallbackFailure::from_borrowed_handle(owner.0.callback_failure) };
    drop(owner);
    original
}
fn finalize_result(result: Result<i64, CallbackFailure>) {
    if let Err(error) = result {
        // Original Daemons.doFinalize catch: the finalizer's secondary failure is
        // logged, never substituted for the construction/close exception in flight.
        let message: Vec<u16> = "Uncaught exception thrown by finalizer".to_utf16_vec();
        if let Some(readout) = native_throwable_sdk::borrowed_readout(&error) {
            let _ = unsafe { native_system::log_error_with_exception(&message, readout) };
        } else {
            // A legacy Native producer supplies no Throwable: keep that boundary explicit.
            native_system::log_error_record(
                &"Native finalizer error has no original Throwable readout".to_utf16_vec());
        }
    }
}
fn inflater_value(result: crate::native_inflater_abi::Result) -> Result<i64, CallbackFailure> {
    let message = peer_text(result.message);
    match result.code {
        0 => Ok(result.value),
        1 => Err(native_throwable_sdk::null_pointer_message(None)),
        2 => Err(native_throwable_sdk::array_index_out_of_bounds_message(None)),
        3 => Err(native_throwable_sdk::null_pointer_message(
            message.as_ref().map(|message| message.to_utf16_vec()).as_deref())),
        // InflaterInputStream catches DataFormatException and constructs ZipException
        // with its nullable message, without assigning the DataFormat object as cause.
        4 => {
            let original = checked("java.util.zip.DataFormatException",
                message.as_deref(), false, CatchMembership::Other);
            if !native_throwable_sdk::borrowed_readout(&original)
                .map_or(false, |readout| !readout.operations.java_error) { return Err(original); }
            let wrapped = zip(Some(message.as_deref().unwrap_or("Invalid ZLIB data format")));
            drop(original);
            Err(wrapped)
        },
        5 => Err(native_throwable_sdk::out_of_memory_failure()),
        6 => Err(internal(message.as_deref())),
        7 => Err(reporter_failure(result.failure)),
        _ => Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
            "GZIP Inflater returned an unavailable original outcome"))),
    }
}
fn deflater_value(result: crate::native_deflater::Outcome) -> Result<i64, CallbackFailure> {
    let message = peer_text(result.message);
    match result.code {
        0 => Ok(result.value),
        1 => Err(native_throwable_sdk::out_of_memory_failure()),
        2 => Err(native_throwable_sdk::illegal_argument_message(
            message.as_ref().map(|message| message.to_utf16_vec()).as_deref())),
        3 => Err(internal(message.as_deref())),
        4 => Err(native_throwable_sdk::null_pointer_message(Some(
            &"Deflater has been closed".to_utf16_vec()))),
        // The x86/x64 boot-profiled Deflater.end monitor-enter calls ART's
        // quick lock entry, whose null check precedes any guard.close/end work.
        5 => Err(native_throwable_sdk::null_pointer_message(Some(
            &"Null reference used for synchronization (monitor-enter)".to_utf16_vec()))),
        7 => Err(reporter_failure(result.failure)),
        8 => Err(native_throwable_sdk::array_index_out_of_bounds_message(None)),
        _ => Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
            "GZIP Deflater returned an unavailable original outcome"))),
    }
}
fn zeros(size: usize) -> Result<Vec<u8>, CallbackFailure> {
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(size).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    bytes.resize(size, 0); Ok(bytes)
}
fn crc(previous: u32, bytes: &[u8]) -> u32 {
    // zlib's uLong is u32 on Android x86 and u64 on Android x86_64. This one
    // cross-ABI conversion deliberately retains the original low 32 bits.
    #[allow(clippy::unnecessary_cast)]
    unsafe { crc32(previous as c_ulong, bytes.as_ptr(), bytes.len() as u32) as u32 }
}
fn close_result<T>(body: Result<T, CallbackFailure>, close: Result<(), CallbackFailure>)
    -> Result<T, CallbackFailure> {
    match (body, close) {
        (Ok(value), Ok(())) => Ok(value),
        (Ok(_), Err(close)) => Err(close),
        (Err(primary), Ok(())) => Err(primary),
        (Err(primary), Err(close)) => {
            let readout = native_throwable_sdk::borrowed_readout(&primary)
                .ok_or_else(|| primary.clone())?;
            let cause = native_throwable_sdk::retained_cause(&close)
                .ok_or_else(|| primary.clone())?;
            unsafe { native_throwable_sdk::add_suppressed(readout, cause) }?;
            Err(primary)
        },
    }
}

/// Original GZIPInputStream over this same ByteArrayInputStream byte[].
pub struct GZIPInputStream {
    input: Arc<Vec<u8>>, cursor: usize,
    inf: OwnedInflater,
    buffer: Arc<InputBytes>, buffer_length: usize, buffered_end: usize,
    crc: u32, eos: bool, closed: bool,
}
impl GZIPInputStream {
    pub fn new(input: Arc<Vec<u8>>) -> Result<Self, CallbackFailure> {
        let (inf, result) = OwnedInflater::new(true);
        if let Err(error) = inflater_value(result) {
            // Partial construction still finalizes the original Inflater. A warn failure
            // skips end and is logged by the original catch without replacing this error.
            finalize_result(inflater_value(inf.finalize())); return Err(error);
        }
        let buffer = match zeros(512) {
            Ok(buffer) => buffer,
            Err(error) => { finalize_result(inflater_value(inf.finalize())); return Err(error); },
        };
        let mut stream = Self { input, cursor: 0, inf,
            buffer: Arc::new(InputBytes::new(buffer)), buffer_length: 0, buffered_end: 0,
            crc: 0, eos: false, closed: false };
        // GZIPInputStream constructor catches Exception and ends inf before rethrow.
        // An Error bypasses this catch, then retires through the original finalizer below.
        if let Err(error) = stream.read_header() {
            if !native_throwable_sdk::borrowed_readout(&error)
                .map_or(false, |readout| !readout.operations.java_error) { return Err(error); }
            let ended = inflater_value(stream.inf.end()).map(|_| ());
            stream.closed = true;
            return match ended { Err(end) => Err(end), Ok(()) => Err(error) };
        }
        Ok(stream)
    }
    fn ensure_open(&self) -> Result<(), CallbackFailure> {
        if self.closed { Err(native_throwable_sdk::io_message(Some(
            &"Stream closed".to_utf16_vec()))) } else { Ok(()) }
    }
    fn byte(&mut self) -> Result<u8, CallbackFailure> {
        let value = self.input.get(self.cursor).copied()
            .ok_or_else(native_throwable_sdk::eof_failure)?;
        self.cursor += 1; Ok(value)
    }
    fn ushort(&mut self) -> Result<u16, CallbackFailure> {
        let low = self.byte()?; Ok(u16::from(low) | (u16::from(self.byte()?) << 8))
    }
    fn uint(&mut self) -> Result<u32, CallbackFailure> {
        let low = self.ushort()?; Ok(u32::from(low) | (u32::from(self.ushort()?) << 16))
    }
    fn read_header(&mut self) -> Result<usize, CallbackFailure> {
        let start = self.cursor;
        if self.ushort()? != 0x8b1f { return Err(zip(Some("Not in GZIP format"))); }
        if self.byte()? != 8 { return Err(zip(Some("Unsupported compression method"))); }
        let flags = self.byte()?;
        for _ in 0..6 { self.byte()?; }
        if flags & 4 != 0 {
            let count = self.ushort()?;
            for _ in 0..count { self.byte()?; }
        }
        for flag in [8, 16] {
            if flags & flag != 0 { while self.byte()? != 0 {} }
        }
        if flags & 2 != 0 {
            let expected = crc(0, &self.input[start..self.cursor]) as u16;
            if self.ushort()? != expected { return Err(zip(Some("Corrupt GZIP header"))); }
        }
        self.crc = 0; Ok(self.cursor - start)
    }
    fn fill(&mut self) -> Result<(), CallbackFailure> {
        if self.cursor == self.input.len() {
            return Err(checked("java.io.EOFException", Some("Unexpected end of ZLIB input stream"),
                false, CatchMembership::Other));
        }
        let length = (self.input.len() - self.cursor).min(512);
        // Same resident buf is filled only between zsRef operations; no inflater
        // invocation borrows these bytes while this stream writes them.
        unsafe { self.buffer.fill(&self.input[self.cursor..self.cursor + length]) };
        self.cursor += length; self.buffered_end = self.cursor; self.buffer_length = length;
        inflater_value(self.inf.set_input(Arc::clone(&self.buffer), 0, length as i32))?;
        Ok(())
    }
    fn read_trailer(&mut self) -> Result<bool, CallbackFailure> {
        let remaining = inflater_value(self.inf.query(Query::Remaining))? as usize;
        // SequenceInputStream first reads the same buf remainder, then this.in.
        // For this byte-array reader those bytes retain their original source order.
        self.cursor = self.buffered_end - remaining;
        if self.uint()? != self.crc
            || self.uint()? != inflater_value(self.inf.query(Query::BytesWritten))? as u32 {
            return Err(zip(Some("Corrupt GZIP trailer")));
        }
        // Reading the 8-byte trailer may have crossed the old fill's remainder and
        // consumed this.in. available() sees its ACTUAL advanced cursor, not that fill end.
        if self.buffered_end.max(self.cursor) < self.input.len() || remaining > 26 {
            let header_size = match self.read_header() {
                Ok(size) => size,
                // Only the actual read_header producers are ZipException/EOFException.
                // Their constructor's Error/unknown failure is not the IOException catch.
                Err(error) if native_throwable_sdk::borrowed_readout(&error)
                    .map_or(false, |readout| !readout.operations.java_error)
                    && native_throwable_sdk::has_catch_membership(
                        &error, CatchMembership::Other) => return Ok(true),
                Err(error) => return Err(error),
            };
            let consumed = 8 + header_size;
            inflater_value(self.inf.reset())?;
            if remaining > consumed {
                inflater_value(self.inf.set_input(Arc::clone(&self.buffer),
                    (self.buffer_length - remaining + consumed) as i32,
                    (remaining - consumed) as i32))?;
                self.cursor = self.buffered_end;
            }
            Ok(false)
        } else { Ok(true) }
    }
    pub fn read(&mut self, output: &mut [u8]) -> Result<i32, CallbackFailure> {
        self.ensure_open()?;
        if self.eos { return Ok(-1); }
        if output.is_empty() { return Ok(0); }
        loop {
            let count = inflater_value(self.inf.inflate(output))? as usize;
            if count != 0 {
                self.crc = crc(self.crc, &output[..count]);
                return Ok(count as i32);
            }
            // Same short-circuit queries and separate zsRef locks as the original.
            if inflater_value(self.inf.query(Query::Finished))? != 0
                || inflater_value(self.inf.query(Query::NeedsDictionary))? != 0 {
                if self.read_trailer()? { self.eos = true; return Ok(-1); }
            } else if inflater_value(self.inf.query(Query::NeedsInput))? != 0 {
                self.fill()?;
            }
        }
    }
    pub fn close(&mut self) -> Result<(), CallbackFailure> {
        if !self.closed {
            inflater_value(self.inf.end())?;
            self.eos = true; self.closed = true;
        }
        Ok(())
    }
    pub fn close_result<T>(&mut self, body: Result<T, CallbackFailure>) -> Result<T, CallbackFailure> {
        close_result(body, self.close())
    }
}
impl Drop for GZIPInputStream {
    fn drop(&mut self) {
        // Explicit close carries its original error. Unclosed/partial streams run the
        // original guard warning before end, including when a reporter failure skips end.
        if !self.closed { finalize_result(inflater_value(self.inf.finalize())); }
    }
}

// Only the two selected original mOut implementations participate in this
// private dispatch. The compressor is non-generic and remains in this Core owner.
trait Output {
    fn write(&mut self, bytes: &[u8]) -> Result<(), CallbackFailure>;
    fn close(&mut self) -> Result<(), CallbackFailure>;
}
impl Output for Vec<u8> {
    fn write(&mut self, bytes: &[u8]) -> Result<(), CallbackFailure> {
        self.try_reserve(bytes.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        self.extend_from_slice(bytes); Ok(())
    }
    fn close(&mut self) -> Result<(), CallbackFailure> { Ok(()) }
}
fn output_failure(error: native_file_path_client::Failure) -> CallbackFailure {
    match error.into_policy_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(error) => CallbackFailure::new(error),
    }
}
impl Output for BufferedOutputStream {
    fn write(&mut self, bytes: &[u8]) -> Result<(), CallbackFailure> {
        BufferedOutputStream::write(self, bytes).map_err(output_failure)
    }
    fn close(&mut self) -> Result<(), CallbackFailure> {
        BufferedOutputStream::close(self).map_err(|error| {
            let primary = output_failure(error.primary);
            if let Some(suppressed) = error.suppressed {
                // BufferedOutputStream's own original close/flush primary is
                // retained; this is not GZIP's enclosing try-with-resources.
                close_result::<()>(Err(primary), Err(output_failure(suppressed)))
                    .expect_err("two original close failures")
            } else { primary }
        })
    }
}
const HEADER: &[u8] = &[0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0];
// Original DeflaterOutputStream/GZIPOutputStream fields, shared by both mOut
// shapes. No compressed-output snapshot is stored for a streaming File sink.
struct OutputState {
    def: crate::native_deflater::Deflater, buffer: Vec<u8>, crc: u32, closed: bool,
}
impl OutputState {
    fn new() -> Result<Self, CallbackFailure> {
        let (def, result) = crate::native_deflater::Deflater::new();
        if let Err(error) = deflater_value(result) {
            finalize_result(deflater_value(def.finalize())); return Err(error);
        }
        let buffer = match zeros(512) {
            Ok(buffer) => buffer,
            Err(error) => { finalize_result(deflater_value(def.finalize())); return Err(error); },
        };
        Ok(Self { def, buffer, crc: 0, closed: false })
    }
    fn check_write(&self) -> Result<(), CallbackFailure> {
        if self.def.finished() { return Err(native_throwable_sdk::io_message(Some(
            &"write beyond end of stream".to_utf16_vec()))); }
        Ok(())
    }
    fn drain(&mut self, output: &mut dyn Output) -> Result<(), CallbackFailure> {
        while !self.def.needs_input() {
            // Android DeflaterOutputStream.deflate drains all available output,
            // including after the last input byte was consumed.
            loop {
                let count = deflater_value(self.def.deflate(&mut self.buffer))? as usize;
                if count == 0 { break; }
                output.write(&self.buffer[..count])?;
            }
        }
        Ok(())
    }
    fn write_bytes(&mut self, bytes: Arc<Vec<u8>>, output: &mut dyn Output)
        -> Result<(), CallbackFailure> {
        self.check_write()?;
        if bytes.is_empty() { return Ok(()); }
        self.def.set_input(Arc::clone(&bytes));
        self.drain(output)?;
        self.crc = crc(self.crc, &bytes); Ok(())
    }
    fn write_buffer(&mut self, bytes: Arc<Mutex<Vec<u8>>>, offset: i32, length: i32,
        output: &mut dyn Output) -> Result<(), CallbackFailure> {
        // DeflaterOutputStream checks finished before the array bounds and zero
        // length gates. Neither an invalid range nor zero installs new input.
        self.check_write()?;
        let range = offset.checked_add(length);
        let size = bytes.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).len();
        if offset < 0 || length < 0 || range.map_or(true, |end| end as usize > size) {
            return Err(native_throwable_sdk::index_out_of_bounds_message(None));
        }
        if length == 0 { return Ok(()); }
        deflater_value(self.def.set_input_buffer(Arc::clone(&bytes), offset, length))?;
        self.drain(output)?;
        // GZIP updates CRC only after every selected output write succeeded.
        // No array borrow spans deflate or the File/policy callbacks above.
        let input = bytes.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let range = offset as usize..range.expect("checked original array range") as usize;
        let input = input.get(range)
            .ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds_message(None))?;
        self.crc = crc(self.crc, input); Ok(())
    }
    fn finish(&mut self, output: &mut dyn Output) -> Result<(), CallbackFailure> {
        if self.def.finished() { return Ok(()); }
        self.def.finish();
        while !self.def.finished() {
            let count = deflater_value(self.def.deflate(&mut self.buffer))? as usize;
            if self.def.finished() && count <= 504 {
                self.buffer[count..count + 4].copy_from_slice(&self.crc.to_le_bytes());
                let total = deflater_value(self.def.total_in())? as u32;
                self.buffer[count + 4..count + 8].copy_from_slice(&total.to_le_bytes());
                return output.write(&self.buffer[..count + 8]);
            }
            if count > 0 { output.write(&self.buffer[..count])?; }
        }
        let mut trailer = [0; 8];
        trailer[..4].copy_from_slice(&self.crc.to_le_bytes());
        trailer[4..].copy_from_slice(&(deflater_value(self.def.total_in())? as u32).to_le_bytes());
        output.write(&trailer)
    }
    fn close(&mut self, output: &mut dyn Output) -> Result<(), CallbackFailure> {
        if self.closed { return Ok(()); }
        // Original sequential close: finish failure skips end/out.close; end
        // failure skips out.close; a failed out.close does not commit closed.
        self.finish(output)?;
        deflater_value(self.def.end())?;
        output.close()?;
        self.closed = true; Ok(())
    }
}
impl Drop for OutputState {
    fn drop(&mut self) {
        if !self.closed { finalize_result(deflater_value(self.def.finalize())); }
    }
}

/// Original GZIPOutputStream and its ByteArrayOutputStream backing storage.
pub struct GZIPOutputStream { state: OutputState, output: Vec<u8> }
impl GZIPOutputStream {
    pub fn new() -> Result<Self, CallbackFailure> {
        // Original resultStream constructor precedes the GZIP/Deflater constructor.
        let mut output = Vec::new();
        output.try_reserve_exact(32).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        let mut stream = Self { state: OutputState::new()?, output };
        Output::write(&mut stream.output, HEADER)?;
        Ok(stream)
    }
    pub fn write(&mut self, bytes: Arc<Vec<u8>>) -> Result<(), CallbackFailure> {
        self.state.write_bytes(bytes, &mut self.output)
    }
    pub fn finish(&mut self) -> Result<(), CallbackFailure> { self.state.finish(&mut self.output) }
    pub fn to_byte_array(&self) -> Result<Vec<u8>, CallbackFailure> {
        let mut result = Vec::new();
        result.try_reserve_exact(self.output.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        result.extend_from_slice(&self.output); Ok(result)
    }
    pub fn close(&mut self) -> Result<(), CallbackFailure> { self.state.close(&mut self.output) }
    pub fn close_result<T>(&mut self, body: Result<T, CallbackFailure>) -> Result<T, CallbackFailure> {
        close_result(body, self.close())
    }
}

/// Original GZIPOutputStream over the same already-constructed BufferedOutputStream.
/// This Core owner writes each compressed block to the original sink immediately.
pub struct StreamingGZIPOutputStream {
    state: OutputState, output: BufferedOutputStream,
}
impl StreamingGZIPOutputStream {
    /// Constructs the default 512-byte, non-sync-flush stream and writes its header
    /// at the original constructor point. Failure does not explicitly close mOut.
    pub fn new(output: BufferedOutputStream)
        -> Result<Self, CallbackFailure> {
        let mut stream = Self { state: OutputState::new()?, output };
        Output::write(&mut stream.output, HEADER)?;
        Ok(stream)
    }
    /// Compresses the same array range; the caller ends its read borrow first and
    /// preserves the array length. Deflater retains this array until setInput/end.
    pub fn write(&mut self, bytes: Arc<Mutex<Vec<u8>>>, offset: i32, length: i32)
        -> Result<(), CallbackFailure> { self.state.write_buffer(bytes, offset, length, &mut self.output) }
    /// Writes the original CRC/ISIZE trailer without closing the underlying stream.
    pub fn finish(&mut self) -> Result<(), CallbackFailure> { self.state.finish(&mut self.output) }
    /// Original sequential, successful-once close; failed prefixes are retained.
    pub fn close(&mut self) -> Result<(), CallbackFailure> { self.state.close(&mut self.output) }
    /// Original try-with-resources primary/suppressed relation for this stream.
    pub fn close_result<T>(&mut self, body: Result<T, CallbackFailure>) -> Result<T, CallbackFailure> {
        close_result(body, self.close())
    }
}
