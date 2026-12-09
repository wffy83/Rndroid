// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless original text APIs; all mutable buffers/spans remain in Frame.
use native_application_abi::Reference;
#[path="subsequence_client.rs"] mod subsequence;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit};
#[cfg(native_framework_libcore)]
use crate::native_spannable::string_abi;
#[cfg(not(native_framework_libcore))]
#[path="string_abi.rs"] mod string_abi;
#[derive(Clone)]
/// Original owner-issued UTF-16 String value and its retained backing lifetime.
pub struct TextString(string_abi::TextString);
impl TextString {
/// Borrows the same original owner's UTF-16 units, including unpaired surrogates.
pub fn as_units(&self) -> &[u16] { unsafe {
    if self.0.length == 0 { &[] } else { std::slice::from_raw_parts(self.0.data, self.0.length) }
} } }
#[derive(Clone)]
/// Same canonical original Text/CharSequence object, not a client-side text copy.
pub struct CharSequence(Reference);
impl CharSequence {
    /// # Safety
    /// Exactly one canonical Text API result from the original owner.
    pub unsafe fn from_reference(value: Reference) -> Self { Self(value) }
    /// Borrows this same canonical text reference.
    pub fn as_reference(&self) -> &Reference { &self.0 }
    /// Original Builder suggestion-span query through the shared Text owner.
    pub fn has_builder_suggestion_spans(&self) -> Result<bool, CallbackFailure> {
        extern "C" { fn native_spannable_sdk_builder_suggestions(value: *const Reference, present: *mut bool) -> *mut c_void; }
        unsafe { let mut present = false; check(native_spannable_sdk_builder_suggestions(&self.0, &mut present))?; Ok(present) }
    }
    /// Original toString value issued by this text's actual owner.
    pub fn to_string_value(&self) -> Result<TextString, CallbackFailure> {
        extern "C" { fn native_spannable_sdk_string(value: *const Reference, output: *mut string_abi::TextString) -> *mut c_void; }
        unsafe { let mut output = MaybeUninit::uninit(); check(native_spannable_sdk_string(&self.0, output.as_mut_ptr()))?;
            Ok(TextString(output.assume_init())) }
    }
    /// # Safety
    /// SAME actual mutable Spannable, canonical Span and its actual code/source.
    pub unsafe fn set_span(&self, span: Option<&Reference>, start: i32, end: i32, flags: i32) -> Result<(), CallbackFailure> {
        extern "C" { fn native_spannable_sdk_set_span(text: *const Reference, value: *const Reference,
            start: i32, end: i32, flags: i32) -> *mut c_void; }
        check(native_spannable_sdk_set_span(&self.0, span.map_or(std::ptr::null(), |span| span), start, end, flags))
    }
    /// Original SpannableString constructor with the supplied UTF-16 content.
    pub fn new_spannable_string(value: &[u16]) -> Result<Self, CallbackFailure> {
        extern "C" { fn native_spannable_string_sdk_new(text: *const u16, length: usize, output: *mut Reference) -> *mut c_void; }
        unsafe { let mut output = MaybeUninit::uninit(); check(native_spannable_string_sdk_new(value.as_ptr(), value.len(), output.as_mut_ptr()))?;
            Ok(Self(output.assume_init())) }
    }
    /// Original empty SpannableStringBuilder constructor in the shared owner.
    pub fn new_empty_builder() -> Result<Self, CallbackFailure> {
        extern "C" { fn native_spannable_builder_sdk_new(output: *mut Reference) -> *mut c_void; }
        unsafe { let mut output = MaybeUninit::uninit(); check(native_spannable_builder_sdk_new(output.as_mut_ptr()))?; Ok(Self(output.assume_init())) }
    }
    /// Original current UTF-16 length, read from that same object.
    pub fn length(&self) -> Result<i32, CallbackFailure> {
        extern "C" { fn native_spannable_sdk_length(value: *const Reference, output: *mut i32) -> *mut c_void; }
        unsafe { let mut output = 0; check(native_spannable_sdk_length(&self.0, &mut output))?; Ok(output) }
    }
    /// # Safety
    /// Same original serialized buffer and all declared callback sources.
    pub unsafe fn set_selection(&self, offset: i32) -> Result<(), CallbackFailure> {
        extern "C" { fn native_spannable_sdk_set_selection(value: *const Reference, offset: i32) -> *mut c_void; }
        check(native_spannable_sdk_set_selection(&self.0, offset))
    }
    /// # Safety
    /// Same original serialized Editable and full callback/code sources.
    pub unsafe fn clear(&self) -> Result<(), CallbackFailure> { self.clear_original(false) }
    /// # Safety
    /// Same original serialized Editable and full removed-span sources.
    pub unsafe fn clear_spans(&self) -> Result<(), CallbackFailure> { self.clear_original(true) }
    unsafe fn clear_original(&self, spans: bool) -> Result<(), CallbackFailure> {
        extern "C" { fn native_spannable_sdk_clear(value: *const Reference, spans: bool) -> *mut c_void; }
        check(native_spannable_sdk_clear(&self.0, spans))
    }
}
unsafe fn check(value: *mut c_void) -> Result<(), CallbackFailure> {
    if value.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(value)) }
}
