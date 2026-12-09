// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
//! Throwable.java:509–512, for actual producer-supplied type and localized-message values.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_throwable_text;
#[cfg(not(native_framework_libcore))]
extern crate native_throwable_sdk_owner;

use native_throwable_text_abi::{Describe, TextResult};
use std::ffi::c_void;
mod print;
pub use print::{exception_stack_trace_prefix, print_native, print_native_with_cause};
pub(crate) mod leaf;
mod caused;
mod exception_sdk;
/// Shared original superclass field construction for platform exception classes.
pub mod platform_constructors;
pub use exception_sdk::{exception_message_cause, exception_no_capture};
#[cfg(target_os="android")]
pub use exception_sdk::source_exception;
#[cfg(native_framework_libcore)]
pub(crate) use {exception_sdk::xml_exception, leaf::{XmlParserFields, xml_detail, xml_location},
    print::{native_throwable_print_exception, native_throwable_print_stream_target, with_locked_target}};
pub use leaf::create_immutable_fields;
pub use caused::append_owned_leaf_cause;

/// Original getSuppressed reading facet. entries / external holds / the same original
/// suppressed Throwable leases / snapshot retirement. This is an independent array snapshot;
/// it neither copies exceptions/messages nor keeps the enclosing Throwable alive.
pub struct SuppressedReadout { entries: Vec<std::sync::Arc<leaf::Suppressed>> }
impl SuppressedReadout {
    /// Original returned array length, including zero for disabled/empty suppression.
    pub fn len(&self) -> usize { self.entries.len() }
    /// Whether the returned snapshot has no elements.
    pub fn is_empty(&self) -> bool { self.entries.is_empty() }
    /// Same original suppressed Throwable readout, not a reconstructed exception.
    /// The snapshot must remain retained throughout every use of this borrowed readout.
    pub fn get(&self, index: usize) -> Option<native_throwable_print_abi::BorrowedException> {
        self.entries.get(index).map(|value| value.0.readout)
    }
}
/// Original Throwable.getSuppressed's snapshot/retain boundary. Array allocation failure
/// leaves the shared fields untouched and creates the original OOME after exiting their lock.
/// # Safety
/// source is a retained readout whose shared_root was issued by this same Core Throwable
/// owner (not a foreign/opaque error). Its owning lease spans this synchronous projection.
pub unsafe fn get_suppressed(source: native_throwable_print_abi::BorrowedException)
    -> Result<SuppressedReadout, native_throwable_reference_sdk::ConstructorResult> {
    let view = source.root().expect("canonical Core Throwable shared-root capability");
    leaf::try_suppressed(view.shared_root).map(|entries| SuppressedReadout { entries })
        .map_err(|_| crate::native_throwable_sdk_owner::native_out_of_memory_error_sdk_new())
}

/// Original WindowLeaked.setStackTrace(location.getStackTrace()) for the actual
/// shared Throwable roots. This is a Rust owner call, not a new ABI/callback.
/// # Safety
/// Source is the actual retained Root location Throwable; destination is its
/// fresh writable WindowLeaked, unpublished until this operation completes.
/// Both producer root projections belong to these shared Leaf fields.
pub unsafe fn copy_stack_trace_fresh(destination: native_throwable_print_abi::BorrowedException,
    source: native_throwable_print_abi::BorrowedException)
    -> Result<(), native_throwable_print_abi::FormatCode> {
    let destination = destination.root().ok_or(native_throwable_print_abi::FormatCode::UnsupportedReadout)?;
    let source = source.root().ok_or(native_throwable_print_abi::FormatCode::UnsupportedReadout)?;
    leaf::copy_stack_trace_fresh(destination.shared_root, source.shared_root);
    Ok(())
}

