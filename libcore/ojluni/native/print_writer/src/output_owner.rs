// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original PrintWriter -> BufferedWriter -> OutputStreamWriter -> StreamEncoder.
//! System.out retains its actual AndroidPrintStream dispatch; the selected Shell path
//! supplies its actual FileOutputStream. Neither constructor reopens/duplicates a descriptor,
//! substitutes FastPrintWriter or changes the original IOException/flush policy.
use crate::native_buffered_writer::BufferedWriter;
use native_stream_encoder_abi::CloseResult;
use crate::native_core_oj::native_stream_encoder::{EncoderOutput, StreamEncoder};
use crate::native_system_output::OutputLease;
use native_stream_encoder_abi as encoder;
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
/// Actual original stream argument type for the selected PrintWriter constructor.
#[cfg(native_framework_libcore)]
pub use crate::native_core_oj::native_file_output_stream::FileOutputStream;
#[cfg(not(native_framework_libcore))]
pub use native_file_output_stream_client::FileOutputStream;
#[cfg(not(native_framework_libcore))]
use native_file_output_stream_abi as fos;
use native_throwable_print_abi as print;
use std::{ffi::c_void, marker::PhantomData, sync::{Arc, atomic::{AtomicBool, Ordering}}};

enum Output {
    System(OutputLease),
    // Same actual FileOutputStream constructor result, not another descriptor/encoder owner.
    File(FileOutputStream),
}
struct Writer {
    // Drop the dependent encoder/buffer first, THEN its borrowed output parent.
    buffered: BufferedWriter,
    _output: Box<Output>,
    // PrintWriter.lock is its concrete BufferedWriter OBJECT, not the distinct
    // OutputStreamWriter monitor which BufferedWriter shares with StreamEncoder.
    lock: Monitor,
    object_monitor: Monitor,
    auto_flush: bool,
    // The original plain field is set by IOException catch outside the writer
    // monitor. Relaxed storage avoids a Rust data race without adding a lock or
    // Java-volatile synchronization to that original catch.
    trouble: AtomicBool,
}
#[cfg(not(native_framework_libcore))]
unsafe impl Send for Writer {}
#[cfg(not(native_framework_libcore))]
unsafe impl Sync for Writer {}
fn discard(mut result: encoder::StreamResult) {
    let failure = &mut result.output.failure;
    if !failure.payload.is_null() { unsafe {
        failure.destroy.expect("caught original IOException owner")(failure.payload);
    } failure.payload = std::ptr::null_mut(); }
}
impl Writer {
    fn caught(&self, result: encoder::StreamResult, restore_interrupt: bool) -> Result<(), CallbackFailure> {
        if result.kind == 0 { return Ok(()); }
        if restore_interrupt && result.kind == 1 && result.output.kind == 2 {
            // write/newLine catch InterruptedIOException before IOException.
            // Release the caught object and preserve the original interrupt
            // failure rather than inventing a PrintWriter I/O class.
            discard(result);
            let failure = native_thread_client::Thread::current().interrupt();
            if failure.payload.is_null() { return Ok(()); }
            return Err(CallbackFailure::new(InterruptFailure(failure)));
        }
        if (result.kind == 1 && matches!(result.output.kind, 1 | 2 | 6 | 7))
            || (result.kind == 2 && matches!(result.coder_kind, 2 | 3)) {
            self.trouble.store(true, Ordering::Relaxed);
            discard(result);
            return Ok(());
        }
        if result.kind == 1 && result.output.kind == 4 {
            discard(result);
            return Err(native_throwable_sdk::null_pointer_failure());
        }
        Err(native_throwable_sdk::callback_failure_from_print_completion(
            native_throwable_print_abi::CallResult::Print(CloseResult {
                primary: result, suppressed: encoder::StreamResult::success() })))
    }
    unsafe fn write(&self, units: &[u16]) -> Result<(), CallbackFailure> {
        let result = {
            let _lock = self.lock.enter();
            self.buffered.write_string(units.as_ptr(), units.len() as i32)
        };
        // The original catch is outside write's synchronized block. println
        // may still hold its separate outer acquisition of this same monitor.
        self.caught(result, true)
    }
    unsafe fn new_line(&self) -> Result<(), CallbackFailure> {
        struct Separator(crate::native_properties_abi::Value);
        impl Drop for Separator {
            fn drop(&mut self) { unsafe {
                crate::native_properties_abi::native_properties_value_release(std::mem::replace(
                    &mut self.0, crate::native_properties_abi::Value { units: std::ptr::null(),
                        length: 0, reference: std::ptr::null() }));
            } }
        }
        let result = {
            let _lock = self.lock.enter();
            let separator = Separator(crate::native_system_property_object_abi::native_system_line_separator());
            if separator.0.reference.is_null() { return Err(native_throwable_sdk::null_pointer_failure()); }
            // One original try spans both operations. A failed write skips
            // autoFlush; catch runs only after this inner monitor is released.
            let written = self.buffered.write_string(separator.0.units, separator.0.length as i32);
            if written.kind == 0 && self.auto_flush {
                self.buffered.flush()
            } else { written }
        };
        self.caught(result, true)
    }
    unsafe fn text(&self, units: *const u16, length: usize, newline: bool)
        -> Result<(), CallbackFailure> {
        let units = if units.is_null() { &[110u16, 117, 108, 108][..] }
            else { std::slice::from_raw_parts(units, length) };
        if newline {
            let _lock = self.lock.enter();
            // println holds BufferedWriter's object lock across print and
            // newLine. An absorbed IOException in print still permits newLine.
            self.write(units)?;
            self.new_line()
        } else { self.write(units) }
    }
}
pub(super) struct InterruptFailure(pub(super) native_thread_client::Failure);
unsafe impl Send for InterruptFailure {}
unsafe impl Sync for InterruptFailure {}
impl std::fmt::Debug for InterruptFailure {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { out.write_str("original Thread.interrupt failure") }
}
impl std::fmt::Display for InterruptFailure {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { std::fmt::Debug::fmt(self, out) }
}
impl std::error::Error for InterruptFailure {}
impl Drop for InterruptFailure {
    fn drop(&mut self) { if !self.0.payload.is_null() { unsafe {
        self.0.destroy.expect("original interrupt release")(self.0.payload);
    } } }
}
// API: C:java.io.PrintWriter#<init>(java.io.OutputStream,boolean)
unsafe fn write_bytes(context: *const c_void, bytes: *const u8, count: i32)
    -> encoder::WriteResult {
    match &*context.cast::<Output>() {
        Output::System(output) => output.write_bytes(bytes, count as usize, 0, count),
        #[cfg(native_framework_libcore)]
        Output::File(output) => output.write_raw(bytes, count as usize, 0, count),
        #[cfg(not(native_framework_libcore))]
        Output::File(output) => fos::native_file_output_stream_write(output.as_raw(), bytes, count as usize, 0, count),
    }
}
// API: C:java.io.PrintWriter#<init>(java.io.OutputStream,boolean)
unsafe fn flush_output(context: *const c_void) -> encoder::WriteResult {
    match &*context.cast::<Output>() {
        Output::System(output) => output.flush(),
        // FileOutputStream inherits the genuine no-op OutputStream.flush (not fsync).
        Output::File(_) => encoder::WriteResult::plain(0, 0),
    }
}
// No close is invoked by the registry or by reference Drop. The original
// OutputStreamWriter still has a real sink.close implementation, not a stub.
// API: C:java.io.PrintWriter#<init>(java.io.OutputStream,boolean)
unsafe fn close_output(context: *const c_void) -> encoder::WriteResult {
    let completion = match &*context.cast::<Output>() {
        Output::System(output) => output.close(),
        #[cfg(native_framework_libcore)]
        Output::File(output) => return output.close_raw(),
        #[cfg(not(native_framework_libcore))]
        Output::File(output) => return fos::native_file_output_stream_close(output.as_raw()),
    };
    if matches!(completion, native_throwable_print_abi::CallResult::Complete) {
        return encoder::WriteResult::plain(0, 0);
    }
    let original = native_throwable_sdk::callback_failure_from_print_completion(completion);
    let readout = native_throwable_sdk::borrowed_readout(&original)
        .unwrap_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE);
    let failure = Box::new(CloseFailure { _original: original, readout });
    let metadata = (&failure.readout as *const native_throwable_print_abi::BorrowedException).cast();
    let runtime_exception = if readout.context.is_null() { 0 }
        else if readout.operations.runtime_exception { 1 } else { 2 };
    encoder::WriteResult { kind: 3, errno: 0, failure: native_system_output_abi::Failure {
        payload: Box::into_raw(failure).cast(), destroy: Some(release_close_failure),
        describe: None, runtime_exception, readout: metadata } }
}
struct CloseFailure { _original: CallbackFailure,
    readout: native_throwable_print_abi::BorrowedException }
