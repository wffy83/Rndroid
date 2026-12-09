// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/Patterns.java
//   Copyright (C) 2007 The Android Open Source Project

//! Pattern.matches through Android's existing ICU PatternNative engine.

#[cfg(not(native_core_oj_image))]
extern crate self as native_regex_sdk_owner;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use native_throwable_print_abi::{leaf, BorrowedException, LocalExceptionReadout};
use native_throwable_reference_sdk::{ConstructorResult, ThrowableReference};
use native_throwable_text_abi::{CatchMembership, Description};
use std::{ffi::{c_void, CStr}, ptr::NonNull, sync::Arc};
mod pattern_api;
pub use pattern_api::{native_regex_compile_sdk, Pattern as CompiledPattern, Matcher};
mod fast_split;
pub use fast_split::fast_split;

extern "C" {
    fn native_icu_pattern_compile(text: *const u16, length: i32, flags: u32,
        code: *mut i32, offset: *mut i32) -> *mut c_void;
    fn native_icu_pattern_release(pattern: *mut c_void);
    fn native_icu_pattern_matches(pattern: *const c_void, text: *const u16, length: i32,
        code: *mut i32, stage: *mut i32, exception_kind: *mut i32) -> i32;
    fn native_icu_pattern_failure_text(code: i32, compile: bool) -> *const std::ffi::c_char;
    fn native_stack_trace_capture() -> *mut c_void;
}
struct Pattern(NonNull<c_void>);
impl Drop for Pattern {
    fn drop(&mut self) { unsafe { native_icu_pattern_release(self.0.as_ptr()); } }
}
// Original immutable PatternSyntaxException fields, retained by the original
// failure object. Throwable's message/capture/suppression stay in its shared leaf.
struct PatternSyntaxFields {
    root: *mut c_void, _description: Vec<u16>, _pattern: Vec<u16>, _index: i32,
}
unsafe impl Send for PatternSyntaxFields {}
unsafe impl Sync for PatternSyntaxFields {}
impl Drop for PatternSyntaxFields {
    fn drop(&mut self) { unsafe { leaf::native_throwable_leaf_release(self.root); } }
}
// API: M:java.util.regex.Pattern#matches(String,CharSequence)
unsafe extern "C" fn retain_syntax(data: *mut c_void) {
    Arc::increment_strong_count(data.cast::<PatternSyntaxFields>());
}
// API: M:java.util.regex.Pattern#matches(String,CharSequence)
unsafe extern "C" fn release_syntax(data: *mut c_void) {
    drop(Arc::from_raw(data.cast::<PatternSyntaxFields>()));
}
fn syntax_failure(pattern: &[u16], code: i32, index: i32) -> CallbackFailure {
    // Original super() captures before the immutable subclass fields/getMessage.
    let trace = unsafe { native_stack_trace_capture() };
    let description: Vec<u16> = unsafe {
        CStr::from_ptr(native_icu_pattern_failure_text(code, true))
    }.to_str().expect("ICU error descriptions are ASCII").to_utf16_vec();
    let mut message = description.clone();
    if index >= 0 {
        message.extend(format!(" near index {index}").encode_utf16());
    }
    message.push(10);
    message.extend_from_slice(pattern);
    if index >= 0 && (index as usize) < pattern.len() {
        message.push(10);
        message.extend(std::iter::repeat(32).take(index as usize));
        message.push(94);
    }
    let root = unsafe { leaf::native_throwable_leaf_create(
        Description::utf16("java.util.regex.PatternSyntaxException", Some(&message))
            .with_catch_membership(CatchMembership::IllegalArgument), trace) };
    let readout = BorrowedException { context: root, operations: LocalExceptionReadout { print_no_args: None,
        describe: None, print_stack: Some(leaf::native_throwable_leaf_print),
        leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None,
        get_cause: None, unknown_host: false, dead_system: false, thread_death: false,
        runtime_exception: true, java_error: false,
    } };
    let data = Arc::into_raw(Arc::new(PatternSyntaxFields {
        root, _description: description, _pattern: pattern.to_vec(), _index: index,
    })).cast_mut().cast();
    unsafe { native_throwable_sdk::constructor_failure(ConstructorResult {
        reference: ThrowableReference { data, retain: retain_syntax,
            release: release_syntax, readout }, failure: std::ptr::null_mut(),
    }) }
}
fn matcher_failure(code: i32, stage: i32, kind: i32) -> CallbackFailure {
    // The exact original IcuUtilities switch, not an errno/text class heuristic.
    let function = if stage == 1 { "RegexPattern::matcher" } else { "utext_openUChars" };
    let status = unsafe { CStr::from_ptr(native_icu_pattern_failure_text(code, false)) }
        .to_str().expect("ICU status names are ASCII");
    let message: Vec<u16> = format!("{function} failed: {status}").to_utf16_vec();
    match kind {
        1 => native_throwable_sdk::illegal_argument_message(Some(&message)),
        2 => native_throwable_sdk::array_index_out_of_bounds_message(Some(&message)),
        3 => native_throwable_sdk::unsupported_operation_message(Some(&message)),
        4 => native_throwable_sdk::arithmetic_message(Some(&message)),
        _ => native_throwable_sdk::runtime_exception_message(Some(&message)),
    }
}
/// Original compile -> matcher(input) -> full matches. The boolean failure tag
/// records only the real compile producer's PatternSyntaxException catch boundary.
pub fn matches(pattern: Option<&[u16]>, input: Option<&[u16]>)
    -> Result<bool, (bool, CallbackFailure)> {
    let pattern = pattern.ok_or_else(|| (false, native_throwable_sdk::null_pointer_message(
        Some(&"pattern == null".to_utf16_vec()))))?;
    let pattern_length = i32::try_from(pattern.len())
        .map_err(|error| (false, CallbackFailure::new(error)))?;
    let (mut code, mut offset) = (0, -1);
    let raw = unsafe { native_icu_pattern_compile(pattern.as_ptr(), pattern_length, 0,
        &mut code, &mut offset) };
    let pattern_object = match NonNull::new(raw) {
        Some(raw) => Pattern(raw),
        None => return Err((true, syntax_failure(pattern, code, offset))),
    };
    let input = input.ok_or_else(|| (false, native_throwable_sdk::null_pointer_failure()))?;
    let length = i32::try_from(input.len())
        .map_err(|error| (false, CallbackFailure::new(error)))?;
    let mut stage = 0;
    let mut exception_kind = 0;
    let result = unsafe { native_icu_pattern_matches(pattern_object.0.as_ptr(),
        input.as_ptr(), length, &mut code, &mut stage, &mut exception_kind) };
    if result < 0 { Err((false, matcher_failure(code, stage, exception_kind))) }
    else { Ok(result != 0) }
}
/// Pattern.matches for an actual UTF-16 String/CharSequence input, through this owner.
/// # Safety
/// Present spans are readable for their lengths, outputs are writable, and the
/// returned non-null Runtime failure transfers one original owned reference.
// API: M:java.util.regex.Pattern#matches(String,CharSequence)
#[no_mangle]
#[allow(clippy::too_many_arguments)] // Original two nullable UTF-16 SDK spans and owned completion outputs.
pub unsafe extern "C" fn native_regex_matches_sdk(pattern: *const u16, pattern_length: usize,
    pattern_present: bool, input: *const u16, input_length: usize, input_present: bool,
    matched: *mut bool, pattern_syntax: *mut bool) -> *mut c_void {
    unsafe fn span<'a>(data: *const u16, length: usize, present: bool) -> Option<&'a [u16]> {
        if !present { None } else if length == 0 { Some(&[]) }
        else { Some(std::slice::from_raw_parts(data, length)) }
    }
    match matches(span(pattern, pattern_length, pattern_present), span(input, input_length, input_present)) {
        Ok(value) => { matched.write(value); std::ptr::null_mut() }
        Err((syntax, error)) => { pattern_syntax.write(syntax); error.into_owned_handle() }
    }
}