fn render(class: &str, message: Option<impl Iterator<Item = u16>>) -> TextResult {
    let mut units = Vec::new();
    // Reserve as we consume, without a boxed carrier or an infallible second allocation.
    let mut append = |unit| {
        if units.len() == i32::MAX as usize || units.try_reserve(1).is_err() {
            return false;
        }
        units.push(unit);
        true
    };
    for unit in class.encode_utf16() {
        if !append(unit) {
            return TextResult::failed(2);
        }
    }
    if let Some(message) = message {
        for unit in [b':' as u16, b' ' as u16].into_iter().chain(message) {
            if !append(unit) {
                return TextResult::failed(2);
            }
        }
    }
    let result = TextResult {
        code: 0,
        units: units.as_mut_ptr(),
        length: units.len(),
        capacity: units.capacity(),
        release_context: std::ptr::null_mut(),
        release: Some(release_units),
    };
    std::mem::forget(units);
    result
}
fn message_only(message: impl Iterator<Item = u16>) -> TextResult {
    let mut units = Vec::new();
    for unit in message {
        if units.len() == i32::MAX as usize || units.try_reserve(1).is_err() {
            return TextResult::failed(2);
        }
        units.push(unit);
    }
    let result = TextResult {
        code: 0,
        units: units.as_mut_ptr(),
        length: units.len(),
        capacity: units.capacity(),
        release_context: std::ptr::null_mut(),
        release: Some(release_units),
    };
    std::mem::forget(units);
    result
}
/// # Safety
/// message is readable for length UTF-16 units; a zero length may use a null pointer.
#[no_mangle]
pub unsafe extern "C" fn native_throwable_message_utf16(
    message: *const u16,
    length: usize,
) -> TextResult {
    let message = if length == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(message, length)
    };
    message_only(message.iter().copied())
}
unsafe fn class<'a>(bytes: *const u8, length: usize) -> &'a str {
    std::str::from_utf8(std::slice::from_raw_parts(bytes, length))
        .expect("producer type name UTF-8")
}
/// # Safety
/// message is readable for length bytes; a zero length may use a null pointer.
#[no_mangle]
pub unsafe extern "C" fn native_throwable_message_utf8(
    message: *const u8,
    length: usize,
) -> TextResult {
    let bytes = if length == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(message, length)
    };
    match std::str::from_utf8(bytes) {
        Ok(message) => message_only(message.encode_utf16()),
        Err(_) => TextResult::failed(3),
    }
}
/// # Safety
/// Inputs satisfy the declaration's borrowed text contract, including readable nonempty spans.
#[no_mangle]
pub unsafe extern "C" fn native_throwable_text_utf16(
    name: *const u8,
    length: usize,
    message: *const u16,
    message_length: usize,
    has_message: bool,
) -> TextResult {
    let message = if message_length == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(message, message_length)
    };
    render(
        class(name, length),
        has_message.then(|| message.iter().copied()),
    )
}
struct Message {
    bytes: Vec<u8>,
    failed: bool,
}
unsafe extern "C" fn append(context: *mut c_void, bytes: *const u8, length: usize) {
    let message = &mut *context.cast::<Message>();
    if message.failed {
        return;
    }
    if message.bytes.try_reserve(length).is_err() {
        message.failed = true;
        return;
    }
    if length != 0 {
        message
            .bytes
            .extend_from_slice(std::slice::from_raw_parts(bytes, length));
    }
}
/// # Safety
/// Borrows the original producer's immutable payload and message getter until it returns.
#[no_mangle]
pub unsafe extern "C" fn native_throwable_message_described(
    payload: *const c_void,
    describe: Describe,
) -> TextResult {
    let mut message = Message {
        bytes: Vec::new(),
        failed: false,
    };
    describe(payload, (&mut message as *mut Message).cast(), append);
    if message.failed {
        return TextResult::failed(2);
    }
    match std::str::from_utf8(&message.bytes) {
        Ok(message) => message_only(message.encode_utf16()),
        Err(_) => TextResult::failed(3),
    }
}
/// # Safety
/// The immutable producer payload remains borrowed through its non-unwinding description.
#[no_mangle]
pub unsafe extern "C" fn native_throwable_text_described(
    name: *const u8,
    length: usize,
    payload: *const c_void,
    describe: Describe,
) -> TextResult {
    let name = class(name, length);
    let mut message = Message {
        bytes: Vec::new(),
        failed: false,
    };
    describe(payload, (&mut message as *mut Message).cast(), append);
    if message.failed {
        return TextResult::failed(2);
    }
    match std::str::from_utf8(&message.bytes) {
        Ok(message) => render(name, Some(message.encode_utf16())),
        Err(_) => TextResult::failed(3), // Never silently replace the producer's text.
    }
}
/// # Safety
/// Consumes exactly one result allocated by this owner; never pass a borrowed/copy result.
#[no_mangle]
pub unsafe extern "C" fn native_throwable_text_release(text: TextResult) {
    if let Some(release) = text.release {
        release(text.release_context, text.units, text.length, text.capacity);
    }
}
// API: M:java.lang.Throwable#getMessage()
unsafe extern "C" fn release_units(_: *mut c_void, units: *mut u16, length: usize,
    capacity: usize) {
    drop(Vec::from_raw_parts(units, length, capacity));
}