// API: C:java.io.PrintWriter#<init>(java.io.OutputStream,boolean)
unsafe extern "C" fn release_close_failure(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<CloseFailure>()));
}
/// The original output-backed PrintWriter object, resident in CoreOj.
/// Its dependent writers are destroyed before the captured output reference;
/// reference destruction is not PrintWriter.close and never closes System.out.
pub struct OutputPrintWriter(Arc<Writer>);
/// A synchronous borrow of that same allocating-owner PrintWriter.
pub struct BorrowedWriter<'a> { object: *const Writer, _borrow: PhantomData<&'a Writer> }
impl super::PrintWriterReceiver for OutputPrintWriter {
    fn print_int(&self, value: i32) -> Result<(), CallbackFailure> {
        let text = crate::native_integer_sdk_owner::decimal_string(value)?;
        self.borrowed().print(Some(&text))
    }
    fn print_char(&self, value: u16) -> Result<(), CallbackFailure> { self.borrowed().print_char(value) }
    fn print_long(&self, value: i64) -> Result<(), CallbackFailure> { self.borrowed().print_long(value) }
    fn print_float(&self, value: f32) -> Result<(), CallbackFailure> { self.borrowed().print_float(value) }
    fn print_string(&self, text: Option<&[u16]>) -> Result<(), CallbackFailure> { self.borrowed().print(text) }
    fn println_string(&self, text: Option<&[u16]>) -> Result<(), CallbackFailure> {
        self.borrowed().println(text)
    }
    fn println_empty(&self) -> Result<(), CallbackFailure> { self.borrowed().println_empty() }
}
impl super::PrintWriterReceiver for BorrowedWriter<'_> {
    fn print_int(&self, value: i32) -> Result<(), CallbackFailure> {
        let text = crate::native_integer_sdk_owner::decimal_string(value)?;
        self.print(Some(&text))
    }
    fn print_char(&self, value: u16) -> Result<(), CallbackFailure> { BorrowedWriter::print_char(self, value) }
    fn print_long(&self, value: i64) -> Result<(), CallbackFailure> { BorrowedWriter::print_long(self, value) }
    fn print_float(&self, value: f32) -> Result<(), CallbackFailure> { BorrowedWriter::print_float(self, value) }
    fn print_string(&self, text: Option<&[u16]>) -> Result<(), CallbackFailure> { self.print(text) }
    fn println_string(&self, text: Option<&[u16]>) -> Result<(), CallbackFailure> {
        self.println(text)
    }
    fn println_empty(&self) -> Result<(), CallbackFailure> { BorrowedWriter::println_empty(self) }
}
impl OutputPrintWriter {
    /// Capture the original System.out field before constructing either writer.
    pub fn system_out(auto_flush: bool) -> Result<Self, CallbackFailure> {
        let output = OutputLease::acquire(false);
        unsafe { create(Output::System(output), auto_flush) }
    }
    /// Original PrintWriter(OutputStream,boolean) over the already-constructed actual
    /// FileOutputStream. Its caller keeps the same getRawOutputStream field, and this writer
    /// retains that same stream; reference retirement does not close its borrowed descriptor.
    pub fn from_file_output_stream(stream: FileOutputStream, auto_flush: bool)
        -> Result<Self, CallbackFailure> {
        unsafe { create(Output::File(stream), auto_flush) }
    }
    /// Original flush catches IOException (including InterruptedIOException) without
    /// re-interrupting; write/newLine retain their separate interrupt-restoring catches.
    pub fn flush(&self) -> Result<(), CallbackFailure> {
        let result = { let _lock = self.0.lock.enter();
            unsafe { self.0.buffered.flush() } };
        self.0.caught(result, false)
    }
    /// Original Throwable.printStackTrace(PrintWriter), retaining the same writer and
    /// actual failure through all reentrant formatting and the final callback return.
    pub fn print_stack(&self, original: &CallbackFailure) -> Result<(), CallbackFailure> {
        let readout = native_throwable_sdk::borrowed_readout(original)
            .ok_or_else(|| original.clone())?;
        // Opaque Native failure is not a null Throwable and must not acquire a fabricated
        // NPE/empty stack merely because this actual producer lacks Throwable capabilities.
        if readout.context.is_null() || (readout.operations.print_stack.is_none()
            && readout.operations.leaf_view.is_none() && readout.operations.root_view.is_none()
            && readout.operations.get_cause.is_none()) {
            return Err(original.clone());
        }
        let session = PrintSession { writer: &self.0, failure: std::cell::Cell::new(None) };
        let target = print::PrintStreamOrWriter { receiver: (&session as *const PrintSession<'_>).cast(),
            with_lock: print_locked, object: print_object, text: print_text };
        let result = unsafe { print::native_throwable_print_exception(readout, &target) };
        let result = if let Some(failure) = session.failure.take() { Err(failure) } else {
            match result {
                print::CallResult::Complete => Ok(()),
                print::CallResult::NullReceiver => Err(native_throwable_sdk::null_pointer_failure()),
                result => Err(native_throwable_sdk::callback_failure_from_print_completion(result)),
            }
        };
        // SAFETY: retain the same actual Throwable and same writer allocation, including its
        // output/source/code, through failure observation and the final release RETURN.
        result
    }
    /// Borrow this object without acquiring or transferring another root.
    pub fn borrowed(&self) -> BorrowedWriter<'_> {
        BorrowedWriter { object: Arc::as_ptr(&self.0), _borrow: PhantomData }
    }
}
impl BorrowedWriter<'_> {
    /// # Safety
    /// The raw argument is this CoreOj output-backed Writer and its original
    /// owner stays live through the entire synchronous borrowing operation.
    pub unsafe fn from_borrowed(object: *const c_void) -> Self {
        Self { object: object.cast(), _borrow: PhantomData }
    }
    /// Original print(String), including null-to-"null" conversion.
    pub fn print(&self, value: Option<&[u16]>) -> Result<(), CallbackFailure> {
        self.text(value, false)
    }
    /// Original String.valueOf(long), then the same virtual String write body.
    pub fn print_long(&self, value: i64) -> Result<(), CallbackFailure> {
        let text = crate::native_long_sdk_owner::decimal_string(value)?;
        self.print(Some(&text))
    }
    /// Original String.valueOf(float), retaining that String through write RETURN.
    pub fn print_float(&self, value: f32) -> Result<(), CallbackFailure> {
        let text = super::float_text(value)?;
        self.print(Some(text.as_slice()))
    }
    /// Original println() calls newLine directly, with no preceding empty write.
    pub fn println_empty(&self) -> Result<(), CallbackFailure> {
        unsafe { self.object.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.new_line() }
    }
    /// Original print(char) -> write(int), without an intermediate String or
    /// BufferedWriter.write(String)'s eager flush-at-the-end behavior.
    pub fn print_char(&self, value: u16) -> Result<(), CallbackFailure> {
        unsafe {
            let writer = self.object.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let result = { let _lock = writer.lock.enter();
                writer.buffered.write_int(i32::from(value)) };
            match result {
                crate::native_buffered_writer::IntWriteResult::Stream(result) => writer.caught(result, true),
                crate::native_buffered_writer::IntWriteResult::NullArrayStore => {
                    // ART's actual array-store NPE, not a checked IOException.
                    const MESSAGE: &[u16] = &[65, 116, 116, 101, 109, 112, 116, 32, 116, 111, 32, 119, 114, 105, 116, 101, 32, 116, 111, 32, 110, 117, 108, 108, 32, 97, 114, 114, 97, 121];
                    Err(native_throwable_sdk::null_pointer_message(Some(MESSAGE)))
                }
            }
        }
    }
    /// Original println(String) with the same concrete writer lock/autoFlush.
    pub fn println(&self, value: Option<&[u16]>) -> Result<(), CallbackFailure> {
        self.text(value, true)
    }
    fn text(&self, value: Option<&[u16]>, newline: bool) -> Result<(), CallbackFailure> {
        let (units, length) = value.map_or((std::ptr::null(), 0), |v| (v.as_ptr(), v.len()));
        unsafe { self.object.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .text(units, length, newline) }
    }
}
// Consumes one acquired output reference on normal and exceptional construction.
unsafe fn create(output: Output, auto_flush: bool)
    -> Result<OutputPrintWriter, CallbackFailure> {
    let output = Box::new(output);
    if matches!(&*output, Output::System(value) if value.is_null()) {
        return Err(native_throwable_sdk::null_pointer_failure());
    }
    let sink = EncoderOutput { context: (&*output as *const Output).cast(),
        write: write_bytes, flush: flush_output, close: close_output };
    let encoder = StreamEncoder::new(sink, std::ptr::null()).map_err(|error| {
        native_throwable_sdk::callback_failure_from_print_completion(
            native_throwable_print_abi::CallResult::Print(CloseResult {
                primary: error, suppressed: encoder::StreamResult::success(),
            }))
    })?;
    let buffered = BufferedWriter::new(encoder);
    Ok(OutputPrintWriter(Arc::new(Writer { buffered,
        _output: output, lock: Monitor::new(), object_monitor: Monitor::new(), auto_flush, trouble: AtomicBool::new(false) })))
}
/// # Safety
/// Same live object and immutable original String<=i32::MAX borrowed until return.
// API: M:java.io.PrintWriter#print(String), M:java.io.PrintWriter#println(String)
#[no_mangle]
pub unsafe extern "C" fn native_print_writer_sdk_output_text(writer: *const c_void,
    units: *const u16, length: usize, newline: bool) -> *mut c_void {
    if writer.is_null() { return native_throwable_sdk::null_pointer_failure().into_owned_handle(); }
    (*writer.cast::<Writer>()).text(units, length, newline).err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

// One synchronous operation projection of the same actual PrintWriter. The local failure
// slot retains an exact CallbackFailure when a writer callback fails; its marker is consumed
// here, never published as a replacement Throwable/format error or a successful print.
struct PrintSession<'a> { writer: &'a Writer,
    failure: std::cell::Cell<Option<CallbackFailure>> }
