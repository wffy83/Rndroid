// Copyright (C) 2013 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! FastPrintWriter.java, all live constructors, buffering, print/write, error and close paths.
//! DummyWriter is the private recursive lock only: no operation delegates to its throwing
//! bodies. The unused private initEncoder(String) has no caller; defaultCharset is UTF-8.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use native_core_oj::{
    native_charset_encoder::{Encoder, Error as EncoderError},
    native_print_writer::{
        self as print_writer,
        writer::{CharArray, WriteError, WriteResult, Writer as OriginalWriter, WriterBase},
    },
    native_throwable_sdk as throwable,
};
#[cfg(not(native_framework_libcore))]
use native_file_output_stream_abi as fos;
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_file_output_stream::{Error as FileError, FileOutputStream};
#[cfg(not(native_framework_libcore))]
use native_file_output_stream_client::{Error as FileError, FileOutputStream};
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use super::StringWriter;
use native_throwable_print_abi as p;
use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
};

/// The original android.util.Printer callback, invoked on the caller's thread.
pub trait Printer {
    fn println(&self, text: &[u16]) -> Result<(), CallbackFailure>;
}
enum Sink<'a> {
    String(&'a StringWriter),
    Writer(&'a dyn OriginalWriter),
    Output(FileOutputStream),
    Printer(&'a dyn Printer),
}
struct Bytes {
    data: Vec<u8>,
    position: i32,
    limit: i32,
}
struct Separator(crate::native_properties_abi::Value);
impl Separator {
    fn units(&self) -> Result<&[u16], CallbackFailure> {
        if self.0.reference.is_null() {
            return Err(throwable::null_pointer_failure());
        }
        Ok(if self.0.length == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(self.0.units, self.0.length) }
        })
    }
}
impl Drop for Separator {
    fn drop(&mut self) {
        unsafe {
            crate::native_properties_abi::native_properties_value_release(std::mem::replace(
                &mut self.0,
                crate::native_properties_abi::Value {
                    units: std::ptr::null(),
                    length: 0,
                    reference: std::ptr::null(),
                },
            ));
        }
    }
}
fn encoded_failure(error: EncoderError) -> CallbackFailure {
    throwable::callback_failure_from_print_completion(p::CallResult::Format(error.into_original()))
}
fn file_failure(error: FileError) -> CallbackFailure {
    match error.into_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(error) => CallbackFailure::new(error),
    }
}

