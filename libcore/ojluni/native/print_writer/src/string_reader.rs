// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! java/io/StringReader.java, using the same Core character-array and monitor.
use crate::native_core_oj::native_print_writer::{reader::Reader, writer::CharArray};
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use crate::native_core_oj::native_java_lang_string::value::SharedUtf16;
use std::sync::Mutex;

/// `string` / original member / immutable input characters / close or final drop.
struct Fields { string: Option<SharedUtf16>, length: i32, next: i32, mark: i32 }
/// Original StringReader, including every declared override and constructor.
/// - lock / owned original Reader.lock monitor / synchronized overrides / final drop.
/// - fields / owned original StringReader fields / cursor and retained String / close or final drop.
pub struct StringReader { lock: Monitor, fields: Mutex<Fields> }
impl StringReader {
    /// The same original Reader.lock, also used when synchronizing on this reader.
    pub fn object_monitor(&self) -> &Monitor { &self.lock }
    /// Original nullable String constructor; s.length() throws before escape.
    pub fn new(string: Option<SharedUtf16>) -> Result<Self, CallbackFailure> {
        let length = string.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.as_slice().len() as i32;
        Ok(Self { lock: Monitor::new(), fields: Mutex::new(Fields { string, length, next: 0, mark: 0 }) })
    }
    /// Original read() override and end-of-input result.
    pub fn read(&self) -> Result<i32, CallbackFailure> {
        let _lock = self.lock.enter();
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        ensure_open(&fields)?;
        if fields.next >= fields.length { return Ok(-1); }
        let unit = fields.string.as_ref().unwrap().as_slice()[fields.next as usize];
        fields.next += 1;
        Ok(i32::from(unit))
    }
    /// Original bulk override: open check, short-circuit range checks, copy, then cursor.
    pub fn read_chars(&self, output: Option<&CharArray>, off: i32, len: i32)
        -> Result<i32, CallbackFailure> {
        let _lock = self.lock.enter();
        let (source, next, count) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            ensure_open(&fields)?;
            if off < 0 { return Err(native_throwable_sdk::index_out_of_bounds_failure()); }
            let output = output.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let end = off.wrapping_add(len);
            if off > output.len() || len < 0 || end > output.len() || end < 0 {
                return Err(native_throwable_sdk::index_out_of_bounds_failure());
            }
            if len == 0 { return Ok(0); }
            if fields.next >= fields.length { return Ok(-1); }
            (fields.string.as_ref().unwrap().clone(), fields.next, (fields.length - fields.next).min(len))
        };
        output.unwrap().copy_string(off, Some(source.as_slice()), next, next + count)?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).next += count;
        Ok(count)
    }
    /// Original signed skip: backwards movement is allowed; EOF always returns zero.
    pub fn skip(&self, count: i64) -> Result<i64, CallbackFailure> {
        let _lock = self.lock.enter();
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        ensure_open(&fields)?;
        if fields.next >= fields.length { return Ok(0); }
        let count = count.min(i64::from(fields.length - fields.next)).max(-i64::from(fields.next));
        fields.next += count as i32;
        Ok(count)
    }
    /// Original ready() is true even when the open string is exhausted.
    pub fn ready(&self) -> Result<bool, CallbackFailure> {
        let _lock = self.lock.enter();
        ensure_open(&self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner))?;
        Ok(true)
    }
    /// Original markSupported(), including after close.
    pub fn mark_supported(&self) -> bool { true }
    /// Original negative-limit error precedes synchronization and the open check.
    pub fn mark(&self, limit: i32) -> Result<(), CallbackFailure> {
        if limit < 0 {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"Read-ahead limit < 0".encode_utf16().collect::<Vec<_>>())));
        }
        let _lock = self.lock.enter();
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        ensure_open(&fields)?;
        fields.mark = fields.next;
        Ok(())
    }
    /// Original reset() to the most recent mark, initially zero.
    pub fn reset(&self) -> Result<(), CallbackFailure> {
        let _lock = self.lock.enter();
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        ensure_open(&fields)?;
        fields.next = fields.mark;
        Ok(())
    }
    /// Original close only clears str, and remains idempotent.
    pub fn close(&self) -> Result<(), CallbackFailure> {
        let _lock = self.lock.enter();
        let old = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).string.take();
        drop(old);
        Ok(())
    }
}
fn ensure_open(fields: &Fields) -> Result<(), CallbackFailure> {
    if fields.string.is_some() { Ok(()) } else { Err(native_throwable_sdk::io_message(Some(
        &"Stream closed".encode_utf16().collect::<Vec<_>>()))) }
}
impl Reader for StringReader {
    fn read_chars(&self, output: Option<&CharArray>, off: i32, len: i32)
        -> Result<i32, CallbackFailure> { self.read_chars(output, off, len) }
    fn close(&self) -> Result<(), CallbackFailure> { self.close() }
}
