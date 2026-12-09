// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
//! Original PrintWriter(Writer), shared by StringWriter and actual Writer subclasses.
//! The one parent object owns its original out/lock/trouble fields; subclass buffering stays
//! in its original owner. StringWriter allocation failures remain unchecked.
#![allow(missing_docs)]

#[cfg(native_core_oj_image)]
use crate::native_core_oj as core_oj_root;
#[cfg(not(native_core_oj_image))]
use crate as core_oj_root;
#[cfg(not(native_core_oj_image))]
extern crate self as native_print_writer;

pub mod output_owner;
/// Original PrintWriter(Writer) for the actual FileLog FileWriter argument.
pub mod file_owner;
pub mod writer;
/// Original Reader bulk-character input and close virtual contract.
pub mod reader;
/// Original java.io.StringReader, sharing the same character-array mechanism.
pub mod string_reader;
use std::ffi::c_void;
#[cfg(native_framework_libcore)]
pub use crate::native_string_writer::StringWriter;
#[cfg(not(native_framework_libcore))]
pub use native_string_writer::StringWriter;
use native_throwable_print_abi as p;
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};
use writer::{CharArray, Writer, WriterBase, WriteError, WriteResult};

/// Direct Rust dispatch to the original receiver's virtual print/println overloads.
/// Implementations use their same PrintWriter parent or actual subclass body;
/// this contract carries no output, monitor, buffering or error state.
pub trait PrintWriterReceiver {
    /// Original public print(int), before String.valueOf or any writer operation.
    fn print_int(&self, value: i32) -> Result<(), native_handler_runtime::CallbackFailure>;
    /// Original public print(long), before decimal conversion or virtual write.
    fn print_long(&self, value: i64) -> Result<(), native_handler_runtime::CallbackFailure>;
    /// Original public print(float), before Float.toString or virtual write.
    fn print_float(&self, value: f32) -> Result<(), native_handler_runtime::CallbackFailure>;
    /// Original public print(char), preserving its separate virtual dispatch.
    fn print_char(&self, value: u16) -> Result<(), native_handler_runtime::CallbackFailure>;
    /// Original public print(String), with null still visible to an override.
    fn print_string(&self, text: Option<&[u16]>) -> Result<(), native_handler_runtime::CallbackFailure>;
    /// The original nullable String argument reaches the receiver before its body
    /// substitutes null or performs any output/locking/error handling.
    fn println_string(&self, text: Option<&[u16]>) -> Result<(), native_handler_runtime::CallbackFailure>;
    /// Original public println(), independently overridable from println(String).
    fn println_empty(&self) -> Result<(), native_handler_runtime::CallbackFailure>;
}

/// Original PrintWriter.print(int) body on the same actual Writer receiver.
/// Conversion precedes virtual write(String); this is not Writer.write(int).
pub fn print_int<W: Writer + ?Sized>(writer: &W, value: i32)
    -> Result<(), native_handler_runtime::CallbackFailure> {
    let text = crate::native_integer_sdk_owner::decimal_string(value)?;
    writer.write_string_all(Some(&text)).map_err(WriteError::into_original)
}
/// Original String.valueOf(long) followed by this receiver's virtual write(String).
pub fn print_long<W: Writer + ?Sized>(writer: &W, value: i64)
    -> Result<(), native_handler_runtime::CallbackFailure> {
    let text = crate::native_long_sdk_owner::decimal_string(value)?;
    writer.write_string_all(Some(&text)).map_err(WriteError::into_original)
}
fn float_text(value: f32) -> Result<core_oj_root::native_java_lang_string::value::SharedUtf16,
    native_handler_runtime::CallbackFailure> {
    crate::native_floating_decimal::string_result::for_float(value.to_bits())
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())
}
/// Original String.valueOf(float) followed by this receiver's virtual write(String).
/// The shared FloatingDecimal producer preserves its original exceptional images.
pub fn print_float<W: Writer + ?Sized>(writer: &W, value: f32)
    -> Result<(), native_handler_runtime::CallbackFailure> {
    let text = float_text(value)?;
    writer.write_string_all(Some(text.as_slice())).map_err(WriteError::into_original)
}
/// Original PrintWriter.print(char) body: virtual write(int) on the same receiver.
pub fn print_char<W: Writer + ?Sized>(writer: &W, value: u16)
    -> Result<(), native_handler_runtime::CallbackFailure> {
    writer.write_int(i32::from(value)).map_err(WriteError::into_original)
}
/// Original String.valueOf(String) before virtual write(String).
pub fn print_string<W: Writer + ?Sized>(writer: &W, text: Option<&[u16]>)
    -> Result<(), native_handler_runtime::CallbackFailure> {
    writer.write_string_all(Some(text.unwrap_or(&[110, 117, 108, 108])))
        .map_err(WriteError::into_original)
}

