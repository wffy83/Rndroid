// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless SDK for String.format's selected original boxed primitives and Strings.
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

/// Original argument kind, without merging Character, Integer and nullable String.
pub enum Argument<'a> {
    /// Original nullable Integer.
    Integer(Option<i32>),
    /// Original nullable Character; UTF-16 units are not interpreted as Unicode scalars.
    Character(Option<u16>),
    /// Original nullable String; borrowed UTF-16 is not converted through Rust UTF-8.
    String(Option<&'a [u16]>),
}
#[repr(C)]
struct PrimitiveArgument { kind: i32, value: i32, text:*const u16, length:usize }
/// Original String.format with the FORMAT default and the actual shared Formatter owner.
pub fn format(pattern: &[u16], arguments: &[Argument<'_>]) -> Result<Vec<u16>, CallbackFailure> {
    extern "C" { fn native_string_format_default_primitives(pattern: *const u16, length: usize,
        arguments: *const PrimitiveArgument, count: usize,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> bool,
        context: *mut c_void) -> *mut c_void; }
    // API: M:java.lang.String#format(String,java.lang.Object...)
    unsafe extern "C" fn receive(context: *mut c_void, text: *const u16, length: usize) -> bool {
        let value = &mut *context.cast::<Vec<u16>>();
        if value.try_reserve(length).is_err() { return false; }
        if length != 0 { value.extend_from_slice(std::slice::from_raw_parts(text, length)); }
        true
    }
    let mut values = Vec::new();
    values.try_reserve(arguments.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    for argument in arguments {
        values.push(match argument {
            Argument::Integer(value) => PrimitiveArgument { kind: i32::from(value.is_some()), value: value.unwrap_or(0),text:std::ptr::null(),length:0 },
            Argument::Character(value) => PrimitiveArgument { kind: 2 + i32::from(value.is_some()), value: i32::from(value.unwrap_or(0)),text:std::ptr::null(),length:0 },
            Argument::String(value) => PrimitiveArgument { kind:4+i32::from(value.is_some()),value:0,
                text:value.map_or(std::ptr::null(),<[u16]>::as_ptr),length:value.map_or(0,<[u16]>::len) },
        });
    }
    let mut value = Vec::new();
    let original = unsafe { native_string_format_default_primitives(pattern.as_ptr(), pattern.len(),
        values.as_ptr(), values.len(), receive, (&mut value as *mut Vec<u16>).cast()) };
    if original.is_null() { Ok(value) } else { Err(unsafe { CallbackFailure::from_owned_handle(original) }) }
}

/// Formats a number with java.text.NumberFormat's default-locale percent instance.
pub fn format_percent(value: f64) -> Result<Vec<u16>, CallbackFailure> {
    extern "C" {
        fn native_number_format_default_percent(value: f64,
            receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> bool,
            context: *mut c_void) -> *mut c_void;
    }
    // API: M:java.text.NumberFormat#format(double)
    unsafe extern "C" fn copy(context: *mut c_void, text: *const u16, length: usize) -> bool {
        let result = &mut *context.cast::<Vec<u16>>();
        if result.try_reserve_exact(length).is_err() {
            return false;
        }
        result.extend_from_slice(std::slice::from_raw_parts(text, length));
        true
    }
    let mut output = Vec::new();
    let failure = unsafe { native_number_format_default_percent(value, copy, (&mut output as *mut Vec<u16>).cast()) };
    if failure.is_null() { Ok(output) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
