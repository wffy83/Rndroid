// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
//! java/io/Writer.java's virtual operations used by PrintWriter(Writer).
//! The original receiver owns its monitor and temporary array; no registry or stream owner.
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use std::sync::Mutex;

/// Same original fixed char[] shared by the Core Writer and XML owners.
pub use crate::native_char_array_storage::CharArray;

/// A producer's original thrown object, including a positively known InterruptedIOException.
/// The latter flag comes from its typed producer, never Display text or a guessed class name.
pub enum WriteError { Thrown(CallbackFailure), InterruptedIo(CallbackFailure) }
impl From<CallbackFailure> for WriteError { fn from(value: CallbackFailure) -> Self { Self::Thrown(value) } }
impl WriteError {
    pub fn into_original(self) -> CallbackFailure { match self { Self::Thrown(value) | Self::InterruptedIo(value) => value } }
}
pub type WriteResult = Result<(), WriteError>;

/// The original Writer object's monitor and lazy writeBuffer, shared by its virtual defaults.
/// - object_monitor / owned monitor / Object synchronization / this writer's final release.
/// - write_buffer / owned same char[] / default write(int/String) cache / final release.
pub struct WriterBase { object_monitor: Monitor, write_buffer: Mutex<Option<CharArray>> }
impl WriterBase {
    pub fn new() -> Self { Self { object_monitor: Monitor::new(), write_buffer: Mutex::new(None) } }
    pub fn object_monitor(&self) -> &Monitor { &self.object_monitor }
    fn temporary(&self) -> Result<CharArray, CallbackFailure> {
        let selected = self.write_buffer.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(array) = selected { return Ok(array); }
        let array = CharArray::new(1024)?;
        let old = self.write_buffer.lock().unwrap_or_else(std::sync::PoisonError::into_inner).replace(array.clone());
        drop(old);
        Ok(array)
    }
}
impl Default for WriterBase { fn default() -> Self { Self::new() } }

/// The actual java.io.Writer virtual receiver, within the original shared CoreOj product.
pub trait Writer {
    fn writer_base(&self) -> &WriterBase;
    fn write_chars(&self, chars: Option<&CharArray>, off: i32, len: i32) -> WriteResult;
    fn flush(&self) -> WriteResult;
    fn close(&self) -> WriteResult;
    /// Writer() uses this object; PrintWriter overrides with its retained original out object.
    fn with_writer_lock(&self, body: &mut dyn FnMut()) {
        let _lock = self.writer_base().object_monitor.enter(); body();
    }
    fn write_int(&self, value: i32) -> WriteResult {
        under_lock(self, || {
            let array = self.writer_base().temporary()?;
            array.set(0, value as u16)?;
            self.write_chars(Some(&array), 0, 1)
        })
    }
    fn write_string(&self, text: Option<&[u16]>, off: i32, len: i32) -> WriteResult {
        under_lock(self, || {
            let array = if len <= 1024 { self.writer_base().temporary()? } else { CharArray::new(len)? };
            array.copy_string(0, text, off, off.wrapping_add(len))?;
            self.write_chars(Some(&array), 0, len)
        })
    }
    /// Original Writer.write(String) reads length before virtual ranged dispatch.
    fn write_string_all(&self, text: Option<&[u16]>) -> WriteResult {
        let length = text.ok_or_else(native_throwable_sdk::null_pointer_failure)?.len() as i32;
        self.write_string(text, 0, length)
    }
    /// Original overridable Writer.append(CharSequence), for the actual String
    /// arguments used here. Only this default body substitutes null before write;
    /// a concrete override receives the original nullable String argument.
    fn append_string(&self, text: Option<&[u16]>) -> WriteResult {
        self.write_string_all(Some(text.unwrap_or(&[110, 117, 108, 108])))
    }
    /// Original overridable Writer.append(char): its default body calls write(int).
    fn append_char(&self, value: u16) -> WriteResult { self.write_int(i32::from(value)) }
    /// Original instanceof PrintWriter capability; Writer itself has no error state.
    fn check_print_error(&self) -> Option<Result<bool, CallbackFailure>> { None }
}
pub fn under_lock<W: Writer + ?Sized, T>(writer: &W, body: impl FnOnce() -> T) -> T {
    let mut body = Some(body);
    let mut value = None;
    writer.with_writer_lock(&mut || { value = Some(body.take().expect("Writer lock invokes once")()); });
    value.expect("Writer lock invokes synchronously")
}
