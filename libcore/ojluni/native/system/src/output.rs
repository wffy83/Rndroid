// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original System.out/err reference publication, without moving stream behavior into System.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_system_output;

use native_system_output_abi::{CallResult, Format, Output};
/// # Safety
/// stream is null or independently retained across the whole synchronous, non-unwinding body.
/// The body owns its context/results and may reenter output or mutate System fields.
#[cfg_attr(not(native_framework_libcore), no_mangle)]
pub unsafe extern "C" fn native_system_output_with_lock(stream: *const c_void,
    context: *mut c_void, body: native_system_output_abi::LockedBody) -> CallResult {
    if stream.is_null() { return CallResult::NullReceiver; }
    let output = &(*stream.cast::<Reference>()).0;
    (output.with_lock)(output.context, context, body);
    CallResult::Complete
}
use std::{
    ffi::c_void,
    ptr,
    sync::{Arc, Mutex},
};
struct Reference(Output);
// Output's ABI guarantees a retained, concurrently callable stream. No callback is made under
// the short publication lock: its only purpose is safe field-reference acquisition/replacement.
unsafe impl Send for Reference {}
unsafe impl Sync for Reference {}
impl Drop for Reference {
    fn drop(&mut self) {
        unsafe { (self.0.release)(self.0.context) }
    }
}
static OUT: Mutex<Option<Arc<Reference>>> = Mutex::new(None);
static ERR: Mutex<Option<Arc<Reference>>> = Mutex::new(None);

/// One evaluation of the original nullable System.out or System.err field.
pub(crate) struct OutputLease(Option<Arc<Reference>>);

impl OutputLease {
    pub(crate) fn acquire(stderr: bool) -> Self {
        Self(field(stderr).lock().unwrap_or_else(|error| error.into_inner()).clone())
    }

    pub(crate) fn is_null(&self) -> bool {
        self.0.is_none()
    }

    /// Borrows the acquired lease for the existing Throwable print target.
    pub(crate) fn as_raw(&self) -> *const c_void {
        self.0.as_ref().map_or(ptr::null(), |stream| Arc::as_ptr(stream).cast())
    }

    /// The original byte-array write. The array remains readable through the call.
    pub(crate) unsafe fn write_bytes(&self, bytes: *const u8, length: usize, offset: i32, count: i32)
        -> native_system_output_abi::WriteResult {
        let Some(stream) = &self.0 else { return native_system_output_abi::WriteResult::plain(4, 0); };
        unsafe { (stream.0.bytes)(stream.0.context, bytes, length, offset, count) }
    }

    pub(crate) fn flush(&self) -> native_system_output_abi::WriteResult {
        let Some(stream) = &self.0 else { return native_system_output_abi::WriteResult::plain(4, 0); };
        unsafe { (stream.0.flush)(stream.0.context) }
    }

    pub(crate) fn close(&self) -> CallResult {
        let Some(stream) = &self.0 else { return CallResult::NullReceiver; };
        unsafe { (stream.0.close)(stream.0.context) }
    }

    /// The optional Java String remains readable and has a signed 32-bit length.
    pub(crate) unsafe fn text(&self, text: *const u16, length: usize, newline: bool) -> CallResult {
        let Some(stream) = &self.0 else { return CallResult::NullReceiver; };
        unsafe { (stream.0.text)(stream.0.context, text, length, newline) }
    }
}

fn field(stderr: bool) -> &'static Mutex<Option<Arc<Reference>>> {
    if stderr {
        &ERR
    } else {
        &OUT
    }
}

fn replace(stderr: bool, stream: Option<Arc<Reference>>) {
    let old = {
        let mut field = field(stderr).lock().unwrap_or_else(|error| error.into_inner());
        std::mem::replace(&mut *field, stream)
    };
    // Concrete release/destruction may reenter System, outside the field lock.
    drop(old);
}

/// Takes the concrete stream reference supplied by the original allocating owner.
///
/// # Safety
/// The stream must meet the retained and concurrently callable Output contract.
pub(crate) unsafe fn publish(stderr: bool, stream: Output) {
    replace(stderr, Some(Arc::new(Reference(stream))));
}

#[cfg(not(native_framework_libcore))]
unsafe fn clone_reference(p: *const c_void) -> Option<Arc<Reference>> {
    if p.is_null() {
        None
    } else {
        Arc::increment_strong_count(p.cast::<Reference>());
        Some(Arc::from_raw(p.cast::<Reference>()))
    }
}
/// # Safety
/// Consumes the concrete stream reference described by output's ABI contract.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_system_output_reference(output: Output) -> *const c_void {
    Arc::into_raw(Arc::new(Reference(output))).cast()
}
/// # Safety
/// stream is null or a borrowed live output reference; assignment does not close either stream.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_system_output_set(stderr: bool, stream: *const c_void) {
    replace(stderr, clone_reference(stream));
}
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub extern "C" fn native_system_output_acquire(stderr: bool) -> *const c_void {
    let OutputLease(value) = OutputLease::acquire(stderr);
    value.map_or(ptr::null(), |r| Arc::into_raw(r).cast())
}
/// # Safety
/// Consumes one output reference; null is allowed.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_system_output_release(stream: *const c_void) {
    if !stream.is_null() {
        drop(Arc::from_raw(stream.cast::<Reference>()));
    }
}
/// # Safety
/// stream is null or retained throughout the call; text is immutable and <=i32::MAX units.
#[cfg_attr(not(native_framework_libcore), no_mangle)]
pub unsafe extern "C" fn native_system_output_text(
    stream: *const c_void,
    text: *const u16,
    length: usize,
    newline: bool,
) -> CallResult {
    if stream.is_null() {
        return CallResult::NullReceiver;
    }
    let r = &(*stream.cast::<Reference>()).0;
    (r.text)(r.context, text, length, newline)
}
/// # Safety
/// stream stays retained; format produces an owned immutable String or original failure.
#[cfg_attr(not(native_framework_libcore), no_mangle)]
pub unsafe extern "C" fn native_system_output_object(
    stream: *const c_void,
    object: *const c_void,
    format: Format,
    newline: bool,
) -> CallResult {
    if stream.is_null() {
        return CallResult::NullReceiver;
    }
    let r = &(*stream.cast::<Reference>()).0;
    (r.object)(r.context, object, format, newline)
}
