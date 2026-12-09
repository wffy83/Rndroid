// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/JsonReader.java
//   Copyright (C) 2010 The Android Open Source Project

//! frameworks/base/core/java/android/util/JsonReader.java, all declared members.
//! Unsynchronized parser fields are never borrowed across the original Reader
//! virtual calls. Its retained char[] remains the same array through refills.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use native_core_oj::{native_handler_runtime::CallbackFailure,
    native_java_lang_string::value::SharedUtf16,
    native_print_writer::{reader::Reader, writer::CharArray},
    native_string_builder::{StringBuilder, Error as BuilderError},
    native_throwable_sdk as throwable};
use crate::native_internal_util_primitives::string_pool::StringPool;
use crate::native_os_exceptions::malformed_json_exception::MalformedJsonException;
use crate::native_util_primitives::json_scope::JsonScope as Scope;
pub use crate::native_util_primitives::json_token::JsonToken;
use std::{cell::{Cell, RefCell}, sync::{Arc, OnceLock}};
type Result<T> = std::result::Result<T, CallbackFailure>;
const SIZE: i32 = 1024;
const TRUE: &[u16] = &[116, 114, 117, 101];
const FALSE: &[u16] = &[102, 97, 108, 115, 101];
static TRUE_STRING: OnceLock<SharedUtf16> = OnceLock::new();
static FALSE_STRING: OnceLock<SharedUtf16> = OnceLock::new();
static NULL_STRING: OnceLock<SharedUtf16> = OnceLock::new();
static SKIPPED_STRING: OnceLock<SharedUtf16> = OnceLock::new();
fn literal(value: &'static str) -> SharedUtf16 {
    let slot = match value { "true" => &TRUE_STRING, "false" => &FALSE_STRING,
        "null" => &NULL_STRING, "skipped!" => &SKIPPED_STRING,
        _ => unreachable!("original immutable JsonReader literals") };
    slot.get_or_init(|| Arc::new(value.encode_utf16().collect())).clone()
}
enum Input<'a> { Borrowed(&'a dyn Reader), Owned(Arc<dyn Reader + 'a>) }
impl Input<'_> {
    fn reader(&self) -> &dyn Reader { match self { Self::Borrowed(value) => *value, Self::Owned(value) => &**value } }
}

