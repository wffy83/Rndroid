/* Copyright (C) 2015 The Android Open Source Project
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at http://www.apache.org/licenses/LICENSE-2.0
 */
//! Original com/android/internal/util/LineBreakBufferedWriter.java, all declared members.
//! Like the source this subclass is not thread-safe. Reentrant out.write is supported;
//! no state or primitive-array loan is carried across a virtual call.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_line_break_buffered_writer;
#[cfg(not(native_framework_libcore))]
extern crate native_properties_abi;
#[cfg(not(native_framework_libcore))]
extern crate native_system_property_object_abi;

use native_core_oj::{native_handler_runtime::CallbackFailure, native_print_writer::{
    PrintWriter, writer::{CharArray, Writer as OriginalWriter, WriterBase, WriteError, WriteResult}},
    native_throwable_sdk as throwable};
use native_throwable_print_abi as printing;
use std::{cell::RefCell, ffi::c_void};

struct State { buffer: CharArray, index: i32, last_newline: i32 }
/// Original LineBreakBufferedWriter extending the SAME CoreOj PrintWriter.
/// - parent / owned original parent / out, Writer.lock, trouble, object monitor / writer drop.
/// - state.buffer / owned same physical char[] / pending data and stale unused prefix / resize/drop.
/// - separator / owned original mutable System property snapshot / println / writer drop.
/// The physical array may escape through out.write; resize preserves that allocation until
/// its last real holder ends. No closure back to this writer is stored.
pub struct Writer<'a> {
    parent: PrintWriter<'a>, state: RefCell<State>, limit: i32, separator: Option<Vec<u16>>,
}
impl<'a> Writer<'a> {
    /// Original two-argument constructor, with initial capacity 16.
    pub fn new(out: Option<&'a dyn OriginalWriter>, limit: i32) -> Result<Self, CallbackFailure> {
        Self::with_capacity(out, limit, 16)
    }
    /// Original three-argument constructor; null out precedes negative array size.
    pub fn with_capacity(out: Option<&'a dyn OriginalWriter>, limit: i32, initial: i32)
        -> Result<Self, CallbackFailure> {
        // super(out), allocation, then System.getProperty, in the original order.
        let parent = PrintWriter::from_writer(out)?;
        let buffer = CharArray::new(initial.min(limit))?;
        let separator = property_separator()?;
        Ok(Self { parent, state: RefCell::new(State { buffer, index: 0, last_newline: -1 }),
            limit, separator })
    }
    /// Inherited full non-null String write.
    pub fn write(&self, units: &[u16]) -> Result<(), CallbackFailure> {
        self.write_string(Some(units), 0, units.len() as i32)
    }
    /// Full String wrapper reads length before virtual ranged write, including null.
    pub fn write_string_all(&self, text: Option<&[u16]>) -> Result<(), CallbackFailure> {
        let length = text.ok_or_else(throwable::null_pointer_failure)?.len() as i32;
        self.write_string(text, 0, length)
    }
    /// Inherited full char[] write reads its length before virtual dispatch.
    pub fn write_chars_all(&self, chars: Option<&CharArray>) -> Result<(), CallbackFailure> {
        let length = chars.ok_or_else(throwable::null_pointer_failure)?.len();
        self.write_chars(chars, 0, length)
    }
    /// Original single-character override, including its distinct newline index.
    pub fn write_int(&self, value: i32) -> Result<(), CallbackFailure> {
        let (buffer, index) = { let state = self.state.borrow(); (state.buffer.clone(), state.index) };
        if index < buffer.len() {
            buffer.set(index, value as u16)?;
            let mut state = self.state.borrow_mut();
            state.index = state.index.wrapping_add(1);
            // Source quirk: write(int)'s lastNewline is ONE PAST the newline.
            if value as u16 == 10 { state.last_newline = state.index; }
            Ok(())
        } else {
            let chars = CharArray::from_units(&[value as u16])?;
            self.write_chars(Some(&chars), 0, 1)
        }
    }
    /// Original char[] ranged override, without eager whole-input validation.
    pub fn write_chars(&self, chars: Option<&CharArray>, off: i32, len: i32)
        -> Result<(), CallbackFailure> { self.write_source(Source::Array(chars), off, len) }
    /// Original String ranged override, preserving getChars/charAt failures and prefixes.
    pub fn write_string(&self, text: Option<&[u16]>, off: i32, len: i32)
        -> Result<(), CallbackFailure> { self.write_source(Source::String(text), off, len) }
    fn write_source(&self, source: Source<'_>, mut off: i32, mut len: i32)
        -> Result<(), CallbackFailure> {
        while self.state.borrow().index.wrapping_add(len) > self.limit {
            let max_length = self.limit.wrapping_sub(self.state.borrow().index);
            let mut next = -1;
            let mut i = 0i32;
            while i < max_length {
                if source.get(off.wrapping_add(i))? == 10 {
                    if self.state.borrow().index.wrapping_add(i) < self.limit { next = i; }
                    else { break; }
                }
                i = i.wrapping_add(1);
            }
            if next != -1 {
                self.append(source, off, next)?;
                let length = self.state.borrow().index;
                self.write_buffer(length)?;
                { let mut state = self.state.borrow_mut(); state.index = 0; state.last_newline = -1; }
                off = off.wrapping_add(next.wrapping_add(1));
                len = len.wrapping_sub(next.wrapping_add(1));
            } else {
                let last = self.state.borrow().last_newline;
                if last != -1 {
                    self.write_buffer(last)?;
                    // Re-read the field after out.write's possible reentry.
                    let remove = self.state.borrow().last_newline.wrapping_add(1);
                    self.remove_from_buffer(remove)?;
                    self.state.borrow_mut().last_newline = -1;
                } else {
                    let rest = self.limit.wrapping_sub(self.state.borrow().index);
                    self.append(source, off, rest)?;
                    let length = self.state.borrow().index;
                    self.write_buffer(length)?;
                    self.state.borrow_mut().index = 0;
                    off = off.wrapping_add(rest); len = len.wrapping_sub(rest);
                }
            }
        }
        if len > 0 {
            self.append(source, off, len)?;
            let mut i = len - 1;
            while i >= 0 {
                if source.get(off.wrapping_add(i))? == 10 {
                    let mut state = self.state.borrow_mut();
                    state.last_newline = state.index.wrapping_sub(len).wrapping_add(i); break;
                }
                i -= 1;
            }
        }
        Ok(())
    }
    fn append(&self, source: Source<'_>, off: i32, len: i32) -> Result<(), CallbackFailure> {
        let needed = self.state.borrow().index.wrapping_add(len);
        let length = self.state.borrow().buffer.len();
        if needed > length { self.ensure_capacity(needed)?; }
        let (buffer, index) = { let state = self.state.borrow(); (state.buffer.clone(), state.index) };
        match source {
            Source::Array(chars) => buffer.copy_from(index, chars, off, len)?,
            Source::String(text) => buffer.copy_string(index, text, off, off.wrapping_add(len))?,
        }
        let mut state = self.state.borrow_mut(); state.index = state.index.wrapping_add(len);
        Ok(())
    }
    fn ensure_capacity(&self, capacity: i32) -> Result<(), CallbackFailure> {
        let old = self.state.borrow().buffer.clone();
        let new_length = old.len().wrapping_mul(2).wrapping_add(2).max(capacity);
        let new = old.copy_of(new_length)?;
        let old = std::mem::replace(&mut self.state.borrow_mut().buffer, new); drop(old);
        Ok(())
    }
    fn remove_from_buffer(&self, remove: i32) -> Result<(), CallbackFailure> {
        let (buffer, index) = { let state = self.state.borrow(); (state.buffer.clone(), state.index) };
        let rest = index.wrapping_sub(remove);
        if rest > 0 { buffer.copy_from(0, Some(&buffer), index.wrapping_sub(rest), rest)?; }
        self.state.borrow_mut().index = rest.max(0);
        Ok(())
    }
    fn write_buffer(&self, length: i32) -> Result<(), CallbackFailure> {
        if length > 0 {
            let array = self.state.borrow().buffer.clone();
            self.parent.write_chars(Some(&array), 0, length)?;
        }
        Ok(())
    }
    /// Original println override writes the constructor's captured lineSeparator.
    pub fn newline(&self) -> Result<(), CallbackFailure> { self.write_string_all(self.separator.as_deref()) }
    /// Original flush retains physical storage and lastNewline, then calls super.flush.
    pub fn flush(&self) -> Result<(), CallbackFailure> {
        let length = self.state.borrow().index;
        self.write_buffer(length)?;
        self.state.borrow_mut().index = 0;
        // Preserve lastNewline AND unused physical characters, exactly as the source does.
        self.parent.flush()
    }
    /// Inherited close calls out.close, without virtually flushing this subclass's buffer.
    pub fn close(&self) -> Result<(), CallbackFailure> { self.parent.close() }
    /// Inherited checkError invokes this subclass's virtual flush.
    pub fn check_error(&self) -> Result<bool, CallbackFailure> { self.parent.check_error_with(|| self.flush()) }
    /// Inherited protected setError changes the same parent's trouble field.
    pub fn set_error(&self) { self.parent.set_error(); }
    /// Inherited protected clearError changes the same parent's trouble field.
    pub fn clear_error(&self) { self.parent.clear_error(); }
    /// Inherited print(String) substitutes the original literal null.
    pub fn print_string(&self, text: Option<&[u16]>) -> Result<(), CallbackFailure> {
        self.write(text.unwrap_or(&[110, 117, 108, 108]))
    }
    /// Inherited print(char) invokes the single-character override.
    pub fn print_char(&self, value: u16) -> Result<(), CallbackFailure> { self.write_int(value as i32) }
    /// Inherited print(int) writes its decimal String through the ranged override.
    pub fn print_int(&self, value: i32) -> Result<(), CallbackFailure> {
        self.write(&value.to_string().encode_utf16().collect::<Vec<_>>())
    }
    /// Inherited println(String) holds Writer.lock across print then virtual println.
    pub fn println_string(&self, text: Option<&[u16]>) -> Result<(), CallbackFailure> {
        self.parent.with_write_lock(|| { self.print_string(text)?; self.newline() })
    }
    /// # Safety
    /// The same writer remains immobile and live throughout the synchronous Throwable print.
    pub unsafe fn target(&self) -> printing::PrintStreamOrWriter {
        printing::PrintStreamOrWriter { receiver: (self as *const Self).cast(),
            with_lock: locked, object: println_object, text: println_text }
    }
}
impl native_core_oj::native_print_writer::PrintWriterReceiver for Writer<'_> {
    fn print_int(&self, value: i32) -> Result<(), CallbackFailure> {
        native_core_oj::native_print_writer::print_int(self, value)
    }
    fn print_long(&self, value: i64) -> Result<(), CallbackFailure> {
        native_core_oj::native_print_writer::print_long(self, value)
    }
    fn print_float(&self, value: f32) -> Result<(), CallbackFailure> {
        native_core_oj::native_print_writer::print_float(self, value)
    }
    fn println_empty(&self) -> Result<(), CallbackFailure> { self.newline() }
    fn print_char(&self, value: u16) -> Result<(), CallbackFailure> {
        native_core_oj::native_print_writer::print_char(self, value)
    }
    fn print_string(&self, text: Option<&[u16]>) -> Result<(), CallbackFailure> {
        native_core_oj::native_print_writer::print_string(self, text)
    }
    fn println_string(&self, text: Option<&[u16]>) -> Result<(), CallbackFailure> {
        Writer::println_string(self, text)
    }
}
impl OriginalWriter for Writer<'_> {
    fn writer_base(&self) -> &WriterBase { self.parent.writer_base() }
    fn with_writer_lock(&self, body: &mut dyn FnMut()) { self.parent.with_write_lock(body); }
    fn write_chars(&self, chars: Option<&CharArray>, off: i32, len: i32) -> WriteResult {
        Writer::write_chars(self, chars, off, len).map_err(WriteError::from)
    }
    fn write_string(&self, text: Option<&[u16]>, off: i32, len: i32) -> WriteResult {
        Writer::write_string(self, text, off, len).map_err(WriteError::from)
    }
    fn write_int(&self, value: i32) -> WriteResult { Writer::write_int(self, value).map_err(WriteError::from) }
    fn flush(&self) -> WriteResult { Writer::flush(self).map_err(WriteError::from) }
    fn close(&self) -> WriteResult { Writer::close(self).map_err(WriteError::from) }
    fn check_print_error(&self) -> Option<Result<bool, CallbackFailure>> { Some(self.check_error()) }
}
#[derive(Clone, Copy)]
enum Source<'a> { Array(Option<&'a CharArray>), String(Option<&'a [u16]>) }
impl Source<'_> {
    fn get(self, index: i32) -> Result<u16, CallbackFailure> {
        match self {
            Self::Array(array) => array.ok_or_else(throwable::null_pointer_failure)?.get(index),
            Self::String(text) => {
                let text = text.ok_or_else(throwable::null_pointer_failure)?;
                text.get(index as usize).copied().ok_or_else(|| throwable::string_index_out_of_bounds_message(Some(
                    &format!("length={}; index={index}", text.len()).encode_utf16().collect::<Vec<_>>())))
            },
        }
    }
}
fn property_separator() -> Result<Option<Vec<u16>>, CallbackFailure> {
    let key: Vec<u16> = "line.separator".encode_utf16().collect();
    let access = unsafe { crate::native_system_property_object_abi::native_system_get_property(key.as_ptr(), key.len()) };
    if access.code != 0 { return Err(throwable::null_pointer_failure()); }
    struct Value(crate::native_properties_abi::Value);
    impl Drop for Value { fn drop(&mut self) { unsafe { crate::native_properties_abi::native_properties_value_release(
        std::mem::replace(&mut self.0, crate::native_properties_abi::Value { units: std::ptr::null(), length: 0, reference: std::ptr::null() })); } } }
    let value = Value(access.value);
    if value.0.reference.is_null() { return Ok(None); }
    let mut separator = Vec::new();
    separator.try_reserve_exact(value.0.length).map_err(|_| throwable::out_of_memory_failure())?;
    if value.0.length != 0 { separator.extend_from_slice(unsafe {
        std::slice::from_raw_parts(value.0.units, value.0.length) }); }
    Ok(Some(separator))
}
fn completion(result: Result<(), CallbackFailure>) -> printing::CallResult {
    match result { Ok(()) => printing::CallResult::Complete,
        Err(original) => throwable::print_completion_from_callback_failure(original) }
}
// API: M:android.util.Log#e(String,String,Throwable)
unsafe extern "C" fn locked(raw: *const c_void, context: *mut c_void, body: printing::LockedBody)
    -> printing::CallResult {
    let writer = &*raw.cast::<Writer<'_>>();
    let _lock = writer.parent.writer_base().object_monitor().enter();
    body(context); printing::CallResult::Complete
}
// API: M:android.util.Log#e(String,String,Throwable)
unsafe extern "C" fn println_text(raw: *const c_void, units: *const u16, length: usize)
    -> printing::CallResult {
    let writer = &*raw.cast::<Writer<'_>>();
    let units = if units.is_null() { None } else { Some(std::slice::from_raw_parts(units, length)) };
    completion(writer.println_string(units))
}
// API: M:android.util.Log#e(String,String,Throwable)
unsafe extern "C" fn println_object(raw: *const c_void, object: *const c_void, format: printing::Format)
    -> printing::CallResult {
    struct Text(printing::Text);
    impl Drop for Text { fn drop(&mut self) { if let Some(release) = self.0.release { unsafe { release(self.0.context); } } } }
    // Inherited println(Object) formats before Writer.lock, under Throwable's object monitor.
    let formatted = format(object); let text = Text(formatted.text);
    if !formatted.failure.payload.is_null() { return printing::CallResult::Format(formatted.failure); }
    if formatted.code != printing::FormatCode::Complete { return printing::CallResult::FormatCode(formatted.code); }
    println_text(raw, text.0.units, text.0.length)
}