/// Original selected StringWriter/PrintWriter catch sequence, including the inherited
/// PrintWriter.toString (not StringWriter.toString and not Log's UnknownHost suppression).
/// # Safety
/// The original Throwable readout and synchronous UTF-16 sink remain live until return.
// API: M:java.lang.Throwable#printStackTrace(java.io.PrintWriter), M:java.lang.Object#toString()
#[no_mangle]
pub unsafe extern "C" fn native_print_writer_sdk_stack_and_to_string(
    original: p::BorrowedException, context: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> bool) -> *mut c_void {
    let result = (|| {
        let string = Arc::new(crate::native_string_writer::StringWriter::new()
            .ok_or_else(native_throwable_sdk::out_of_memory_failure)?);
        let writer = Box::new(PrintWriter::from_resident(string));
        let target = writer.target();
        let completion = p::native_throwable_print_exception(original, &target);
        match completion {
            p::CallResult::Complete => {},
            p::CallResult::NullReceiver => return Err(native_throwable_sdk::null_pointer_failure()),
            p::CallResult::FormatCode(p::FormatCode::Allocation) =>
                return Err(native_throwable_sdk::out_of_memory_failure()),
            failure => return Err(native_throwable_sdk::callback_failure_from_print_completion(failure)),
        }
        // The object is pinned by its real Box for both printStackTrace and inherited hash.
        let hash = (&*writer as *const PrintWriter<'_> as usize) as u32 as i32;
        let text = crate::native_java_lang_object::default_to_string("java.io.PrintWriter", hash)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        if !receive(context, text.as_ptr(), text.len()) {
            return Err(native_throwable_sdk::out_of_memory_failure());
        }
        Ok::<_, native_handler_runtime::CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}

#[derive(Clone)]
enum Output<'a> {
    Borrowed(&'a StringWriter),
    Resident(Arc<crate::native_string_writer::StringWriter>),
    Writer(&'a dyn Writer),
}

impl Output<'_> {
    fn with_object_lock<T>(&self, body: impl FnOnce() -> T) -> T {
        match self {
            Self::Borrowed(out) => out.with_object_lock(body),
            Self::Resident(out) => out.with_object_lock(body),
            Self::Writer(out) => { let _lock = out.writer_base().object_monitor().enter(); body() },
        }
    }
    fn units(&self, units: &[u16]) -> WriteResult {
        let success = match self {
            Self::Borrowed(out) => out.write_units(units),
            Self::Resident(out) => out.write_units(units),
            Self::Writer(out) => return out.write_string(Some(units), 0, units.len() as i32),
        };
        if success { Ok(()) } else { Err(native_throwable_sdk::out_of_memory_failure().into()) }
    }
    fn chars(&self, chars: Option<&CharArray>, off: i32, len: i32) -> WriteResult {
        if let Self::Writer(out) = self { return out.write_chars(chars, off, len); }
        // StringWriter's own short-circuit validation: negative off wins over null cbuf.
        if off < 0 { return Err(native_throwable_sdk::index_out_of_bounds_failure().into()); }
        let chars = chars.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let end = off.wrapping_add(len);
        if off > chars.len() || len < 0 || end > chars.len() || end < 0 {
            return Err(native_throwable_sdk::index_out_of_bounds_failure().into());
        }
        self.units(&chars.snapshot(off, len)?)
    }
    fn string(&self, text: Option<&[u16]>, off: i32, len: i32) -> WriteResult {
        if let Self::Writer(out) = self { return out.write_string(text, off, len); }
        // StringWriter -> StringBuffer.append(CharSequence,start,end): null becomes "null"
        // before AbstractStringBuilder.checkRange. This is not String.getChars validation.
        let text = text.unwrap_or(&[110, 117, 108, 108]);
        let end = off.wrapping_add(len);
        if off < 0 || off > end || end > text.len() as i32 {
            return Err(native_throwable_sdk::index_out_of_bounds_message(Some(
                &format!("start {off}, end {end}, length {}", text.len())
                    .encode_utf16().collect::<Vec<_>>())).into());
        }
        self.units(&text[off as usize..off as usize + len as usize])
    }
    fn string_all(&self, text: Option<&[u16]>) -> WriteResult {
        match self {
            Self::Writer(out) => out.write_string_all(text),
            Self::Borrowed(_) | Self::Resident(_) => self.units(text.unwrap_or(&[110, 117, 108, 108])),
        }
    }
    fn flush(&self) -> WriteResult {
        match self { Self::Writer(out) => out.flush(), Self::Borrowed(_) | Self::Resident(_) => Ok(()) }
    }
    fn close(&self) -> WriteResult {
        // StringWriter.close/flush are original no-ops; closing the parent still clears out.
        match self { Self::Writer(out) => out.close(), Self::Borrowed(_) | Self::Resident(_) => Ok(()) }
    }
}

/// Original PrintWriter(Writer) parent, including its retained lock after close.
/// - base / owned original Writer fields / this object's monitor and cache / final release.
/// - out / original output holder or synchronous borrow / virtual output / successful close.
/// - lock / same original output holder or borrow / Writer.lock=out even after close / final release.
pub struct PrintWriter<'a> {
    base: WriterBase,
    out: Mutex<Option<Output<'a>>>,
    lock: Output<'a>,
    trouble: AtomicBool,
}
impl<'a> PrintWriter<'a> {
    /// PrintWriter(Writer) -> PrintWriter(Writer,false) -> Writer.lock=out.
    /// Neither lock is StringWriter's buf mutex: Throwable locks this PrintWriter object,
    /// while println/write/newLine lock the original StringWriter object recursively.
    pub fn new(out: &'a StringWriter) -> Self {
        Self::with_output(Output::Borrowed(out))
    }
    /// Same original PrintWriter(Writer), retaining the actual same-Core StringWriter.
    pub fn from_resident(out: Arc<crate::native_string_writer::StringWriter>) -> PrintWriter<'static> {
        PrintWriter::with_output(Output::Resident(out))
    }
    fn with_output(out: Output<'a>) -> Self {
        Self { base: WriterBase::new(), out: Mutex::new(Some(out.clone())),
            lock: out, trouble: AtomicBool::new(false) }
    }
    pub fn from_writer(out: Option<&'a dyn Writer>) -> Result<Self, native_handler_runtime::CallbackFailure> {
        Ok(Self::with_output(Output::Writer(out.ok_or_else(native_throwable_sdk::null_pointer_failure)?)))
    }
    pub fn writer_base(&self) -> &WriterBase { &self.base }
    /// Original Writer.lock=out for a subclass's println(String) body.
    pub fn with_write_lock<T>(&self, body: impl FnOnce() -> T) -> T {
        self.lock.with_object_lock(body)
    }
    /// Same inherited PrintWriter.write(char[]) with its original Writer lock.
    pub fn write_units(&self, units: &[u16]) -> p::CallResult { completion(self.write_string_range(Some(units), 0, units.len() as i32)) }
    fn selected(&self) -> Option<Output<'a>> {
        self.out.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    fn ensure_open(&self) -> Result<Output<'a>, native_handler_runtime::CallbackFailure> {
        self.selected().ok_or_else(|| native_throwable_sdk::io_message(Some(
            &"Stream closed".encode_utf16().collect::<Vec<_>>())))
    }
    fn caught(&self, result: WriteResult, restore_interrupt: bool) -> Result<(), native_handler_runtime::CallbackFailure> {
        match result {
            Err(WriteError::InterruptedIo(original)) if restore_interrupt => {
                drop(original);
                let failure = native_thread_client::Thread::current().interrupt();
                if failure.payload.is_null() { Ok(()) }
                else { Err(native_handler_runtime::CallbackFailure::new(output_owner::InterruptFailure(failure))) }
            },
            Err(WriteError::InterruptedIo(original)) => {
                self.trouble.store(true, Ordering::Relaxed); drop(original); Ok(())
            },
            Err(error) => {
                let original = error.into_original();
                if native_throwable_sdk::has_catch_membership(&original, native_throwable_sdk::CatchMembership::IOException) {
                    self.trouble.store(true, Ordering::Relaxed); drop(original); Ok(())
                } else { Err(original) }
            },
            Ok(()) => Ok(()),
        }
    }
    pub fn write_chars(&self, chars: Option<&CharArray>, off: i32, len: i32)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let result = self.with_write_lock(|| self.ensure_open().map_err(WriteError::from)?.chars(chars, off, len));
        self.caught(result, true)
    }
    pub fn write_string_range(&self, text: Option<&[u16]>, off: i32, len: i32)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let result = self.with_write_lock(|| self.ensure_open().map_err(WriteError::from)?.string(text, off, len));
        self.caught(result, true)
    }
    /// Original PrintWriter.write(String) dereferences s.length before ranged dispatch.
    pub fn write_string_all(&self, text: Option<&[u16]>) -> Result<(), native_handler_runtime::CallbackFailure> {
        let length = text.ok_or_else(native_throwable_sdk::null_pointer_failure)?.len() as i32;
        self.write_string_range(text, 0, length)
    }
    pub fn write_int(&self, value: i32) -> Result<(), native_handler_runtime::CallbackFailure> {
        let result = self.with_write_lock(|| {
            let out = self.ensure_open()?;
            match out { Output::Writer(out) => out.write_int(value), out => out.units(&[value as u16]) }
        });
        self.caught(result, true)
    }
    pub fn flush(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        let result = self.with_write_lock(|| self.ensure_open().map_err(WriteError::from)?.flush());
        self.caught(result, false)
    }
    pub fn close(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        let result = self.with_write_lock(|| {
            let Some(out) = self.selected() else { return Ok(()); };
            out.close()?;
            let old = self.out.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
            drop(old); Ok(())
        });
        self.caught(result, false)
    }
    pub fn check_error(&self) -> Result<bool, native_handler_runtime::CallbackFailure> {
        self.check_error_with(|| self.flush())
    }
    /// Original checkError dispatches virtual flush, then reads out again after reentry.
    pub fn check_error_with(&self, flush: impl FnOnce() -> Result<(), native_handler_runtime::CallbackFailure>)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        if self.selected().is_some() { flush()?; }
        if let Some(Output::Writer(out)) = self.selected() {
            if let Some(result) = out.check_print_error() { return result; }
        }
        Ok(self.trouble.load(Ordering::Relaxed))
    }
    pub fn set_error(&self) { self.trouble.store(true, Ordering::Relaxed); }
    pub fn clear_error(&self) { self.trouble.store(false, Ordering::Relaxed); }
    /// # Safety
    /// Borrow only while this same PrintWriter remains immobile and live; callbacks cannot
    /// store the receiver or target. Throwable's original graph owns formatting and errors.
    pub unsafe fn target(&self) -> p::PrintStreamOrWriter {
        p::PrintStreamOrWriter { receiver: (self as *const Self).cast(),
            with_lock: print_stack_locked, object: println_object, text: println_string }
    }
    fn new_line(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        let result: WriteResult = self.with_write_lock(|| {
            let out = self.ensure_open()?;
            // Original newLine reads System.lineSeparator here, after print(String), not
            // at constructor time. The borrowed System value is released in its producer.
            let value = unsafe { crate::native_system_property_object_abi::native_system_line_separator() };
            struct Separator(crate::native_properties_abi::Value);
            impl Drop for Separator {
                fn drop(&mut self) { unsafe {
                    let value = std::mem::replace(&mut self.0, crate::native_properties_abi::Value {
                        units: std::ptr::null(), length: 0, reference: std::ptr::null() });
                    crate::native_properties_abi::native_properties_value_release(value);
                } }
            }
            let separator = Separator(value);
            let units = if separator.0.reference.is_null() { None } else {
                Some(unsafe { std::slice::from_raw_parts(separator.0.units, separator.0.length) }) };
            out.string_all(units)
        });
        self.caught(result, true)
    }
    fn println_locked(&self, text: Option<&[u16]>) -> Result<(), native_handler_runtime::CallbackFailure> {
        let units = text.unwrap_or(&[110, 117, 108, 108]);
        // Caller holds the original outer Writer.lock; both operations reenter it.
        // A failed print must not evaluate System.lineSeparator.
        self.write_string_range(Some(units), 0, units.len() as i32)?;
        self.new_line()
    }
    fn println(&self, units: &[u16]) -> p::CallResult {
        // Keep the existing Throwable completion conversion under the same outer lock.
        self.with_write_lock(|| completion(self.println_locked(Some(units))))
    }
}
impl PrintWriterReceiver for PrintWriter<'_> {
    fn print_int(&self, value: i32) -> Result<(), native_handler_runtime::CallbackFailure> { print_int(self, value) }
    fn print_long(&self, value: i64) -> Result<(), native_handler_runtime::CallbackFailure> { print_long(self, value) }
    fn print_float(&self, value: f32) -> Result<(), native_handler_runtime::CallbackFailure> { print_float(self, value) }
    fn print_char(&self, value: u16) -> Result<(), native_handler_runtime::CallbackFailure> { print_char(self, value) }
    fn print_string(&self, text: Option<&[u16]>) -> Result<(), native_handler_runtime::CallbackFailure> { print_string(self, text) }
    fn println_string(&self, text: Option<&[u16]>) -> Result<(), native_handler_runtime::CallbackFailure> {
        self.with_write_lock(|| self.println_locked(text))
    }
    fn println_empty(&self) -> Result<(), native_handler_runtime::CallbackFailure> { self.new_line() }
}
fn completion(result: Result<(), native_handler_runtime::CallbackFailure>) -> p::CallResult {
    match result { Ok(()) => p::CallResult::Complete,
        Err(original) => native_throwable_sdk::print_completion_from_callback_failure(original) }
}
impl Writer for PrintWriter<'_> {
    fn writer_base(&self) -> &WriterBase { &self.base }
    fn with_writer_lock(&self, body: &mut dyn FnMut()) { self.with_write_lock(body); }
    fn write_chars(&self, chars: Option<&CharArray>, off: i32, len: i32) -> WriteResult {
        PrintWriter::write_chars(self, chars, off, len).map_err(WriteError::from)
    }
    fn write_string(&self, text: Option<&[u16]>, off: i32, len: i32) -> WriteResult {
        self.write_string_range(text, off, len).map_err(WriteError::from)
    }
    fn write_int(&self, value: i32) -> WriteResult { PrintWriter::write_int(self, value).map_err(WriteError::from) }
    fn flush(&self) -> WriteResult { PrintWriter::flush(self).map_err(WriteError::from) }
    fn close(&self) -> WriteResult { PrintWriter::close(self).map_err(WriteError::from) }
    fn check_print_error(&self) -> Option<Result<bool, native_handler_runtime::CallbackFailure>> { Some(self.check_error()) }
}
// Resident synchronization operation of the original Throwable#printStackTrace(PrintWriter).
// It invokes the entire original print body while holding this PrintWriter's object monitor;
// no standalone monitor/getter or dynamic C entry is introduced.
// API: M:java.lang.Throwable#printStackTrace(java.io.PrintWriter)
unsafe extern "C" fn print_stack_locked(raw: *const c_void, context: *mut c_void,
    body: p::LockedBody) -> p::CallResult {
    let writer = &*raw.cast::<PrintWriter<'_>>();
    let _monitor = writer.base.object_monitor().enter();
    body(context);
    p::CallResult::Complete
}
// API: M:java.io.PrintWriter#println(String)
unsafe extern "C" fn println_string(raw: *const c_void, units: *const u16, length: usize)
    -> p::CallResult {
    let writer = &*raw.cast::<PrintWriter<'_>>();
    let units = if units.is_null() { &[110u16, 117, 108, 108][..] }
        else { std::slice::from_raw_parts(units, length) };
    writer.println(units)
}
// API: M:java.io.PrintWriter#println(Object)
unsafe extern "C" fn println_object(raw: *const c_void, value: *const c_void, format: p::Format)
    -> p::CallResult {
    struct Text(p::Text);
    impl Drop for Text {
        fn drop(&mut self) { if let Some(release) = self.0.release { unsafe {
            release(self.0.context);
        } } }
    }
    // String.valueOf(Object) is before Writer.lock, while Throwable's object monitor remains
    // held. Formatting failure preserves its real owned Throwable and release capabilities.
    let formatted = format(value);
    let text = Text(formatted.text);
    if !formatted.failure.payload.is_null() { return p::CallResult::Format(formatted.failure); }
    if formatted.code != p::FormatCode::Complete { return p::CallResult::FormatCode(formatted.code); }
    println_string(raw, text.0.units, text.0.length)
}
