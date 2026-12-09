// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/util/IndentingPrintWriter.java
//   Copyright (C) 2012 The Android Open Source Project

//! com/android/internal/util/IndentingPrintWriter.java: its deprecated thin
//! subclass delegates every member to the same android.util superclass.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use super::{IndentingPrintWriter as PlatformWriter, PairValue};
use native_core_oj::{native_handler_runtime::CallbackFailure,
    native_print_writer::writer::{CharArray, Writer, WriterBase, WriteResult}};
use std::{ops::Deref, sync::Arc};

/// - parent / owned original superclass / shared Writer and indentation fields / writer drop.
pub struct IndentingPrintWriter<'a> { parent: PlatformWriter<'a> }
impl<'a> IndentingPrintWriter<'a> {
    /// Original Writer/String constructor, with wrapping disabled.
    pub fn new(writer: Option<&'a dyn Writer>, single_indent: Option<&[u16]>) -> Result<Self, CallbackFailure> {
        Self::with_options(writer, single_indent, None, -1)
    }
    /// Original Writer/String/wrapLength constructor, with a null prefix.
    pub fn with_wrap(writer: Option<&'a dyn Writer>, single_indent: Option<&[u16]>, wrap_length: i32)
        -> Result<Self, CallbackFailure> { Self::with_options(writer, single_indent, None, wrap_length) }
    /// Original full constructor delegates to the same platform superclass.
    pub fn with_options(writer: Option<&'a dyn Writer>, single_indent: Option<&[u16]>,
        prefix: Option<&[u16]>, wrap_length: i32) -> Result<Self, CallbackFailure> {
        Ok(Self { parent: PlatformWriter::with_options(writer, single_indent, prefix, wrap_length)? })
    }
    /// Delegates setIndent(String), returning this same internal subclass.
    pub fn set_indent_text(&self, indent: Option<&[u16]>) -> Result<&Self, CallbackFailure> {
        self.parent.set_indent_text(indent)?; Ok(self)
    }
    /// Delegates setIndent(int), returning this same internal subclass.
    pub fn set_indent(&self, indent: i32) -> Result<&Self, CallbackFailure> {
        self.parent.set_indent(indent)?; Ok(self)
    }
    /// Delegates increaseIndent and returns this same internal subclass.
    pub fn increase_indent(&self) -> Result<&Self, CallbackFailure> { self.parent.increase_indent()?; Ok(self) }
    /// Delegates decreaseIndent and returns this same internal subclass.
    pub fn decrease_indent(&self) -> Result<&Self, CallbackFailure> { self.parent.decrease_indent()?; Ok(self) }
    /// Original printPair(String,Object) delegates platform print.
    pub fn print_pair(&self, key: Option<&[u16]>, value: PairValue<'_>) -> Result<&Self, CallbackFailure> {
        self.parent.print_pair(key, value)?; Ok(self)
    }
    /// Original Object[] overload retains the same shallow formatting and callback order.
    pub fn print_pair_objects(&self, key: Option<&[u16]>, length: Option<usize>,
        read: &mut dyn FnMut(usize) -> Result<Option<Arc<Vec<u16>>>, CallbackFailure>) -> Result<&Self, CallbackFailure> {
        self.parent.print_pair(key, PairValue::Objects { length, read })?; Ok(self)
    }
    /// Original printHexPair delegates platform printHexInt.
    pub fn print_hex_pair(&self, key: Option<&[u16]>, value: i32) -> Result<&Self, CallbackFailure> {
        self.parent.print_hex_int(key, value)?; Ok(self)
    }
}
impl<'a> Deref for IndentingPrintWriter<'a> { type Target = PlatformWriter<'a>; fn deref(&self) -> &Self::Target { &self.parent } }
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
        self.parent.println(text)
    }
}
impl Writer for IndentingPrintWriter<'_> {
    fn writer_base(&self) -> &WriterBase { self.parent.writer_base() }
    fn with_writer_lock(&self, body: &mut dyn FnMut()) { self.parent.with_writer_lock(body); }
    fn write_chars(&self, chars: Option<&CharArray>, off: i32, len: i32) -> WriteResult {
        Writer::write_chars(&self.parent, chars, off, len)
    }
    fn write_string(&self, text: Option<&[u16]>, off: i32, len: i32) -> WriteResult {
        Writer::write_string(&self.parent, text, off, len)
    }
    fn write_int(&self, value: i32) -> WriteResult { Writer::write_int(&self.parent, value) }
    fn flush(&self) -> WriteResult { Writer::flush(&self.parent) }
    fn close(&self) -> WriteResult { Writer::close(&self.parent) }
    fn check_print_error(&self) -> Option<Result<bool, CallbackFailure>> { self.parent.check_print_error() }
}
