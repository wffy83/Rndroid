// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/IndentingPrintWriter.java
//   Copyright (C) 2020 The Android Open Source Project

//! frameworks/base/core/java/android/util/IndentingPrintWriter.java.
//! The same CoreOj PrintWriter owns out, Writer.lock, trouble and its object
//! monitor. This subclass owns only its original indentation and wrap state.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_indenting_print_writer;

use native_core_oj::{native_handler_runtime::CallbackFailure, native_print_writer::{
    PrintWriter, writer::{CharArray, Writer, WriterBase, WriteError, WriteResult}},
    native_string_writer::StringWriter, native_throwable_sdk as throwable};
use std::sync::{Arc, Mutex};

pub mod internal;
pub use internal::IndentingPrintWriter as InternalIndentingPrintWriter;
const NULL: &[u16] = &[110, 117, 108, 108];

/// Synchronous original Object argument, with actual primitive-array types
/// supplied by their caller. No value or formatter is retained by the writer.
/// Object callbacks execute the original virtual String.valueOf/toString;
/// an Object[] callback reads the current element only at the requested index.
pub enum PairValue<'a> {
    /// Null Object, converted to the original literal "null".
    Null,
    /// Non-array Object's original virtual toString, including a null String result.
    Object(&'a mut dyn FnMut() -> Result<Option<Arc<Vec<u16>>>, CallbackFailure>),
    /// Actual boolean[] argument.
    Booleans(Option<&'a [bool]>),
    /// Actual byte[] argument, rendered as signed byte values.
    Bytes(Option<&'a [u8]>),
    /// Actual char[] argument, preserving every UTF-16 code unit.
    Chars(Option<&'a [u16]>),
    /// Actual double[] argument, formatted by the shared Core owner.
    Doubles(Option<&'a [f64]>),
    /// Actual float[] argument, formatted by the shared Core owner.
    Floats(Option<&'a [f32]>),
    /// Actual int[] argument.
    Ints(Option<&'a [i32]>),
    /// Actual long[] argument.
    Longs(Option<&'a [i64]>),
    /// Actual short[] argument.
    Shorts(Option<&'a [i16]>),
    /// String[] specialization of the original shallow Object[] formatter.
    Strings(Option<&'a [Option<Vec<u16>>]>),
    /// Actual Object[] with each element read and formatted at its original turn.
    Objects {
        /// Original fixed array length; None represents a null array.
        length: Option<usize>,
        /// Synchronous original element String.valueOf operation; failures remain unchanged.
        read: &'a mut dyn FnMut(usize)
        -> Result<Option<Arc<Vec<u16>>>, CallbackFailure> },
}
impl PairValue<'_> {
    fn string(self) -> Result<Option<Arc<Vec<u16>>>, CallbackFailure> {
        use native_core_oj::native_arrays as arrays;
        Ok(match self {
            Self::Null | Self::Booleans(None) | Self::Bytes(None) | Self::Chars(None)
                | Self::Doubles(None) | Self::Floats(None) | Self::Ints(None) | Self::Longs(None)
                | Self::Shorts(None) | Self::Strings(None) | Self::Objects { length: None, .. } => None,
            Self::Object(format) => return format(),
            Self::Booleans(value) => Some(arrays::boolean_array_to_string(value)?),
            Self::Bytes(value) => Some(arrays::byte_array_to_string(value)?),
            Self::Chars(value) => Some(arrays::char_array_to_string(value)?),
            Self::Doubles(value) => Some(arrays::double_array_to_string(value)?),
            Self::Floats(value) => Some(arrays::float_array_to_string(value)?),
            Self::Ints(value) => Some(arrays::int_array_to_string(value)?),
            Self::Longs(value) => Some(arrays::long_array_to_string(value)?),
            Self::Shorts(value) => Some(arrays::short_array_to_string(value)?),
            Self::Strings(value) => Some(arrays::string_array_to_string(value)?),
            Self::Objects { length, read } => Some(arrays::object_array_to_string(length, read)?),
        })
    }
}

struct Fields {
    indent: Vec<u16>, current_indent: Option<CharArray>, current_length: i32, empty_line: bool,
}
/// Original android.util.IndentingPrintWriter; the internal subclass shares
/// this SAME superclass rather than keeping another Writer or indentation state.
/// - parent / owned original superclass / out, Writer.lock and trouble / writer drop.
/// - single_indent / owned nullable immutable units / increase/decrease / writer drop.
/// - fields.indent / owned private StringBuilder value / current indent / writer drop.
/// - fields.current_indent / owned same char[] cache / virtual out.write / invalidate or last holder.
/// - single_char / owned same char[1] / write(int) virtual argument / writer or last holder drop.
/// Field/array guards never cross out.write, formatting or another user callback.
pub struct IndentingPrintWriter<'a> {
    parent: PrintWriter<'a>, single_indent: Option<Vec<u16>>, wrap_length: i32,
    fields: Mutex<Fields>, single_char: CharArray,
}
impl IndentingPrintWriter<'static> {
    /// Existing same-Core StringWriter consumer, using the original two-argument constructor.
    pub fn new(writer: Arc<StringWriter>, single_indent: &[u16]) -> Result<Self, CallbackFailure> {
        Self::construct(PrintWriter::from_resident(writer), Some(single_indent), None, -1)
    }
}
impl<'a> IndentingPrintWriter<'a> {
    /// Original Writer constructor: two spaces, null prefix, wrapping disabled.
    pub fn from_writer(writer: Option<&'a dyn Writer>) -> Result<Self, CallbackFailure> {
        Self::with_options(writer, Some(&[32, 32]), None, -1)
    }
    /// Original Writer/String constructor.
    pub fn with_indent(writer: Option<&'a dyn Writer>, single_indent: Option<&[u16]>)
        -> Result<Self, CallbackFailure> { Self::with_options(writer, single_indent, None, -1) }
    /// Original Writer/String/prefix constructor.
    pub fn with_prefix(writer: Option<&'a dyn Writer>, single_indent: Option<&[u16]>, prefix: Option<&[u16]>)
        -> Result<Self, CallbackFailure> { Self::with_options(writer, single_indent, prefix, -1) }
    /// Original Writer/String/wrapLength constructor.
    pub fn with_wrap(writer: Option<&'a dyn Writer>, single_indent: Option<&[u16]>, wrap_length: i32)
        -> Result<Self, CallbackFailure> { Self::with_options(writer, single_indent, None, wrap_length) }
    /// Original full constructor: super, field initializers, then optional prefix append.
    pub fn with_options(writer: Option<&'a dyn Writer>, single_indent: Option<&[u16]>,
        prefix: Option<&[u16]>, wrap_length: i32) -> Result<Self, CallbackFailure> {
        Self::construct(PrintWriter::from_writer(writer)?, single_indent, prefix, wrap_length)
    }
    fn construct(parent: PrintWriter<'a>, single_indent: Option<&[u16]>, prefix: Option<&[u16]>,
        wrap_length: i32) -> Result<Self, CallbackFailure> {
        let mut indent = Vec::new();
        indent.try_reserve_exact(16).map_err(|_| throwable::out_of_memory_failure())?;
        let single_char = CharArray::new(1)?;
        let single_indent = single_indent.map(copy).transpose()?;
        if let Some(prefix) = prefix { append(&mut indent, prefix)?; }
        Ok(Self { parent, single_indent, wrap_length, single_char,
            fields: Mutex::new(Fields { indent, current_indent: None, current_length: 0, empty_line: true }) })
    }
    /// Original setIndent(String): clear, append (null becomes "null"), then invalidate.
    pub fn set_indent_text(&self, indent: Option<&[u16]>) -> Result<&Self, CallbackFailure> {
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.indent.clear();
            append(&mut fields.indent, indent.unwrap_or(NULL))?;
            fields.current_indent.take()
        };
        drop(retired); Ok(self)
    }
    /// Original setIndent(int), including negative counts and cache invalidation only by increase.
    pub fn set_indent(&self, indent: i32) -> Result<&Self, CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).indent.clear();
        for _ in 0..indent { self.increase_indent()?; }
        Ok(self)
    }
    /// Appends one singleIndent and invalidates the cached char[] after success.
    pub fn increase_indent(&self) -> Result<&Self, CallbackFailure> {
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            append(&mut fields.indent, self.single_indent.as_deref().unwrap_or(NULL))?;
            fields.current_indent.take()
        };
        drop(retired); Ok(self)
    }
    /// Deletes singleIndent.length units from the beginning, clamping to current length.
    pub fn decrease_indent(&self) -> Result<&Self, CallbackFailure> {
        let length = self.single_indent.as_ref().ok_or_else(throwable::null_pointer_failure)?.len();
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let length = length.min(fields.indent.len());
            fields.indent.drain(..length);
            fields.current_indent.take()
        };
        drop(retired); Ok(self)
    }
    /// Original print(String,Object). Conversion finishes before concatenation or writing.
    pub fn print_pair(&self, key: Option<&[u16]>, value: PairValue<'_>) -> Result<&Self, CallbackFailure> {
        let value = value.string()?;
        let mut text = Vec::new();
        append(&mut text, key.unwrap_or(NULL))?;
        append(&mut text, &[61])?;
        append(&mut text, value.as_ref().map_or(NULL, |value| value.as_slice()))?;
        append(&mut text, &[32])?;
        self.print_string(Some(&text))?; Ok(self)
    }
    /// Prints key=0x followed by Integer.toHexString's unsigned bits and a space.
    pub fn print_hex_int(&self, key: Option<&[u16]>, value: i32) -> Result<&Self, CallbackFailure> {
        let mut text = Vec::new();
        append(&mut text, key.unwrap_or(NULL))?;
        append(&mut text, &[61, 48, 120])?;
        append(&mut text, &format!("{:x}", value as u32).encode_utf16().collect::<Vec<_>>())?;
        append(&mut text, &[32])?;
        self.print_string(Some(&text))?; Ok(self)
    }
    /// Inherited print(String), including null's literal substitution.
    pub fn print_string(&self, text: Option<&[u16]>) -> Result<(), CallbackFailure> {
        self.write_string_all(Some(text.unwrap_or(NULL)))
    }
    /// Existing full-String convenience, with the same original virtual ranged write.
    pub fn write(&self, text: &[u16]) -> Result<(), CallbackFailure> { self.write_string_all(Some(text)) }
    /// Inherited full String write reads its length before the virtual ranged write.
    pub fn write_string_all(&self, text: Option<&[u16]>) -> Result<(), CallbackFailure> {
        let length = text.ok_or_else(throwable::null_pointer_failure)?.len() as i32;
        self.write_string(text, 0, length)
    }
    /// Inherited full char[] write reads its length before the virtual ranged write.
    pub fn write_chars_all(&self, chars: Option<&CharArray>) -> Result<(), CallbackFailure> {
        let length = chars.ok_or_else(throwable::null_pointer_failure)?.len();
        self.write_chars(chars, 0, length)
    }
    /// Original println override uses LF, independently of System.lineSeparator.
    pub fn newline(&self) -> Result<(), CallbackFailure> { self.write_int(10) }
    /// Inherited println(String) holds the original out monitor across its virtual calls.
    pub fn println(&self, text: Option<&[u16]>) -> Result<(), CallbackFailure> {
        self.parent.with_write_lock(|| { self.print_string(text)?; self.newline() })
    }
    /// Stores the low char bits in the same single-character array before virtual writing.
    pub fn write_int(&self, value: i32) -> Result<(), CallbackFailure> {
        self.single_char.set(0, value as u16)?;
        self.write_chars(Some(&self.single_char), 0, 1)
    }
    /// Source quirk: getChars' end is len-off, not off+len. The remaining new
    /// char[len] elements stay zero and are still passed through the char[] override.
    pub fn write_string(&self, text: Option<&[u16]>, off: i32, len: i32) -> Result<(), CallbackFailure> {
        let buffer = CharArray::new(len)?;
        buffer.copy_string(0, text, off, len.wrapping_sub(off))?;
        self.write_chars(Some(&buffer), 0, len)
    }
    /// Original char[] scan, indentation and wrapping, without eager range validation.
    pub fn write_chars(&self, buffer: Option<&CharArray>, offset: i32, count: i32)
        -> Result<(), CallbackFailure> {
        let indent_length = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).indent.len() as i32;
        let buffer_end = offset.wrapping_add(count);
        let mut line_start = offset;
        let mut line_end = offset;
        while line_end < buffer_end {
            let ch = buffer.ok_or_else(throwable::null_pointer_failure)?.get(line_end)?;
            line_end = line_end.wrapping_add(1);
            {
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.current_length = fields.current_length.wrapping_add(1);
            }
            if ch == 10 {
                self.maybe_write_indent()?;
                self.parent.write_chars(buffer, line_start, line_end.wrapping_sub(line_start))?;
                line_start = line_end;
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.empty_line = true; fields.current_length = 0;
            }
            let (length, empty) = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (fields.current_length, fields.empty_line)
            };
            if self.wrap_length > 0 && length >= self.wrap_length.wrapping_sub(indent_length) {
                if !empty {
                    self.parent.write_int(10)?;
                    let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    fields.empty_line = true; fields.current_length = line_end.wrapping_sub(line_start);
                } else {
                    self.maybe_write_indent()?;
                    self.parent.write_chars(buffer, line_start, line_end.wrapping_sub(line_start))?;
                    self.parent.write_int(10)?;
                    let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    fields.empty_line = true; line_start = line_end; fields.current_length = 0;
                }
            }
        }
        if line_start != line_end {
            self.maybe_write_indent()?;
            self.parent.write_chars(buffer, line_start, line_end.wrapping_sub(line_start))?;
        }
        Ok(())
    }
    fn maybe_write_indent(&self) -> Result<(), CallbackFailure> {
        let indent = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !fields.empty_line { return Ok(()); }
            fields.empty_line = false;
            if fields.indent.is_empty() { return Ok(()); }
            if fields.current_indent.is_none() { fields.current_indent = Some(CharArray::from_units(&fields.indent)?); }
            fields.current_indent.as_ref().expect("original nonempty indent cache").clone()
        };
        self.parent.write_chars(Some(&indent), 0, indent.len())
    }
    /// Inherited flush uses the same original PrintWriter and output.
    pub fn flush(&self) -> Result<(), CallbackFailure> { self.parent.flush() }
    /// Inherited close retires the same parent's output after a successful close.
    pub fn close(&self) -> Result<(), CallbackFailure> { self.parent.close() }
    /// Inherited checkError flushes before consulting the original parent/output error state.
    pub fn check_error(&self) -> Result<bool, CallbackFailure> { self.parent.check_error_with(|| self.flush()) }
    /// Sets the original parent's protected trouble field.
    pub fn set_error(&self) { self.parent.set_error(); }
    /// Clears the original parent's protected trouble field.
    pub fn clear_error(&self) { self.parent.clear_error(); }
}
impl native_core_oj::native_print_writer::PrintWriterReceiver for IndentingPrintWriter<'_> {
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
        self.println(text)
    }
}
impl Writer for IndentingPrintWriter<'_> {
    fn writer_base(&self) -> &WriterBase { self.parent.writer_base() }
    fn with_writer_lock(&self, body: &mut dyn FnMut()) { self.parent.with_write_lock(body); }
    fn write_chars(&self, chars: Option<&CharArray>, off: i32, len: i32) -> WriteResult {
        IndentingPrintWriter::write_chars(self, chars, off, len).map_err(WriteError::from)
    }
    fn write_string(&self, text: Option<&[u16]>, off: i32, len: i32) -> WriteResult {
        IndentingPrintWriter::write_string(self, text, off, len).map_err(WriteError::from)
    }
    fn write_int(&self, value: i32) -> WriteResult { IndentingPrintWriter::write_int(self, value).map_err(WriteError::from) }
    fn flush(&self) -> WriteResult { IndentingPrintWriter::flush(self).map_err(WriteError::from) }
    fn close(&self) -> WriteResult { IndentingPrintWriter::close(self).map_err(WriteError::from) }
    fn check_print_error(&self) -> Option<Result<bool, CallbackFailure>> { Some(self.check_error()) }
}
fn append(output: &mut Vec<u16>, value: &[u16]) -> Result<(), CallbackFailure> {
    output.try_reserve(value.len()).map_err(|_| throwable::out_of_memory_failure())?;
    output.extend_from_slice(value); Ok(())
}
fn copy(value: &[u16]) -> Result<Vec<u16>, CallbackFailure> {
    let mut output = Vec::new(); append(&mut output, value)?; Ok(output)
}
