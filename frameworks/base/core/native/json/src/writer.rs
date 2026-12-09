// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/JsonWriter.java
//   Copyright (C) 2010 The Android Open Source Project

//! frameworks/base/core/java/android/util/JsonWriter.java, all declared members.
//! The original stream is not thread-safe. No field or array loan crosses an
//! output operation or the original Number.toString callback.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use native_core_oj::{native_handler_runtime::CallbackFailure, native_print_writer::writer::{Writer, WriteError},
    native_string_writer::StringWriter, native_throwable_sdk as throwable};
use crate::native_util_primitives::json_scope::JsonScope;
use std::{cell::{Cell, RefCell}, sync::Arc};
const NULL: &[u16] = &[110, 117, 108, 108];

enum Output<'a> { Writer(&'a dyn Writer), String(Arc<StringWriter>) }
impl Output<'_> {
    fn write(&self, value: Option<&[u16]>) -> Result<(), CallbackFailure> {
        match self {
            Self::Writer(out) => out.write_string_all(value).map_err(WriteError::into_original),
            Self::String(out) => if out.write_units(value.unwrap_or(NULL)) { Ok(()) }
                else { Err(throwable::out_of_memory_failure()) },
        }
    }
    fn write_int(&self, value: u16) -> Result<(), CallbackFailure> {
        match self {
            Self::Writer(out) => out.write_int(i32::from(value)).map_err(WriteError::into_original),
            Self::String(_) => self.write(Some(&[value])),
        }
    }
    fn append_string(&self, value: Option<&[u16]>) -> Result<(), CallbackFailure> {
        match self {
            Self::Writer(out) => out.append_string(value).map_err(WriteError::into_original),
            // Original StringWriter.append(CharSequence) calls write(String.valueOf(csq)).
            Self::String(_) => self.write(Some(value.unwrap_or(NULL))),
        }
    }
    fn append_char(&self, value: u16) -> Result<(), CallbackFailure> {
        match self {
            Self::Writer(out) => out.append_char(value).map_err(WriteError::into_original),
            Self::String(_) => self.write_int(value),
        }
    }
    fn flush(&self) -> Result<(), CallbackFailure> {
        match self { Self::Writer(out) => out.flush().map_err(WriteError::into_original),
            Self::String(_) => Ok(()) } // Original StringWriter.flush is empty.
    }
    fn close(&self) -> Result<(), CallbackFailure> {
        match self { Self::Writer(out) => out.close().map_err(WriteError::into_original),
            Self::String(_) => Ok(()) } // Original StringWriter.close is empty.
    }
}