impl PrintSession<'_> {
    fn complete(&self, result: Result<(), CallbackFailure>) -> print::CallResult {
        match result {
            Ok(()) => print::CallResult::Complete,
            Err(failure) => {
                if let Some(first) = self.failure.replace(Some(failure)) {
                    let replaced = self.failure.replace(Some(first));
                    drop(replaced);
                }
                print::CallResult::FormatCode(print::FormatCode::UnsupportedReadout)
            }
        }
    }
}
// API: M:java.lang.Throwable#printStackTrace(java.io.PrintWriter)
unsafe extern "C" fn print_locked(raw: *const c_void, context: *mut c_void,
    body: print::LockedBody) -> print::CallResult {
    let session = &*raw.cast::<PrintSession<'_>>();
    let _lock = session.writer.object_monitor.enter();
    body(context);
    print::CallResult::Complete
}
// API: M:java.io.PrintWriter#println(String)
unsafe extern "C" fn print_text(raw: *const c_void, units: *const u16, length: usize)
    -> print::CallResult {
    let session = &*raw.cast::<PrintSession<'_>>();
    session.complete(session.writer.text(units, length, true))
}
// API: M:java.io.PrintWriter#println(Object)
unsafe extern "C" fn print_object(raw: *const c_void, value: *const c_void,
    format: print::Format) -> print::CallResult {
    struct Text(print::Text);
    impl Drop for Text {
        fn drop(&mut self) { if let Some(release) = self.0.release {
            unsafe { release(self.0.context); }
        } }
    }
    // String.valueOf(Object) is before println's Writer.lock; the outer Throwable
    // PrintWriter object monitor remains held across formatting as in the original.
    let formatted = format(value);
    let text = Text(formatted.text);
    if !formatted.failure.payload.is_null() { return print::CallResult::Format(formatted.failure); }
    if formatted.code != print::FormatCode::Complete { return print::CallResult::FormatCode(formatted.code); }
    print_text(raw, text.0.units, text.0.length)
}