/// Original FastPrintWriter, in the same Framework product as Log/Slog.
/// Holding table:
/// - base / member / original object's Throwable-print monitor/cache / final writer drop.
/// - lock / member / original DummyWriter's recursive Writer.lock / final writer drop.
/// - text / member, externally shareable physical char[] / buffered characters / last array holder.
/// - bytes,encoder / member / original output byte buffer and ICU encoder / final writer drop.
/// - sink / synchronous borrow (Writer/Printer/StringWriter) or member (FileOutputStream) /
///   same original output target / writer drop; explicit close is separate from reference release.
/// - separator / member / System.lineSeparator constructor snapshot / writer drop.
/// Reentrant callbacks receive the same char[]; no RefCell or primitive-array loan spans them.
/// As in the original, close neither clears targets nor sets a closed flag, and Drop never flushes.
pub struct FastPrintWriter<'a> {
    base: WriterBase,
    lock: Monitor,
    text: CharArray,
    position: Cell<i32>,
    bytes: RefCell<Option<Bytes>>,
    encoder: RefCell<Encoder>,
    sink: Sink<'a>,
    auto_flush: bool,
    separator: Separator,
    io_error: Cell<bool>,
}
/// Existing OutputStream consumer name, with the same complete implementation.
pub type OutputFastPrintWriter = FastPrintWriter<'static>;
impl<'a> FastPrintWriter<'a> {
    fn create(sink: Sink<'a>, auto_flush: bool, length: i32) -> Result<Self, CallbackFailure> {
        let text = CharArray::new(length)?;
        let bytes = if matches!(sink, Sink::Output(_)) {
            let mut data = Vec::new();
            data.try_reserve_exact(length as usize)
                .map_err(|_| throwable::out_of_memory_failure())?;
            data.resize(length as usize, 0);
            Some(Bytes {
                data,
                position: 0,
                limit: length,
            })
        } else {
            None
        };
        let separator =
            Separator(unsafe { crate::native_system_property_object_abi::native_system_line_separator() });
        let encoder =
            Encoder::new(c"UTF-8").map_err(encoded_failure)?;
        Ok(Self {
            base: WriterBase::new(),
            lock: Monitor::new(),
            text,
            position: Cell::new(0),
            bytes: RefCell::new(bytes),
            encoder: RefCell::new(encoder),
            sink,
            auto_flush,
            separator,
            io_error: Cell::new(false),
        })
    }
    /// Existing StringWriter constructor shape, sharing the full Writer implementation.
    #[allow(clippy::result_large_err)]
    pub fn new(
        out: &'a StringWriter,
        auto_flush: bool,
        length: usize,
    ) -> Result<Self, p::CallResult> {
        let length = i32::try_from(length)
            .map_err(|_| p::CallResult::FormatCode(p::FormatCode::Allocation))?;
        Self::create(Sink::String(out), auto_flush, length)
            .map_err(throwable::print_completion_from_callback_failure)
    }
    /// Original Writer constructor overloads use 8192 and false by default.
    pub fn from_writer(
        out: Option<&'a dyn OriginalWriter>,
        auto_flush: bool,
        length: i32,
    ) -> Result<Self, CallbackFailure> {
        let out = out.ok_or_else(|| throwable::null_pointer_message(Some(&units("wr is null"))))?;
        Self::create(Sink::Writer(out), auto_flush, length)
    }
    pub fn writer(out: Option<&'a dyn OriginalWriter>) -> Result<Self, CallbackFailure> {
        Self::from_writer(out, false, 8192)
    }
    pub fn writer_auto_flush(
        out: Option<&'a dyn OriginalWriter>,
        auto_flush: bool,
    ) -> Result<Self, CallbackFailure> {
        Self::from_writer(out, auto_flush, 8192)
    }
    /// Original single-argument OutputStream constructor, false/8192.
    pub fn output(out: Option<FileOutputStream>) -> Result<OutputFastPrintWriter, CallbackFailure> {
        Self::from_output(out, false, 8192)
    }
    /// Original OutputStream constructor defaults; FileOutputStream is the actual consumer.
    pub fn new_output(
        out: Option<FileOutputStream>,
        auto_flush: bool,
    ) -> Result<OutputFastPrintWriter, CallbackFailure> {
        Self::from_output(out, auto_flush, 8192)
    }
    pub fn from_output(
        out: Option<FileOutputStream>,
        auto_flush: bool,
        length: i32,
    ) -> Result<OutputFastPrintWriter, CallbackFailure> {
        let out =
            out.ok_or_else(|| throwable::null_pointer_message(Some(&units("out is null"))))?;
        FastPrintWriter::create(Sink::Output(out), auto_flush, length)
    }
    /// Original Printer constructors always enable autoFlush; the default buffer is 512.
    pub fn from_printer(
        out: Option<&'a dyn Printer>,
        length: i32,
    ) -> Result<Self, CallbackFailure> {
        let out = out.ok_or_else(|| throwable::null_pointer_message(Some(&units("pr is null"))))?;
        Self::create(Sink::Printer(out), true, length)
    }
    pub fn printer(out: Option<&'a dyn Printer>) -> Result<Self, CallbackFailure> {
        Self::from_printer(out, 512)
    }
    fn caught(&self, result: Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
        match result {
            Err(error)
                if throwable::has_catch_membership(
                    &error,
                    throwable::CatchMembership::IOException,
                ) =>
            {
                let readout =
                    throwable::borrowed_readout(&error).expect("IOException producer readout");
                unsafe {
                    crate::native_log_lines::write_exception_utf16(
                        0,
                        5,
                        &units("FastPrintWriter"),
                        &units("Write failure"),
                        readout,
                    )
                }
                .map_err(throwable::callback_failure_from_print_completion)?;
                // A failing Log.w skips setError exactly as in the source.
                self.set_error();
                Ok(())
            }
            result => result,
        }
    }
    fn flush_bytes_locked(&self) -> Result<(), CallbackFailure> {
        if self.io_error.get() {
            return Ok(());
        }
        let (pointer, count, length) = {
            let mut slot = self.bytes.borrow_mut();
            let bytes = slot.as_mut().expect("OutputStream owns byte buffer");
            let count = bytes.position;
            if count <= 0 {
                return Ok(());
            }
            bytes.limit = count;
            bytes.position = 0; // flip before the real write.
            (bytes.data.as_ptr(), count, bytes.data.len())
        };
        let Sink::Output(output) = &self.sink else {
            unreachable!("output encoder branch");
        };
        // No byte-array/encoder loan crosses the actual output/policy callback.
        FileError::written(unsafe {
            #[cfg(native_framework_libcore)]
            { output.write_raw(pointer, length, 0, count) }
            #[cfg(not(native_framework_libcore))]
            { fos::native_file_output_stream_write(output.as_raw(), pointer, length, 0, count) }
        })
        .map_err(file_failure)?;
        let mut slot = self.bytes.borrow_mut();
        let bytes = slot.as_mut().unwrap();
        bytes.position = 0;
        bytes.limit = bytes.data.len() as i32;
        Ok(())
    }
    fn encode(
        &self,
        length: i32,
        input: i32,
    ) -> Result<native_core_oj::native_charset_encoder::CoderResult, CallbackFailure> {
        let result = self.text.with_units(|text| {
            let mut encoder = self.encoder.borrow_mut();
            let mut slot = self.bytes.borrow_mut();
            let bytes = slot.as_mut().unwrap();
            let result = unsafe {
                encoder.encode_data(
                    text.as_ptr(),
                    length,
                    input,
                    bytes.data.as_mut_ptr(),
                    bytes.limit,
                    bytes.position,
                    true,
                )
            };
            bytes.position = match &result {
                Ok(result) => result.output,
                Err(error) => error.result.output,
            };
            result
        });
        // Error construction may call out; finish only after all loans/array locks ended.
        result.map_err(|error| encoded_failure(error.finish().error))
    }
    fn flush_locked(&self) -> Result<(), CallbackFailure> {
        let count = self.position.get();
        if count <= 0 {
            return Ok(());
        }
        match &self.sink {
            Sink::Output(_) => {
                let mut result = self.encode(count, 0)?;
                while !self.io_error.get() {
                    if matches!(result.kind, 2 | 3) {
                        return Err(throwable::io_message(Some(&units(&format!(
                            "{}[{}]",
                            if result.kind == 2 {
                                "MALFORMED"
                            } else {
                                "UNMAPPABLE"
                            },
                            result.detail
                        )))));
                    }
                    if result.kind != 1 {
                        break;
                    }
                    self.flush_bytes_locked()?;
                    result = self.encode(count, result.input)?;
                }
                if !self.io_error.get() {
                    self.flush_bytes_locked()?;
                }
                // FileOutputStream inherits OutputStream.flush: no fsync or extra operation.
            }
            Sink::String(out) if !self.io_error.get() => {
                let success = self.text.with_units(|text| out.write_units(&text[..count as usize]));
                if !success {
                    return Err(throwable::out_of_memory_failure());
                }
            }
            Sink::Writer(out) if !self.io_error.get() => {
                out.write_chars(Some(&self.text), 0, count)
                    .map_err(WriteError::into_original)?;
                out.flush().map_err(WriteError::into_original)?;
            }
            Sink::Printer(out) => {
                let separator = self.separator.units()?;
                let mut remove = 0;
                let limit = (separator.len() as i32).min(self.position.get());
                while remove < limit
                    && self.text.get(self.position.get() - 1 - remove)?
                        == separator[separator.len() - 1 - remove as usize]
                {
                    remove += 1;
                }
                let length = if remove >= self.position.get() {
                    0
                } else {
                    self.position.get() - remove
                };
                let text = self.text.snapshot(0, length)?;
                out.println(&text)?;
            }
            _ => {}
        }
        self.position.set(0);
        Ok(())
    }
    fn append_source(
        &self,
        source: Source<'_>,
        mut off: i32,
        len: i32,
    ) -> Result<(), CallbackFailure> {
        let limit = self.text.len();
        if len > limit {
            let end = off.wrapping_add(len);
            while off < end {
                let next = off.wrapping_add(limit);
                self.append_source(
                    source,
                    off,
                    if next < end {
                        limit
                    } else {
                        end.wrapping_sub(off)
                    },
                )?;
                off = next;
            }
            return Ok(());
        }
        let mut position = self.position.get();
        if position.wrapping_add(len) > limit {
            self.flush_locked()?;
            position = self.position.get();
        }
        match source {
            Source::String(text) => {
                self.text
                    .copy_string(position, text, off, off.wrapping_add(len))?
            }
            Source::Array(array) => self.text.copy_from(position, array, off, len)?,
        }
        self.position.set(position.wrapping_add(len));
        Ok(())
    }
    pub fn print(&self, text: Option<&[u16]>) -> Result<(), CallbackFailure> {
        let text = text.unwrap_or(&[110, 117, 108, 108]);
        let _lock = self.lock.enter();
        self.caught(self.append_source(Source::String(Some(text)), 0, text.len() as i32))
    }
    pub fn print_char(&self, value: u16) -> Result<(), CallbackFailure> {
        let _lock = self.lock.enter();
        let result = (|| {
            let mut pos = self.position.get();
            if pos >= self.text.len().wrapping_sub(1) {
                self.flush_locked()?;
                pos = self.position.get();
            }
            self.text.set(pos, value)?;
            self.position.set(pos.wrapping_add(1));
            Ok(())
        })();
        self.caught(result)
    }
    pub fn print_chars(&self, chars: Option<&CharArray>) -> Result<(), CallbackFailure> {
        let _lock = self.lock.enter();
        let chars = chars.ok_or_else(throwable::null_pointer_failure)?;
        self.caught(self.append_source(Source::Array(Some(chars)), 0, chars.len()))
    }
    pub fn print_int(&self, value: i32) -> Result<(), CallbackFailure> {
        if value == 0 {
            self.print(Some(&[48]))
        } else {
            print_writer::print_int(self, value)
        }
    }
    pub fn print_long(&self, value: i64) -> Result<(), CallbackFailure> {
        if value == 0 {
            self.print(Some(&[48]))
        } else {
            print_writer::print_long(self, value)
        }
    }
    pub fn newline(&self) -> Result<(), CallbackFailure> {
        let _lock = self.lock.enter();
        let result = (|| {
            let separator = self.separator.units()?;
            self.append_source(Source::String(Some(separator)), 0, separator.len() as i32)?;
            if self.auto_flush {
                self.flush_locked()
            } else {
                Ok(())
            }
        })();
        self.caught(result)
    }
    /// Inherited println(String) holds Writer.lock across two independent catch sites.
    pub fn println(&self, text: Option<&[u16]>) -> Result<(), CallbackFailure> {
        let _lock = self.lock.enter();
        self.print(text)?;
        self.newline()
    }
    /// These two original overrides deliberately have no outer synchronized block.
    pub fn println_chars(&self, chars: Option<&CharArray>) -> Result<(), CallbackFailure> {
        self.print_chars(chars)?;
        self.newline()
    }
    pub fn println_char(&self, value: u16) -> Result<(), CallbackFailure> {
        self.print_char(value)?;
        self.newline()
    }
    pub fn println_int(&self, value: i32) -> Result<(), CallbackFailure> {
        if value == 0 {
            self.println(Some(&[48]))
        } else {
            let _lock = self.lock.enter();
            self.print_int(value)?;
            self.newline()
        }
    }
    pub fn println_long(&self, value: i64) -> Result<(), CallbackFailure> {
        if value == 0 {
            self.println(Some(&[48]))
        } else {
            let _lock = self.lock.enter();
            self.print_long(value)?;
            self.newline()
        }
    }
    pub fn write_chars(
        &self,
        chars: Option<&CharArray>,
        off: i32,
        count: i32,
    ) -> Result<(), CallbackFailure> {
        let _lock = self.lock.enter();
        self.caught(self.append_source(Source::Array(chars), off, count))
    }
    pub fn write_int(&self, value: i32) -> Result<(), CallbackFailure> {
        self.print_char(value as u16)
    }
    pub fn write_string(&self, text: Option<&[u16]>) -> Result<(), CallbackFailure> {
        let _lock = self.lock.enter();
        let text = text.ok_or_else(throwable::null_pointer_failure)?;
        self.caught(self.append_source(Source::String(Some(text)), 0, text.len() as i32))
    }
    pub fn write_string_range(
        &self,
        text: Option<&[u16]>,
        off: i32,
        count: i32,
    ) -> Result<(), CallbackFailure> {
        let _lock = self.lock.enter();
        self.caught(self.append_source(Source::String(text), off, count))
    }
    /// Original append(CharSequence,start,end), with null mapped before subsequence bounds.
    pub fn append(
        &self,
        text: Option<&[u16]>,
        start: i32,
        end: i32,
    ) -> Result<&Self, CallbackFailure> {
        let text = text.unwrap_or(&[110, 117, 108, 108]);
        if start < 0 || end > text.len() as i32 || start > end {
            return Err(throwable::string_index_out_of_bounds_message(Some(&units(
                &format!("begin {start}, end {end}, length {}", text.len()),
            ))));
        }
        // subSequence().toString() allocates before entering the writer's lock.
        let mut part = Vec::new();
        part.try_reserve_exact((end - start) as usize)
            .map_err(|_| throwable::out_of_memory_failure())?;
        part.extend_from_slice(&text[start as usize..end as usize]);
        self.write_string(Some(&part))?;
        Ok(self)
    }
    /// Original dynamic CharSequence.subSequence(start,end).toString(), evaluated before
    /// any Writer lock or write. The actual source supplies both virtual calls in order;
    /// returned data owns its UTF-16 through the synchronous write. Null uses the same
    /// literal String subsequence as append(String,start,end), including its bounds errors.
    pub fn append_sequence<F>(
        &self,
        sequence: Option<F>,
        start: i32,
        end: i32,
    ) -> Result<&Self, CallbackFailure>
    where
        F: FnOnce(i32, i32) -> Result<Vec<u16>, CallbackFailure>,
    {
        if let Some(subsequence_to_string) = sequence {
            let text = subsequence_to_string(start, end)?;
            self.write_string(Some(&text))?;
            Ok(self)
        } else {
            self.append(None, start, end)
        }
    }
    pub fn flush_result(&self) -> Result<(), CallbackFailure> {
        let _lock = self.lock.enter();
        let result = (|| {
            self.flush_locked()?;
            if !self.io_error.get() {
                if let Sink::Writer(out) = &self.sink {
                    out.flush().map_err(WriteError::into_original)?;
                }
            }
            Ok(())
        })();
        self.caught(result)
    }
    /// Existing Throwable/CrashInfo completion shape, preserving the same owned failure.
    pub fn flush(&self) -> p::CallResult {
        completion(self.flush_result())
    }
    pub fn close(&self) -> Result<(), CallbackFailure> {
        let _lock = self.lock.enter();
        let result = (|| {
            self.flush_locked()?;
            match &self.sink {
                Sink::Output(out) => out.close().map_err(file_failure),
                Sink::Writer(out) => out.close().map_err(WriteError::into_original),
                _ => Ok(()),
            }
        })();
        self.caught(result)
    }
    pub fn check_error(&self) -> Result<bool, CallbackFailure> {
        self.flush_result()?;
        let _lock = self.lock.enter();
        Ok(self.io_error.get())
    }
    pub fn set_error(&self) {
        let _lock = self.lock.enter();
        self.io_error.set(true);
    }
    pub fn clear_error(&self) {
        let _lock = self.lock.enter();
        self.io_error.set(false);
    }
    /// # Safety
    /// The target is a synchronous borrow; this writer stays immobile until every callback returns.
    pub unsafe fn target(&self) -> p::PrintStreamOrWriter {
        p::PrintStreamOrWriter {
            receiver: (self as *const Self).cast(),
            with_lock: locked,
            object: object,
            text: text,
        }
    }
}
#[derive(Clone, Copy)]
enum Source<'a> {
    String(Option<&'a [u16]>),
    Array(Option<&'a CharArray>),
}
fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}
pub(super) fn completion(result: Result<(), CallbackFailure>) -> p::CallResult {
    result.map_or_else(throwable::print_completion_from_callback_failure, |()| {
        p::CallResult::Complete
    })
}
impl OriginalWriter for FastPrintWriter<'_> {
    fn writer_base(&self) -> &WriterBase {
        &self.base
    }
    fn with_writer_lock(&self, body: &mut dyn FnMut()) {
        let _lock = self.lock.enter();
        body();
    }
    fn write_chars(&self, chars: Option<&CharArray>, off: i32, len: i32) -> WriteResult {
        self.write_chars(chars, off, len).map_err(WriteError::from)
    }
    fn write_string(&self, text: Option<&[u16]>, off: i32, len: i32) -> WriteResult {
        self.write_string_range(text, off, len)
            .map_err(WriteError::from)
    }
    fn write_string_all(&self, text: Option<&[u16]>) -> WriteResult {
        FastPrintWriter::write_string(self, text).map_err(WriteError::from)
    }
    fn write_int(&self, value: i32) -> WriteResult {
        self.write_int(value).map_err(WriteError::from)
    }
    fn flush(&self) -> WriteResult {
        self.flush_result().map_err(WriteError::from)
    }
    fn close(&self) -> WriteResult {
        self.close().map_err(WriteError::from)
    }
    fn check_print_error(&self) -> Option<Result<bool, CallbackFailure>> {
        Some(self.check_error())
    }
}
impl print_writer::PrintWriterReceiver for FastPrintWriter<'_> {
    fn print_int(&self, value: i32) -> Result<(), CallbackFailure> {
        self.print_int(value)
    }
    fn print_long(&self, value: i64) -> Result<(), CallbackFailure> {
        self.print_long(value)
    }
    fn print_float(&self, value: f32) -> Result<(), CallbackFailure> {
        print_writer::print_float(self, value)
    }
    fn print_char(&self, value: u16) -> Result<(), CallbackFailure> {
        self.print_char(value)
    }
    fn print_string(&self, text: Option<&[u16]>) -> Result<(), CallbackFailure> {
        self.print(text)
    }
    fn println_string(&self, text: Option<&[u16]>) -> Result<(), CallbackFailure> {
        self.println(text)
    }
    fn println_empty(&self) -> Result<(), CallbackFailure> {
        self.newline()
    }
}
// API: M:android.util.Log#getStackTraceString(Throwable)
unsafe extern "C" fn locked(
    raw: *const c_void,
    context: *mut c_void,
    body: p::LockedBody,
) -> p::CallResult {
    let writer = &*raw.cast::<FastPrintWriter<'_>>();
    let _lock = writer.base.object_monitor().enter();
    body(context);
    p::CallResult::Complete
}
// API: M:android.util.Log#getStackTraceString(Throwable)
unsafe extern "C" fn text(raw: *const c_void, data: *const u16, length: usize) -> p::CallResult {
    completion(
        (&*raw.cast::<FastPrintWriter<'_>>())
            .println((!data.is_null()).then(|| std::slice::from_raw_parts(data, length))),
    )
}
// API: M:android.util.Log#getStackTraceString(Throwable)
unsafe extern "C" fn object(
    raw: *const c_void,
    value: *const c_void,
    format: p::Format,
) -> p::CallResult {
    struct Text(p::Text);
    impl Drop for Text {
        fn drop(&mut self) {
            if let Some(release) = self.0.release {
                unsafe {
                    release(self.0.context);
                }
            }
        }
    }
    let formatted = format(value);
    let lease = Text(formatted.text);
    if !formatted.failure.payload.is_null() {
        return p::CallResult::Format(formatted.failure);
    }
    if formatted.code != p::FormatCode::Complete {
        return p::CallResult::FormatCode(formatted.code);
    }
    text(raw, lease.0.units, lease.0.length)
}