/// Original JsonReader, including failures after partial cursor/scope commits.
/// - input / member loan or same owned Reader / original read and explicit close / parser drop.
/// - pool / owned original StringPool / canonical immutable String cache / parser drop.
/// - buffer / owned same char[] / refill argument and token source / last array holder.
/// - stack / owned private ArrayList value / live scopes / parser drop.
/// - name, value / owned original Strings / pending token text / advance, replacement or drop.
/// Closing clears value/token/stack before delegating; it retains input, pool, buffer and name.
/// Drop only releases fields, and never adds an implicit close.
pub struct JsonReader<'a> {
    input: Input<'a>, pool: RefCell<StringPool>, buffer: CharArray,
    lenient: Cell<bool>, pos: Cell<i32>, limit: Cell<i32>,
    buffer_start_line: Cell<i32>, buffer_start_column: Cell<i32>,
    stack: RefCell<Vec<Scope>>, token: Cell<Option<JsonToken>>,
    name: RefCell<Option<SharedUtf16>>, value: RefCell<Option<SharedUtf16>>,
    value_pos: Cell<i32>, value_length: Cell<i32>, skipping: Cell<bool>,
}
impl<'a> JsonReader<'a> {
    /// Original nullable Reader constructor, after original field initialization.
    pub fn new(input: Option<&'a dyn Reader>) -> Result<Self> {
        Self::construct(input.map(Input::Borrowed))
    }
    /// Retains the same actual Reader when this parser escapes its caller's stack.
    pub fn from_owned_reader(input: Option<Arc<dyn Reader + 'a>>) -> Result<Self> {
        Self::construct(input.map(Input::Owned))
    }
    fn construct(input: Option<Input<'a>>) -> Result<Self> {
        let pool = StringPool::new();
        let buffer = CharArray::new(SIZE)?;
        let mut stack = Vec::new();
        stack.try_reserve_exact(10).map_err(|_| throwable::out_of_memory_failure())?;
        stack.push(Scope::EmptyDocument);
        let input = input.ok_or_else(|| throwable::null_pointer_message(Some(&units("in == null"))))?;
        Ok(Self { input, pool: RefCell::new(pool), buffer, lenient: Cell::new(false),
            pos: Cell::new(0), limit: Cell::new(0), buffer_start_line: Cell::new(1),
            buffer_start_column: Cell::new(1), stack: RefCell::new(stack), token: Cell::new(None),
            name: RefCell::new(None), value: RefCell::new(None), value_pos: Cell::new(0),
            value_length: Cell::new(0), skipping: Cell::new(false) })
    }
    /// Original strict/lenient setter, including after close.
    pub fn set_lenient(&self, value: bool) { self.lenient.set(value); }
    /// Original current setting.
    pub fn is_lenient(&self) -> bool { self.lenient.get() }
    /// Consumes an opening array token.
    pub fn begin_array(&self) -> Result<()> { self.expect(JsonToken::BeginArray) }
    /// Consumes a closing array token.
    pub fn end_array(&self) -> Result<()> { self.expect(JsonToken::EndArray) }
    /// Consumes an opening object token.
    pub fn begin_object(&self) -> Result<()> { self.expect(JsonToken::BeginObject) }
    /// Consumes a closing object token.
    pub fn end_object(&self) -> Result<()> { self.expect(JsonToken::EndObject) }
    fn expect(&self, expected: JsonToken) -> Result<()> {
        self.peek()?;
        if self.token.get() != Some(expected) {
            return Err(illegal(&format!("Expected {expected} but was {}", self.peek()?)));
        }
        self.advance()?; Ok(())
    }
    /// Original hasNext, which also returns true for END_DOCUMENT.
    pub fn has_next(&self) -> Result<bool> {
        self.peek()?;
        Ok(!matches!(self.token.get(), Some(JsonToken::EndObject | JsonToken::EndArray)))
    }
    /// Original cached-token lookahead and scope transition order.
    pub fn peek(&self) -> Result<JsonToken> {
        if let Some(token) = self.token.get() { return Ok(token); }
        match self.peek_stack()? {
            Scope::EmptyDocument => {
                self.replace_top(Scope::NonemptyDocument)?;
                let first = self.next_value()?;
                if !self.lenient.get() && !matches!(self.token.get(), Some(JsonToken::BeginArray | JsonToken::BeginObject)) {
                    return Err(throwable::io_message(Some(&units(&format!(
                        "Expected JSON document to start with '[' or '{{' but was {}", token_name(self.token.get()))))));
                }
                Ok(first)
            }
            Scope::EmptyArray => self.next_in_array(true),
            Scope::NonemptyArray => self.next_in_array(false),
            Scope::EmptyObject => self.next_in_object(true),
            Scope::DanglingName => self.object_value(),
            Scope::NonemptyObject => self.next_in_object(false),
            Scope::NonemptyDocument => {
                let result = (|| {
                    let token = self.next_value()?;
                    if self.lenient.get() { Ok(token) } else { Err(self.syntax_error("Expected EOF")) }
                })();
                match result {
                    Ok(token) => Ok(token),
                    Err(error) if throwable::has_catch_membership(&error, throwable::CatchMembership::EndOfFile) => {
                        self.token.set(Some(JsonToken::EndDocument)); Ok(JsonToken::EndDocument)
                    }
                    Err(error) => Err(error),
                }
            }
            Scope::Closed => Err(illegal("JsonReader is closed")),
        }
    }
    fn advance(&self) -> Result<JsonToken> {
        self.peek()?;
        let result = self.token.get().expect("successful original peek assigns token");
        self.token.set(None); self.value.borrow_mut().take(); self.name.borrow_mut().take();
        Ok(result)
    }
    /// Original nextName; the returned original String survives later cache eviction.
    pub fn next_name(&self) -> Result<Option<SharedUtf16>> {
        self.peek()?;
        if self.token.get() != Some(JsonToken::Name) {
            return Err(illegal(&format!("Expected a name but was {}", self.peek()?)));
        }
        let result = self.name.borrow().clone(); self.advance()?; Ok(result)
    }
    /// Original nextString accepts string or number tokens without numeric conversion.
    pub fn next_string(&self) -> Result<Option<SharedUtf16>> {
        self.peek()?;
        if !matches!(self.token.get(), Some(JsonToken::String | JsonToken::Number)) {
            return Err(illegal(&format!("Expected a string but was {}", self.peek()?)));
        }
        let result = self.value.borrow().clone(); self.advance()?; Ok(result)
    }
    /// Original canonical TRUE-reference comparison and token consumption.
    pub fn next_boolean(&self) -> Result<bool> {
        self.require_literal(JsonToken::Boolean, "a boolean")?;
        let value = self.value.borrow().clone();
        let result = value.as_ref().is_some_and(|value| Arc::ptr_eq(value, &literal("true")));
        self.advance()?; Ok(result)
    }
    /// Original null-token consumption, rejecting a String containing "null".
    pub fn next_null(&self) -> Result<()> {
        self.require_literal(JsonToken::Null, "null")?; self.advance()?; Ok(())
    }
    fn require_literal(&self, token: JsonToken, label: &str) -> Result<()> {
        self.peek()?;
        if self.token.get() == Some(token) { Ok(()) }
        else { Err(illegal(&format!("Expected {label} but was {}", token_name(self.token.get())))) }
    }
    fn numeric_value(&self, label: &str) -> Result<Option<SharedUtf16>> {
        self.peek()?;
        if !matches!(self.token.get(), Some(JsonToken::String | JsonToken::Number)) {
            return Err(illegal(&format!("Expected {label} but was {}", token_name(self.token.get()))));
        }
        Ok(self.value.borrow().clone())
    }
    /// Original Double.parseDouble, retaining the pending token on conversion failure.
    pub fn next_double(&self) -> Result<f64> {
        let value = self.numeric_value("a double")?;
        let result = native_core_oj::native_float_parse_sdk_owner::parse_double(value.as_ref().map(|value| value.as_slice()))?;
        self.advance()?; Ok(result)
    }
    /// Original Long parser, NumberFormat-only catch, then Java double/cast exactness.
    pub fn next_long(&self) -> Result<i64> {
        let value = self.numeric_value("a long")?;
        let input = value.as_ref().map(|value| value.as_slice());
        let result = match native_core_oj::native_long_sdk_owner::parse_long(input) {
            Ok(value) => value,
            Err(error) if throwable::has_catch_membership(&error, throwable::CatchMembership::NumberFormat) => {
                drop(error);
                let number = native_core_oj::native_float_parse_sdk_owner::parse_double(input)?;
                let result = number as i64;
                if result as f64 != number { return Err(throwable::number_format_message(input)); }
                result
            }
            Err(error) => return Err(error),
        };
        self.advance()?; Ok(result)
    }
    /// Original Integer parser and double fallback, without advancing on an error.
    pub fn next_int(&self) -> Result<i32> {
        let value = self.numeric_value("an int")?;
        let input = value.as_ref().map(|value| value.as_slice());
        let result = match native_core_oj::native_integer_sdk_owner::parse_int(input) {
            Ok(value) => value,
            Err(error) if throwable::has_catch_membership(&error, throwable::CatchMembership::NumberFormat) => {
                drop(error);
                let number = native_core_oj::native_float_parse_sdk_owner::parse_double(input)?;
                let result = number as i32;
                if f64::from(result) != number { return Err(throwable::number_format_message(input)); }
                result
            }
            Err(error) => return Err(error),
        };
        self.advance()?; Ok(result)
    }
    /// Original state retirement precedes the actual Reader.close, including its error.
    pub fn close(&self) -> Result<()> {
        self.value.borrow_mut().take(); self.token.set(None);
        self.stack.borrow_mut().clear(); self.push(Scope::Closed)?;
        self.input.reader().close()
    }
    /// Original iterative subtree skip and finally-reset of the skipping flag.
    pub fn skip_value(&self) -> Result<()> {
        self.skipping.set(true);
        let result = (|| {
            if !self.has_next()? || self.peek()? == JsonToken::EndDocument { return Err(illegal("No element left to skip")); }
            let mut count = 0i32;
            loop {
                match self.advance()? {
                    JsonToken::BeginArray | JsonToken::BeginObject => count = count.wrapping_add(1),
                    JsonToken::EndArray | JsonToken::EndObject => count = count.wrapping_sub(1),
                    _ => {},
                }
                if count == 0 { break; }
            }
            Ok(())
        })();
        self.skipping.set(false); result
    }
    fn peek_stack(&self) -> Result<Scope> { self.stack.borrow().last().copied().ok_or_else(empty_stack) }
    fn pop(&self) -> Result<Scope> { self.stack.borrow_mut().pop().ok_or_else(empty_stack) }
    fn push(&self, value: Scope) -> Result<()> {
        let mut stack = self.stack.borrow_mut();
        stack.try_reserve(1).map_err(|_| throwable::out_of_memory_failure())?;
        stack.push(value); Ok(())
    }
    fn replace_top(&self, value: Scope) -> Result<()> {
        let mut stack = self.stack.borrow_mut();
        *stack.last_mut().ok_or_else(empty_stack)? = value; Ok(())
    }
    fn assign_token(&self, token: JsonToken) -> Result<JsonToken> { self.token.set(Some(token)); Ok(token) }
    fn next_in_array(&self, first: bool) -> Result<JsonToken> {
        if first { self.replace_top(Scope::NonemptyArray)?; }
        else { match self.next_non_whitespace()? {
            93 => { self.pop()?; return self.assign_token(JsonToken::EndArray); }
            59 => self.check_lenient()?, 44 => {},
            _ => return Err(self.syntax_error("Unterminated array")),
        } }
        match self.next_non_whitespace()? {
            93 if first => { self.pop()?; self.assign_token(JsonToken::EndArray) }
            93 | 59 | 44 => { self.check_lenient()?; self.back();
                *self.value.borrow_mut() = Some(literal("null")); self.assign_token(JsonToken::Null) }
            _ => { self.back(); self.next_value() }
        }
    }
    fn next_in_object(&self, first: bool) -> Result<JsonToken> {
        if first {
            if self.next_non_whitespace()? == 125 { self.pop()?; return self.assign_token(JsonToken::EndObject); }
            self.back();
        } else { match self.next_non_whitespace()? {
            125 => { self.pop()?; return self.assign_token(JsonToken::EndObject); }
            59 | 44 => {}, _ => return Err(self.syntax_error("Unterminated object")),
        } }
        let quote = self.next_non_whitespace()?;
        let name = match quote {
            39 => { self.check_lenient()?; self.next_quoted(quote)? }
            34 => self.next_quoted(quote)?,
            _ => { self.check_lenient()?; self.back();
                let value = self.next_literal(false)?;
                if value.as_ref().map_or(false, |value| value.as_slice().is_empty()) { return Err(self.syntax_error("Expected name")); }
                value.expect("non-offset original nextLiteral returns a String") }
        };
        *self.name.borrow_mut() = Some(name);
        self.replace_top(Scope::DanglingName)?; self.assign_token(JsonToken::Name)
    }
    fn object_value(&self) -> Result<JsonToken> {
        match self.next_non_whitespace()? {
            58 => {}, 61 => { self.check_lenient()?;
                if (self.pos.get() < self.limit.get() || self.fill_buffer(1)?) && self.at(self.pos.get())? == 62 { self.forward(); } }
            _ => return Err(self.syntax_error("Expected ':'")),
        }
        self.replace_top(Scope::NonemptyObject)?; self.next_value()
    }
    fn next_value(&self) -> Result<JsonToken> {
        match self.next_non_whitespace()? {
            123 => { self.push(Scope::EmptyObject)?; self.assign_token(JsonToken::BeginObject) }
            91 => { self.push(Scope::EmptyArray)?; self.assign_token(JsonToken::BeginArray) }
            quote @ (39 | 34) => { if quote == 39 { self.check_lenient()?; }
                let value = self.next_quoted(quote)?; *self.value.borrow_mut() = Some(value);
                self.assign_token(JsonToken::String) }
            _ => { self.back(); self.read_literal() }
        }
    }
    fn at(&self, index: i32) -> Result<u16> { self.buffer.get(index) }
    fn forward(&self) { self.pos.set(self.pos.get().wrapping_add(1)); }
    fn back(&self) { self.pos.set(self.pos.get().wrapping_sub(1)); }
    fn take(&self) -> Result<u16> {
        let pos = self.pos.get(); self.forward(); self.at(pos)
    }
    fn fill_buffer(&self, minimum: i32) -> Result<bool> {
        let mut index = 0;
        while index < self.pos.get() {
            if self.at(index)? == 10 { self.buffer_start_line.set(self.buffer_start_line.get().wrapping_add(1));
                self.buffer_start_column.set(1); }
            else { self.buffer_start_column.set(self.buffer_start_column.get().wrapping_add(1)); }
            index += 1;
        }
        if self.limit.get() != self.pos.get() {
            self.limit.set(self.limit.get().wrapping_sub(self.pos.get()));
            self.buffer.copy_from(0, Some(&self.buffer), self.pos.get(), self.limit.get())?;
        } else { self.limit.set(0); }
        self.pos.set(0);
        loop {
            let total = self.input.reader().read_chars(Some(&self.buffer), self.limit.get(), SIZE.wrapping_sub(self.limit.get()))?;
            if total == -1 { return Ok(false); }
            self.limit.set(self.limit.get().wrapping_add(total));
            if self.buffer_start_line.get() == 1 && self.buffer_start_column.get() == 1
                && self.limit.get() > 0 && self.at(0)? == 0xfeff {
                self.forward(); self.buffer_start_column.set(self.buffer_start_column.get().wrapping_sub(1));
            }
            if self.limit.get() >= minimum { return Ok(true); }
        }
    }
    fn line_number(&self) -> Result<i32> {
        let mut result = self.buffer_start_line.get();
        for index in 0..self.pos.get() { if self.at(index)? == 10 { result = result.wrapping_add(1); } }
        Ok(result)
    }
    fn column_number(&self) -> Result<i32> {
        let mut result = self.buffer_start_column.get();
        for index in 0..self.pos.get() { if self.at(index)? == 10 { result = 1; } else { result = result.wrapping_add(1); } }
        Ok(result)
    }
    fn next_non_whitespace(&self) -> Result<u16> {
        while self.pos.get() < self.limit.get() || self.fill_buffer(1)? {
            let unit = self.take()?;
            match unit {
                9 | 32 | 10 | 13 => continue,
                47 => {
                    if self.pos.get() == self.limit.get() && !self.fill_buffer(1)? { return Ok(unit); }
                    self.check_lenient()?;
                    match self.at(self.pos.get())? {
                        42 => { self.forward(); if !self.skip_to(&[42, 47])? { return Err(self.syntax_error("Unterminated comment")); }
                            self.pos.set(self.pos.get().wrapping_add(2)); continue; }
                        47 => { self.forward(); self.skip_to_end_of_line()?; continue; }
                        _ => return Ok(unit),
                    }
                }
                35 => { self.check_lenient()?; self.skip_to_end_of_line()?; }
                _ => return Ok(unit),
            }
        }
        Err(unsafe { throwable::constructor_failure(native_core_oj::native_throwable_sdk_owner::eof_exception_message(
            Some(&units("End of input")))) })
    }
    fn check_lenient(&self) -> Result<()> {
        if self.lenient.get() { Ok(()) } else { Err(self.syntax_error("Use JsonReader.setLenient(true) to accept malformed JSON")) }
    }
    fn skip_to_end_of_line(&self) -> Result<()> {
        while self.pos.get() < self.limit.get() || self.fill_buffer(1)? {
            if matches!(self.take()?, 13 | 10) { break; }
        }
        Ok(())
    }
    fn skip_to(&self, find: &[u16]) -> Result<bool> {
        while self.pos.get().wrapping_add(find.len() as i32) <= self.limit.get() || self.fill_buffer(find.len() as i32)? {
            let mut equal = true;
            for (index, unit) in find.iter().enumerate() {
                if self.at(self.pos.get().wrapping_add(index as i32))? != *unit { equal = false; break; }
            }
            if equal { return Ok(true); }
            self.forward();
        }
        Ok(false)
    }
    fn pooled(&self, start: i32, length: i32) -> Result<SharedUtf16> {
        self.buffer.with_units(|buffer| self.pool.borrow_mut().get(Some(buffer), start, length))
    }
    fn append(&self, builder: &StringBuilder, start: i32, length: i32) -> Result<()> {
        self.buffer.with_units(|buffer| builder.append_chars(buffer, start, length)).map_err(builder_failure)
    }
    fn next_quoted(&self, quote: u16) -> Result<SharedUtf16> {
        let mut builder: Option<Arc<StringBuilder>> = None;
        loop {
            let mut start = self.pos.get();
            while self.pos.get() < self.limit.get() {
                let unit = self.take()?;
                if unit == quote {
                    if self.skipping.get() { return Ok(literal("skipped!")); }
                    if let Some(builder) = builder {
                        self.append(&builder, start, self.pos.get().wrapping_sub(start).wrapping_sub(1))?;
                        return builder.string_value().map_err(builder_failure);
                    }
                    return self.pooled(start, self.pos.get().wrapping_sub(start).wrapping_sub(1));
                }
                if unit == 92 {
                    if builder.is_none() { builder = Some(StringBuilder::new().map_err(builder_failure)?); }
                    let builder = builder.as_ref().unwrap();
                    self.append(builder, start, self.pos.get().wrapping_sub(start).wrapping_sub(1))?;
                    let escaped = self.read_escape_character()?;
                    builder.append_char(escaped).map_err(builder_failure)?;
                    start = self.pos.get();
                }
            }
            if builder.is_none() { builder = Some(StringBuilder::new().map_err(builder_failure)?); }
            self.append(builder.as_ref().unwrap(), start, self.pos.get().wrapping_sub(start))?;
            if !self.fill_buffer(1)? { return Err(self.syntax_error("Unterminated string")); }
        }
    }
    fn next_literal(&self, offsets: bool) -> Result<Option<SharedUtf16>> {
        let mut builder: Option<Arc<StringBuilder>> = None;
        self.value_pos.set(-1); self.value_length.set(0);
        let mut index = 0i32;
        'find: loop {
            while self.pos.get().wrapping_add(index) < self.limit.get() {
                match self.at(self.pos.get().wrapping_add(index))? {
                    47 | 92 | 59 | 35 | 61 => { self.check_lenient()?; break 'find; }
                    123 | 125 | 91 | 93 | 58 | 44 | 32 | 9 | 12 | 13 | 10 => break 'find,
                    _ => index = index.wrapping_add(1),
                }
            }
            if index < SIZE {
                if self.fill_buffer(index.wrapping_add(1))? { continue; }
                self.buffer.set(self.limit.get(), 0)?; break;
            }
            if builder.is_none() { builder = Some(StringBuilder::new().map_err(builder_failure)?); }
            self.append(builder.as_ref().unwrap(), self.pos.get(), index)?;
            self.value_length.set(self.value_length.get().wrapping_add(index));
            self.pos.set(self.pos.get().wrapping_add(index)); index = 0;
            if !self.fill_buffer(1)? { break; }
        }
        let result = if offsets && builder.is_none() { self.value_pos.set(self.pos.get()); None }
            else if self.skipping.get() { Some(literal("skipped!")) }
            else if let Some(builder) = builder {
                self.append(&builder, self.pos.get(), index)?;
                Some(builder.string_value().map_err(builder_failure)?)
            } else { Some(self.pooled(self.pos.get(), index)?) };
        self.value_length.set(self.value_length.get().wrapping_add(index));
        self.pos.set(self.pos.get().wrapping_add(index)); Ok(result)
    }
    /// Original final-class toString, preserving the UTF-16 context snippet.
    pub fn to_string_utf16(&self) -> Result<SharedUtf16> {
        let builder = StringBuilder::new().map_err(builder_failure)?;
        builder.append_utf16(Some(&units("JsonReader near "))).map_err(builder_failure)?;
        let snippet = self.snippet()?;
        builder.append_utf16(Some(snippet.as_slice())).map_err(builder_failure)?;
        builder.string_value().map_err(builder_failure)
    }
    fn read_escape_character(&self) -> Result<u16> {
        if self.pos.get() == self.limit.get() && !self.fill_buffer(1)? { return Err(self.syntax_error("Unterminated escape sequence")); }
        match self.take()? {
            117 => {
                if self.pos.get().wrapping_add(4) > self.limit.get() && !self.fill_buffer(4)? {
                    return Err(self.syntax_error("Unterminated escape sequence"));
                }
                let hex = self.pooled(self.pos.get(), 4)?;
                self.pos.set(self.pos.get().wrapping_add(4));
                native_core_oj::native_integer_sdk_owner::parse_int_radix(Some(hex.as_slice()), 16).map(|value| value as u16)
            }
            116 => Ok(9), 98 => Ok(8), 110 => Ok(10), 114 => Ok(13), 102 => Ok(12), other => Ok(other),
        }
    }
    fn read_literal(&self) -> Result<JsonToken> {
        let value = self.next_literal(true)?; *self.value.borrow_mut() = value;
        if self.value_length.get() == 0 { return Err(self.syntax_error("Expected literal value")); }
        let token = self.decode_literal()?; self.token.set(Some(token));
        if self.token.get() == Some(JsonToken::String) { self.check_lenient()?; }
        Ok(self.token.get().expect("decodeLiteral assigns token without virtual callbacks"))
    }
    fn decode_literal(&self) -> Result<JsonToken> {
        if self.value_pos.get() == -1 { return Ok(JsonToken::String); }
        let matches = |word: &[u16]| -> Result<bool> {
            if self.value_length.get() != word.len() as i32 { return Ok(false); }
            for (index, expected) in word.iter().enumerate() {
                let unit = self.at(self.value_pos.get().wrapping_add(index as i32))?;
                if unit != *expected && unit != *expected - 32 { return Ok(false); }
            }
            Ok(true)
        };
        let (value, token) = if matches(&[110, 117, 108, 108])? { (literal("null"), JsonToken::Null) }
            else if matches(TRUE)? { (literal("true"), JsonToken::Boolean) }
            else if matches(FALSE)? { (literal("false"), JsonToken::Boolean) }
            else {
                *self.value.borrow_mut() = Some(self.pooled(self.value_pos.get(), self.value_length.get())?);
                return self.decode_number(self.value_pos.get(), self.value_length.get());
            };
        *self.value.borrow_mut() = Some(value); Ok(token)
    }
    fn decode_number(&self, offset: i32, length: i32) -> Result<JsonToken> {
        let mut index = offset; let mut unit = self.at(index)?;
        if unit == 45 { index = index.wrapping_add(1); unit = self.at(index)?; }
        if unit == 48 { index = index.wrapping_add(1); unit = self.at(index)?; }
        else if (49..=57).contains(&unit) {
            index = index.wrapping_add(1); unit = self.at(index)?;
            while (48..=57).contains(&unit) { index = index.wrapping_add(1); unit = self.at(index)?; }
        } else { return Ok(JsonToken::String); }
        if unit == 46 {
            index = index.wrapping_add(1); unit = self.at(index)?;
            while (48..=57).contains(&unit) { index = index.wrapping_add(1); unit = self.at(index)?; }
        }
        if unit == 101 || unit == 69 {
            index = index.wrapping_add(1); unit = self.at(index)?;
            if unit == 43 || unit == 45 { index = index.wrapping_add(1); unit = self.at(index)?; }
            if !(48..=57).contains(&unit) { return Ok(JsonToken::String); }
            index = index.wrapping_add(1); unit = self.at(index)?;
            while (48..=57).contains(&unit) { index = index.wrapping_add(1); unit = self.at(index)?; }
        }
        Ok(if index == offset.wrapping_add(length) { JsonToken::Number } else { JsonToken::String })
    }
    fn syntax_error(&self, message: &str) -> CallbackFailure {
        let line = match self.line_number() { Ok(line) => line, Err(error) => return error };
        let column = match self.column_number() { Ok(column) => column, Err(error) => return error };
        match MalformedJsonException::with_message(Some(&units(&format!("{message} at line {line} column {column}")))) {
            Ok(error) => error.into_failure(), Err(error) => error,
        }
    }
    fn snippet(&self) -> Result<SharedUtf16> {
        let builder = StringBuilder::new().map_err(builder_failure)?;
        let before = self.pos.get().min(20);
        self.append(&builder, self.pos.get().wrapping_sub(before), before)?;
        let after = self.limit.get().wrapping_sub(self.pos.get()).min(20);
        self.append(&builder, self.pos.get(), after)?;
        builder.string_value().map_err(builder_failure)
    }
}
fn units(text: &str) -> Vec<u16> { text.encode_utf16().collect() }
fn token_name(token: Option<JsonToken>) -> &'static str { token.map_or("null", JsonToken::name) }
fn illegal(message: &str) -> CallbackFailure { throwable::illegal_state_message(Some(&units(message))) }
fn empty_stack() -> CallbackFailure {
    throwable::index_out_of_bounds_message(Some(&units("Index -1 out of bounds for length 0")))
}
fn builder_failure(error: BuilderError) -> CallbackFailure {
    match error {
        BuilderError::Allocation(message) => throwable::out_of_memory_message(message.as_deref().map(units).as_deref()),
        BuilderError::StringBounds(message) => throwable::string_index_out_of_bounds_message(Some(&units(&message))),
        BuilderError::Bounds(message) => throwable::index_out_of_bounds_message(Some(&units(&message))),
        BuilderError::NegativeSize(length) => throwable::negative_array_size_message(Some(&units(&length.to_string()))),
        BuilderError::ArrayBounds { length, index } => throwable::array_index_out_of_bounds_message(Some(
            &units(&format!("length={length}; index={index}")))),
    }
}