/// Original JsonWriter. Drop releases its references and never invents close or flush.
/// - out / member loan or owned same-Core StringWriter / original virtual output / writer drop.
/// - stack / owned private ArrayList value / live JSON nesting scopes / writer drop.
/// - indent / owned immutable String units / pretty-print indentation / replacement or writer drop.
/// - separator / immutable literal member / original name/value separator / writer drop.
pub struct JsonWriter<'a> {
    out: Output<'a>, stack: RefCell<Vec<JsonScope>>, indent: RefCell<Option<Arc<Vec<u16>>>>,
    separator: Cell<&'static [u16]>, lenient: Cell<bool>,
}
impl JsonWriter<'static> {
    /// Same constructor for an actual Core StringWriter, retaining its original object.
    /// This representation adds no stream or private output buffer.
    pub fn from_string_writer(out: Option<Arc<StringWriter>>) -> Result<Self, CallbackFailure> {
        Self::construct(out.map(Output::String))
    }
}
impl<'a> JsonWriter<'a> {
    /// Original Writer constructor. Its stack initializer precedes the null-out check.
    pub fn new(out: Option<&'a dyn Writer>) -> Result<Self, CallbackFailure> {
        Self::construct(out.map(Output::Writer))
    }
    fn construct(out: Option<Output<'a>>) -> Result<Self, CallbackFailure> {
        let mut stack = Vec::new();
        stack.try_reserve_exact(10).map_err(|_| throwable::out_of_memory_failure())?;
        stack.push(JsonScope::EmptyDocument);
        let out = out.ok_or_else(|| throwable::null_pointer_message(Some(&units("out == null"))))?;
        Ok(Self { out, stack: RefCell::new(stack), indent: RefCell::new(None),
            separator: Cell::new(&[58]), lenient: Cell::new(false) })
    }
    /// Original setIndent. Nonempty immutable input is retained without copying its String value.
    pub fn set_indent(&self, indent: Option<Arc<Vec<u16>>>) -> Result<(), CallbackFailure> {
        let indent = indent.ok_or_else(throwable::null_pointer_failure)?;
        let (indent, separator) = if indent.is_empty() { (None, &[58][..]) }
            else { (Some(indent), &[58, 32][..]) };
        let old = self.indent.replace(indent);
        self.separator.set(separator); drop(old); Ok(())
    }
    /// Permits scalar roots and non-finite numeric values, as in the original setter.
    pub fn set_lenient(&self, value: bool) { self.lenient.set(value); }
    /// Returns the current original lenient flag.
    pub fn is_lenient(&self) -> bool { self.lenient.get() }
    /// Opens an array and commits the original scope before writing its bracket.
    pub fn begin_array(&self) -> Result<&Self, CallbackFailure> { self.open(JsonScope::EmptyArray, &[91]) }
    /// Closes only an actual empty or nonempty array scope.
    pub fn end_array(&self) -> Result<&Self, CallbackFailure> {
        self.close_scope(JsonScope::EmptyArray, JsonScope::NonemptyArray, &[93])
    }
    /// Opens an object and commits the original scope before writing its bracket.
    pub fn begin_object(&self) -> Result<&Self, CallbackFailure> { self.open(JsonScope::EmptyObject, &[123]) }
    /// Closes only an actual empty or nonempty object scope.
    pub fn end_object(&self) -> Result<&Self, CallbackFailure> {
        self.close_scope(JsonScope::EmptyObject, JsonScope::NonemptyObject, &[125])
    }
    fn open(&self, empty: JsonScope, bracket: &[u16]) -> Result<&Self, CallbackFailure> {
        self.before_value(true)?;
        {
            let mut stack = self.stack.borrow_mut();
            stack.try_reserve(1).map_err(|_| throwable::out_of_memory_failure())?;
            stack.push(empty);
        }
        self.out.write(Some(bracket))?; Ok(self)
    }
    fn close_scope(&self, empty: JsonScope, nonempty: JsonScope, bracket: &[u16]) -> Result<&Self, CallbackFailure> {
        let context = self.peek()?;
        if context != empty && context != nonempty { return Err(self.nesting_problem()?); }
        self.stack.borrow_mut().pop();
        if context == nonempty { self.newline()?; }
        self.out.write(Some(bracket))?; Ok(self)
    }
    fn peek(&self) -> Result<JsonScope, CallbackFailure> {
        let top = self.stack.borrow().last().copied();
        top.ok_or_else(empty_stack)
    }
    fn replace_top(&self, value: JsonScope) -> Result<(), CallbackFailure> {
        let mut stack = self.stack.borrow_mut();
        match stack.last_mut() { Some(top) => { *top = value; Ok(()) }, None => Err(empty_stack()) }
    }
    /// Emits a nonnull property name after the original beforeName transition.
    pub fn name(&self, name: Option<&[u16]>) -> Result<&Self, CallbackFailure> {
        let name = name.ok_or_else(|| throwable::null_pointer_message(Some(&units("name == null"))))?;
        self.before_name()?; self.string(name)?; Ok(self)
    }
    /// Original nullable String value; null delegates to nullValue.
    pub fn value_string(&self, value: Option<&[u16]>) -> Result<&Self, CallbackFailure> {
        let Some(value) = value else { return self.null_value(); };
        self.before_value(false)?; self.string(value)?; Ok(self)
    }
    /// Emits the null literal, preserving the original state transition on I/O failure.
    pub fn null_value(&self) -> Result<&Self, CallbackFailure> {
        self.before_value(false)?; self.out.write(Some(NULL))?; Ok(self)
    }
    /// Emits the original boolean literal.
    pub fn value_bool(&self, value: bool) -> Result<&Self, CallbackFailure> {
        self.before_value(false)?;
        self.out.write(Some(if value { &[116, 114, 117, 101] } else { &[102, 97, 108, 115, 101] }))?;
        Ok(self)
    }
    /// Original double overload, using the same shared Double.toString algorithm.
    pub fn value_double(&self, value: f64) -> Result<&Self, CallbackFailure> {
        if !self.lenient.get() && (value.is_nan() || value.is_infinite()) {
            return Err(throwable::illegal_argument_message(Some(&numeric_message(Some(&double(value)?))?)));
        }
        self.before_value(false)?;
        self.out.append_string(Some(&double(value)?))?; Ok(self)
    }
    /// Original long overload; conversion follows beforeValue's output and state changes.
    pub fn value_long(&self, value: i64) -> Result<&Self, CallbackFailure> {
        self.before_value(false)?;
        self.out.write(Some(&units(&value.to_string())))?; Ok(self)
    }
    /// Original nullable Number overload. The callback is the actual receiver's
    /// virtual toString, called again only for the original non-finite error message.
    /// Its returned null String and failures retain their original meaning and order.
    pub fn value_number(&self, value: Option<&mut dyn FnMut() -> Result<Option<Arc<Vec<u16>>>, CallbackFailure>>)
        -> Result<&Self, CallbackFailure> {
        let Some(format) = value else { return self.null_value(); };
        let text = format()?;
        if !self.lenient.get() {
            let text = text.as_ref().ok_or_else(throwable::null_pointer_failure)?;
            if ["-Infinity", "Infinity", "NaN"].iter().any(|value| text.iter().copied().eq(value.encode_utf16())) {
                let diagnostic = format()?;
                return Err(throwable::illegal_argument_message(Some(&numeric_message(diagnostic.as_deref().map(Vec::as_slice))?)));
            }
        }
        self.before_value(false)?;
        self.out.append_string(text.as_ref().map(|value| value.as_slice()))?;
        Ok(self)
    }
    /// Original flush only delegates to the actual output; it does not validate the document.
    pub fn flush(&self) -> Result<(), CallbackFailure> { self.out.flush() }
    /// Original close calls out.close first, then rejects an incomplete document.
    /// The source neither clears the stack nor marks this writer closed.
    pub fn close(&self) -> Result<(), CallbackFailure> {
        self.out.close()?;
        if self.peek()? != JsonScope::NonemptyDocument {
            return Err(throwable::io_message(Some(&units("Incomplete document"))));
        }
        Ok(())
    }
    fn string(&self, value: &[u16]) -> Result<(), CallbackFailure> {
        self.out.write(Some(&[34]))?;
        for ch in value {
            match *ch {
                34 | 92 => { self.out.write_int(92)?; self.out.write_int(*ch)?; },
                9 => self.out.write(Some(&[92, 116]))?,
                8 => self.out.write(Some(&[92, 98]))?,
                10 => self.out.write(Some(&[92, 110]))?,
                13 => self.out.write(Some(&[92, 114]))?,
                12 => self.out.write(Some(&[92, 102]))?,
                0x2028 | 0x2029 | 0..=0x1f => {
                    const HEX: &[u8] = b"0123456789abcdef";
                    self.out.write(Some(&[92, 117, u16::from(HEX[(ch >> 12) as usize]),
                        u16::from(HEX[((ch >> 8) & 15) as usize]), u16::from(HEX[((ch >> 4) & 15) as usize]),
                        u16::from(HEX[(ch & 15) as usize])]))?;
                },
                _ => self.out.write_int(*ch)?,
            }
        }
        self.out.write(Some(&[34]))
    }
    fn newline(&self) -> Result<(), CallbackFailure> {
        let pretty = self.indent.borrow().is_some();
        if !pretty { return Ok(()); }
        self.out.write(Some(&[10]))?;
        let mut index = 1;
        while index < self.stack_len() {
            let indent = self.indent.borrow().clone();
            self.out.write(indent.as_ref().map(|value| value.as_slice()))?;
            index += 1;
        }
        Ok(())
    }
    fn before_name(&self) -> Result<(), CallbackFailure> {
        let context = self.peek()?;
        if context == JsonScope::NonemptyObject { self.out.write_int(44)?; }
        else if context != JsonScope::EmptyObject { return Err(self.nesting_problem()?); }
        self.newline()?; self.replace_top(JsonScope::DanglingName)
    }
    fn before_value(&self, root: bool) -> Result<(), CallbackFailure> {
        match self.peek()? {
            JsonScope::EmptyDocument => {
                if !self.lenient.get() && !root {
                    return Err(throwable::illegal_state_message(Some(&units("JSON must start with an array or an object."))));
                }
                self.replace_top(JsonScope::NonemptyDocument)?;
            },
            JsonScope::EmptyArray => { self.replace_top(JsonScope::NonemptyArray)?; self.newline()?; },
            JsonScope::NonemptyArray => { self.out.append_char(44)?; self.newline()?; },
            JsonScope::DanglingName => {
                let separator = self.separator.get();
                self.out.append_string(Some(separator))?; self.replace_top(JsonScope::NonemptyObject)?;
            },
            JsonScope::NonemptyDocument => return Err(throwable::illegal_state_message(Some(&units("JSON must have only one top-level value.")))),
            _ => return Err(self.nesting_problem()?),
        }
        Ok(())
    }
    fn stack_len(&self) -> usize { self.stack.borrow().len() }
    fn nesting_problem(&self) -> Result<CallbackFailure, CallbackFailure> {
        let mut text = units("Nesting problem: [");
        {
            let stack = self.stack.borrow();
            for (index, scope) in stack.iter().enumerate() {
                if index != 0 { append(&mut text, &[44, 32])?; }
                append(&mut text, &units(scope.name()))?;
            }
        }
        append(&mut text, &[93])?;
        Ok(throwable::illegal_state_message(Some(&text)))
    }
}
fn empty_stack() -> CallbackFailure {
    throwable::index_out_of_bounds_message(Some(&units("Index -1 out of bounds for length 0")))
}
fn units(value: &str) -> Vec<u16> { value.encode_utf16().collect() }
fn append(output: &mut Vec<u16>, value: &[u16]) -> Result<(), CallbackFailure> {
    output.try_reserve(value.len()).map_err(|_| throwable::out_of_memory_failure())?;
    output.extend_from_slice(value); Ok(())
}
fn double(value: f64) -> Result<Vec<u16>, CallbackFailure> {
    let value = native_core_oj::native_floating_decimal::double_to_string(value.to_bits());
    let mut text = Vec::new(); append(&mut text, &units(&value))?; Ok(text)
}
fn numeric_message(value: Option<&[u16]>) -> Result<Vec<u16>, CallbackFailure> {
    let mut text = units("Numeric values must be finite, but was ");
    append(&mut text, value.unwrap_or(NULL))?; Ok(text)
}
